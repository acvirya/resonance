"""Compare a desktop ONNX export with the original MERT experiment on Windows or Linux."""

import argparse
import gc
import json
from pathlib import Path
import sys
import tempfile
from threading import Event, Thread
from time import perf_counter
import wave

import numpy as np
import onnxruntime as ort
import psutil
import torch

from export_mert import AROUSAL_PROBE, CHECKPOINT, CHUNK_SAMPLES, GENRE_PROBE, LAYERS
from export_mert import OPSET, POOLED_OUTPUT, PREPROCESSING, SAMPLE_RATE, VOCAL_PROBE, WIDTH
from export_mert import digest, minimum_samples, write_json


def checked_file(root, artifact, name):
    path = root / name
    if artifact["file"] != name or artifact["sha256"] != digest(path):
        raise ValueError(f"Artifact does not match the manifest: {name}")
    return path


def read_manifest(experiment, artifacts):
    manifest = json.loads((artifacts / "manifest.json").read_text(encoding="utf-8"))
    if (manifest["version"], manifest["sampleRate"], manifest["chunkSamples"], manifest["width"],
            tuple(manifest["layers"])) != (1, SAMPLE_RATE, CHUNK_SAMPLES, WIDTH, LAYERS):
        raise ValueError("Unsupported artifact configuration")
    if (manifest["preprocessing"] != PREPROCESSING or manifest["output"] != POOLED_OUTPUT
            or manifest["opset"] != OPSET):
        raise ValueError("Unsupported ONNX contract")
    sources = [AROUSAL_PROBE, VOCAL_PROBE, GENRE_PROBE]
    sources += [CHECKPOINT / name for name in (
        "model.safetensors", "config.json", "preprocessor_config.json", "modeling_MERT.py", "configuration_MERT.py"
    )]
    for source in sources:
        if digest(experiment / source) != manifest["sources"][source.as_posix()]:
            raise ValueError(f"Reference source does not match the manifest: {source}")
    config = json.loads((experiment / CHECKPOINT / "config.json").read_text(encoding="utf-8"))
    if manifest["minSamples"] != minimum_samples(config["conv_kernel"], config["conv_stride"]):
        raise ValueError("Minimum input length does not match the checkpoint")
    return manifest


def normalize_batch(chunks, min_samples, dtype):
    chunks = np.asarray(chunks, dtype=np.float32)
    mean = chunks.mean(axis=1, keepdims=True)
    variance = chunks.var(axis=1, keepdims=True)
    normalized = (chunks - mean) / np.sqrt(variance + PREPROCESSING["epsilon"])
    padding = max(0, min_samples - chunks.shape[1])
    return np.pad(normalized, ((0, 0), (0, padding))).astype(dtype)


def infer_track(run, audio, min_samples, dtype, batch_size):
    if audio.ndim != 1 or not audio.size or not np.isfinite(audio).all():
        raise ValueError("Expected nonempty mono PCM with finite samples")
    full, tail = divmod(len(audio), CHUNK_SAMPLES)
    windows = audio[:full * CHUNK_SAMPLES].reshape(full, CHUNK_SAMPLES)
    segments = []
    for start in range(0, full, batch_size):
        segments.append(run(normalize_batch(windows[start:start + batch_size], min_samples, dtype)))
    if tail:
        segments.append(run(normalize_batch(audio[None, -tail:], min_samples, dtype)))
    result = np.concatenate(segments)
    if result.shape != (full + bool(tail), len(LAYERS), WIDTH) or not np.isfinite(result).all():
        raise ValueError("Invalid ONNX pooled output")
    return result


def vocal_class(probabilities, threshold):
    triggered = int(np.count_nonzero(np.asarray(probabilities) >= threshold))
    # Compare integers so exact 25% and 40% both stay in the unknown band.
    total = len(probabilities)
    if triggered * 4 < total:
        return "instrumental"
    if triggered * 5 > total * 2:
        return "vocal"
    return "unknown"


def score(chunks, durations, probes):
    def linear_inputs(name):
        probe = probes[name]
        return probe, chunks[:, LAYERS.index(probe["layer"])]

    weights = durations.astype(np.float32) / durations.sum(dtype=np.float32)
    arousal, features = linear_inputs("arousal")
    arousal = float(np.clip((weights @ features) @ np.asarray(arousal["coefficients"], dtype=np.float32)
                            + np.float32(arousal["intercept"]), 1, 9))
    vocal, features = linear_inputs("vocal")
    logits = features @ np.asarray(vocal["coefficients"], dtype=np.float32) + np.float32(vocal["intercept"])
    probabilities = 1 / (1 + np.exp(-np.clip(logits, -60, 60)))
    classification = vocal_class(probabilities, vocal["threshold"])
    genre, features = linear_inputs("genre")
    if genre["chunkInputPrecision"] != "fp16":
        raise ValueError("Unsupported genre probe precision")
    centered = weights @ features.astype(np.float16).astype(np.float32) - np.asarray(genre["center"], dtype=np.float32)
    centered *= np.float32(np.sqrt(WIDTH) / max(np.linalg.norm(centered), 1e-8))
    genres = np.asarray(genre["weights"], dtype=np.float32) @ centered + np.asarray(genre["bias"], dtype=np.float32)
    return arousal, probabilities, classification, genres


def reference_scores(experiment, all_layers, durations, samples, genre_scorer):
    with np.load(experiment / AROUSAL_PROBE, allow_pickle=False) as probe:
        column = probe["targets"].tolist().index("arousal")
        track = np.average(all_layers[:, 9].astype(np.float64), axis=0, weights=durations)
        arousal = float(np.clip(track @ probe["coefficients"][column, 9] + probe["intercepts"][column], 1, 9))
    with np.load(experiment / VOCAL_PROBE, allow_pickle=False) as probe:
        logits = all_layers[:, 7] @ probe["coefficients"] + probe["intercept"]
    probabilities = np.exp(-np.logaddexp(0, -logits))
    ratio = float((probabilities >= .60).mean())
    vocal = "instrumental" if ratio < .25 else "vocal" if ratio > .40 else "unknown"
    return arousal, probabilities, vocal, genre_scorer.score_chunks(all_layers, samples)


def make_fixtures(root):
    count = 180 * SAMPLE_RATE
    t = np.arange(count, dtype=np.float64) / SAMPLE_RATE
    notes = np.array([220, 261.63, 329.63, 440, 164.81, 392])
    phrase = np.array([0, 1, 2, 0, 1, 2, 3, 4, 5, 3, 4, 5])
    motif = phrase[(t // 5).astype(int) % len(phrase)]
    frequency = notes[(motif + (t * 4).astype(int) % 3) % len(notes)]
    phase = np.cumsum(2 * np.pi * frequency / SAMPLE_RATE)
    pcm = .43 * np.sin(phase) * np.exp(-3 * ((t * 4) % 1)) + .12 * np.sin(3 * phase)
    for name, samples in (("short", SAMPLE_RATE), ("padded_tail", CHUNK_SAMPLES + 17),
                          ("variable_tail", 2 * CHUNK_SAMPLES + SAMPLE_RATE + 137), ("long", count)):
        path = root / f"{name}.wav"
        with wave.open(str(path), "wb") as file:
            file.setparams((1, 2, SAMPLE_RATE, 0, "NONE", "not compressed"))
            file.writeframes((pcm[:samples] * 32767).astype("<i2").tobytes())
        yield name, path


def compare_sections(chunks, expected, samples, section_retrieval):
    config = dict(layer_pooling_weights=(.25, .25, .5), chunk_pooling="duration_weighted_mean",
                  repeat_score_normalization="none", repeat_params=section_retrieval.DEFAULT_REPEAT,
                  coverage_limit=.60, include_duration_ties=True)

    def sections(value):
        vectors, groups = section_retrieval._track_representation(
            value, samples, SAMPLE_RATE, CHUNK_SAMPLES, config
        )
        return vectors, [tuple(map(tuple, spans)) for _, _, spans in groups[:len(vectors)]]

    actual_vectors, actual_intervals = sections(chunks[:, 2:])
    expected_vectors, expected_intervals = sections(expected[:, 8:11])
    similarities = actual_vectors @ expected_vectors.T
    mutual_min = float(min(similarities.max(axis=0).min(), similarities.max(axis=1).min()))
    return dict(sectionCosine=mutual_min, sectionLayoutMatches=set(actual_intervals) == set(expected_intervals),
                sections=len(actual_intervals), referenceSections=len(expected_intervals))


def create_session(model, backend, profile_prefix):
    options = ort.SessionOptions()
    options.intra_op_num_threads = 4
    providers = ["CPUExecutionProvider"]
    if backend == "cuda":
        ort.preload_dlls()
        options.enable_profiling = True
        options.profile_file_prefix = str(profile_prefix)
        providers.insert(0, ("CUDAExecutionProvider", dict(cudnn_conv_algo_search="HEURISTIC", use_tf32="0")))
    session = ort.InferenceSession(str(model), providers=providers, sess_options=options)
    if session.get_providers()[0] != ("CUDAExecutionProvider" if backend == "cuda" else "CPUExecutionProvider"):
        raise RuntimeError(f"Unexpected execution providers: {session.get_providers()}")
    return session


def verify_cuda_nodes(profile):
    entries = json.loads(Path(profile).read_text(encoding="utf-8"))
    providers = {entry["args"].get("provider") for entry in entries
                 if entry.get("args", {}).get("op_name") in {"Conv", "MatMul", "FusedMatMul", "Attention"}}
    if providers != {"CUDAExecutionProvider"}:
        raise RuntimeError(f"Unexpected providers for MERT compute nodes: {providers}")


class MemorySampler:
    def __init__(self, gpu):
        process = psutil.Process()
        self.measure = lambda: [process.memory_info().rss, *([torch.cuda.device_memory_used(0)] if gpu else [])]
        self.baseline = self.measure()
        self.peak = self.baseline.copy()
        self.finished = Event()
        self.thread = Thread(target=self._sample, daemon=True)

    def _sample(self):
        while not self.finished.wait(.05):
            self.peak = list(map(max, zip(self.peak, self.measure(), strict=True)))

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *error):
        self.finished.set()
        self.thread.join()

    def report(self):
        values = [value / 2**20 for value in self.peak]
        baseline = [value / 2**20 for value in self.baseline]
        if len(values) == 2:
            return dict(processRssPeakMiB=values[0], gpuDevicePeakMiB=values[1], gpuDeviceBaselineMiB=baseline[1])
        return dict(processRssPeakMiB=values[0])


def cosine_min(lhs, rhs):
    cosine = (lhs * rhs).sum(axis=-1) / (np.linalg.norm(lhs, axis=-1) * np.linalg.norm(rhs, axis=-1))
    return float(np.clip(cosine, -1, 1).min())


def passes(result):
    return (result["pooledCosine"] >= .995 and result["sectionCosine"] >= .99
            and result["arousalDelta"] <= .10 and result["vocalProbabilityDelta"] <= .05
            and result["genreLogitDelta"] <= .20 and result["vocalClassMatches"]
            and result["sectionLayoutMatches"])


def verify(experiment, artifacts, backend, audio_paths, require_multisection):
    manifest = read_manifest(experiment, artifacts)
    if not torch.cuda.is_available():
        raise RuntimeError("The original FP16 PyTorch reference requires CUDA")
    precision = "fp16" if backend == "cuda" else "fp32"
    dtype = np.float16 if backend == "cuda" else np.float32
    graph = checked_file(artifacts, manifest["models"][precision], f"mert-{precision}.onnx")
    probes = json.loads(checked_file(artifacts, manifest["probes"], "probes.json").read_text(encoding="utf-8"))
    for name in ("01. Representation Analysis", "05. Genre Tagging"):
        sys.path.insert(0, str(experiment / "exploration" / name))
    import section_retrieval
    from extract_collection import embed_track
    from genre_inference import GenreScorer
    from representation_analysis import decode_audio, load_mert_fp16

    with tempfile.TemporaryDirectory(prefix="resonance-mert-check-") as temporary:
        root = Path(temporary)
        fixtures = list(make_fixtures(root))
        fixtures.extend((f"local_audio_{index}", path) for index, path in enumerate(audio_paths, 1))
        decoded = {}
        for label, path in fixtures:
            start = perf_counter()
            audio = decode_audio(path, SAMPLE_RATE)
            decoded[label] = audio, perf_counter() - start

        with MemorySampler(backend == "cuda") as memory:
            start = perf_counter()
            session = create_session(graph, backend, root / "ort-profile")
            startup = perf_counter() - start
            if session.get_outputs()[0].type != "tensor(float)":
                raise RuntimeError("Expected FP32 pooling output")

            def run(waveforms):
                return session.run(["pooled"], {"waveform": waveforms})[0]

            run(np.zeros((1, CHUNK_SAMPLES), dtype=dtype))
            if backend == "cuda":
                verify_cuda_nodes(session.end_profiling())

            outputs = {}
            for label, (audio, _) in decoded.items():
                start = perf_counter()
                # Also exercise dynamic batch > 1. The long probe uses the default batch size of one.
                batches = 2 if label == "variable_tail" else 1
                outputs[label] = (infer_track(run, audio, manifest["minSamples"], dtype, batches),
                                  perf_counter() - start)
            del session
        gc.collect()

        reference, processor = load_mert_fp16(experiment / CHECKPOINT, seed=42, attention="sdpa")
        genre_scorer = GenreScorer(experiment / GENRE_PROBE)
        results = {}
        for label, (audio, decode_seconds) in decoded.items():
            expected, padding = embed_track(audio, reference, processor, 1, manifest["minSamples"])
            actual, inference = outputs[label]
            durations = np.diff(np.minimum(np.arange(len(actual) + 1) * CHUNK_SAMPLES, len(audio)))
            size = len(audio) / SAMPLE_RATE
            arousal, vocal, vocal_label, genre = score(actual, durations, probes)
            ref_arousal, ref_vocal, ref_vocal_label, ref_genre = reference_scores(
                experiment, expected, durations, len(audio), genre_scorer
            )
            result = dict(audioSeconds=size, chunks=len(actual), tailPadding=padding, decodeSeconds=decode_seconds,
                          inferenceSeconds=inference, pooledCosine=cosine_min(actual, expected[:, LAYERS]),
                          arousalDelta=abs(arousal - ref_arousal), vocalProbabilityDelta=float(abs(vocal - ref_vocal).max()),
                          vocalClass=vocal_label, vocalClassMatches=vocal_label == ref_vocal_label,
                          genreLogitDelta=float(abs(genre - ref_genre).max()))
            result.update(compare_sections(actual, expected, len(audio), section_retrieval))
            result["passed"] = passes(result)
            results[label] = result
        multisection = any(result["referenceSections"] > 1 for result in results.values())
        return dict(provider=backend, startupSeconds=startup, memory=memory.report(), fixtures=results,
                    multisectionTested=multisection,
                    passed=all(result["passed"] for result in results.values())
                    and (multisection or not require_multisection))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--experiment", type=Path, required=True)
    parser.add_argument("--artifacts", type=Path, required=True)
    parser.add_argument("--backend", choices=("cpu", "cuda"), required=True)
    parser.add_argument("--audio", type=Path, action="append", default=[], help="Additional local audio fixture")
    parser.add_argument("--require-multisection", action="store_true", help="Require a fixture with multiple selected groups")
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    report = verify(args.experiment.resolve(), args.artifacts.resolve(), args.backend, args.audio, args.require_multisection)
    if args.report:
        write_json(args.report, report)
    print(json.dumps(report, indent=2), flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
