"""Build the desktop MERT ONNX graphs and audio probes from the local experiments."""

import argparse
import hashlib
import json
from pathlib import Path
from shutil import copyfile
import tempfile

import numpy as np
import onnx
from safetensors import safe_open
import torch
from transformers import AutoModel


SAMPLE_RATE = 24_000
CHUNK_SAMPLES = SAMPLE_RATE * 5
LAYERS = (6, 7, 8, 9, 10)
WIDTH = 768
OPSET = 17
PREPROCESSING = dict(waveform="mono", normalization="zero_mean_unit_variance",
                     epsilon=1e-7, tailPadding="after_normalization")
POOLED_OUTPUT = dict(name="pooled", dtype="fp32", layout=["chunks", "layers", "width"])
CHECKPOINT = Path("models/MERT-95M-FP16")
AROUSAL_PROBE = Path("exploration/02. Music Emotion Analysis/outputs/deam_ridge_probe.npz")
VOCAL_PROBE = Path("exploration/03. Instrumentalness/outputs/jamendo_vocal_probe.npz")
GENRE_PROBE = Path("models/genre-probe-l6/model.safetensors")
MOOD_PROBE = Path("exploration/02. Music Emotion Analysis/outputs/mood_tagging/mood_probe_resonance_6.pt")
MOOD_LABELS = ["Happy", "Calm", "Uplifting", "Dark", "Melancholic", "Energetic"]
BACKBONE_HASH = "a7cf91bf0d7bfeba9f05b71ce12e2f785b79434b7c481dcb0dbd06abb6cd3495"
LICENSE_DIR = Path(__file__).resolve().parent / "licenses"


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def write_json(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False) + "\n", encoding="utf-8")


def write_mood(path, value):
    with path.open("x", encoding="utf-8", newline="\n") as file:
        file.write(json.dumps(value, ensure_ascii=False, sort_keys=True, allow_nan=False) + "\n")


def minimum_samples(kernels, strides):
    samples = 1
    for kernel, stride in reversed(list(zip(kernels, strides, strict=True))):
        samples = (samples - 1) * stride + kernel
    return samples


def load_model(checkpoint, dtype, attention):
    # The trusted local checkpoint includes the MERT implementation and config.
    model, loading = AutoModel.from_pretrained(
        checkpoint, trust_remote_code=True, local_files_only=True,
        torch_dtype=dtype, attn_implementation=attention, output_loading_info=True,
    )
    if any(loading.values()):
        raise ValueError(f"Incomplete MERT checkpoint: {loading}")
    if model.config.hidden_size != WIDTH or model.config.num_hidden_layers < max(LAYERS):
        raise ValueError("Unexpected MERT model dimensions")
    return model.eval()


class PooledLayers(torch.nn.Module):
    def __init__(self, model):
        super().__init__()
        self.model = model

    def forward(self, waveform):
        states = self.model(waveform, output_hidden_states=True).hidden_states
        return torch.stack([states[layer].mean(dim=1, dtype=torch.float32) for layer in LAYERS], dim=1)


def export_graph(checkpoint, destination, dtype):
    model = PooledLayers(load_model(checkpoint, dtype, "eager"))
    waveform = torch.zeros((1, CHUNK_SAMPLES), dtype=dtype)
    with torch.no_grad():
        torch.onnx.export(
            model, (waveform,), str(destination), opset_version=OPSET, dynamo=False,
            input_names=["waveform"], output_names=["pooled"],
            dynamic_axes={"waveform": {0: "chunks", 1: "samples"}, "pooled": {0: "chunks"}},
            external_data=False,
        )
    onnx.checker.check_model(str(destination))


def tensor(value, shape):
    weights = np.asarray(value, dtype=np.float32)
    if weights.shape != shape or not np.isfinite(weights).all():
        raise ValueError(f"Expected finite probe tensor of shape {shape}, received {weights.shape}")
    return weights.tolist()


def load_probes(experiment, checkpoint_hash):
    with np.load(experiment / AROUSAL_PROBE, allow_pickle=False) as source:
        if (str(source["model_weights_sha256"]) != checkpoint_hash or int(source["chunk_seconds"]) != 5
                or str(source["pooling"]) != "duration_weighted_mean"):
            raise ValueError("DEAM probe was trained for another MERT configuration")
        arousal_index = source["targets"].tolist().index("arousal")
        arousal = dict(layer=9, coefficients=tensor(source["coefficients"][arousal_index, 9], (WIDTH,)),
                       intercept=tensor(source["intercepts"][arousal_index], ()))
    with np.load(experiment / VOCAL_PROBE, allow_pickle=False) as source:
        if (str(source["model_weights_sha256"]) != checkpoint_hash or int(source["layer"]) != 7
                or int(source["sample_rate"]) != SAMPLE_RATE or int(source["chunk_samples"]) != CHUNK_SAMPLES):
            raise ValueError("Vocal probe was trained for another MERT configuration")
        vocal = dict(layer=7, coefficients=tensor(source["coefficients"], (WIDTH,)),
                     intercept=tensor(source["intercept"], ()), threshold=0.60)
    with safe_open(experiment / GENRE_PROBE, framework="np") as source:
        config = json.loads(source.metadata()["config"])
        embedding = config["embedding"]
        labels = config["labels"]
        if (config["format_version"] != 1 or config["layer"] != 6
                or embedding["model_weights_sha256"] != checkpoint_hash
                or embedding["sample_rate"] != SAMPLE_RATE or embedding["chunk_samples"] != CHUNK_SAMPLES
                or embedding["width"] != WIDTH or len(labels) != 24 or len(set(labels)) != 24):
            raise ValueError("Genre probe was trained for another MERT configuration")
        genre = dict(layer=6, labels=labels, chunkInputPrecision="fp16",
                     center=tensor(source.get_tensor("center"), (WIDTH,)),
                     weights=tensor(source.get_tensor("weight"), (len(labels), WIDTH)),
                     bias=tensor(source.get_tensor("bias"), (len(labels),)))
    return dict(arousal=arousal, vocal=vocal, genre=genre)


def load_mood_probe(experiment, checkpoint_hash):
    checkpoint = torch.load(experiment / MOOD_PROBE, map_location="cpu", weights_only=True)
    embedding = checkpoint["embedding_spec"]
    candidate = checkpoint["candidate"]
    if (candidate["feature"] != "L7" or candidate["hidden"] != 0
            or checkpoint["labels"] != MOOD_LABELS
            or embedding["model_weights_sha256"] != checkpoint_hash
            or embedding["sample_rate"] != SAMPLE_RATE or embedding["chunk_samples"] != CHUNK_SAMPLES
            or embedding["storage_dtype"] != "float16" or embedding["width"] != WIDTH
            or embedding["chunk_pooling"] != "frame_mean_float32"):
        raise ValueError("Mood probe was trained for another MERT configuration")
    scale = tensor(checkpoint["scale"], (WIDTH,))
    if min(scale) <= 0:
        raise ValueError("Mood feature scales must be positive")
    weights = checkpoint["weights"]
    return dict(layer=7, labels=MOOD_LABELS, chunkInputPrecision="fp16",
                center=tensor(checkpoint["center"], (WIDTH,)), scale=scale,
                weights=tensor(weights["head.weight"], (len(MOOD_LABELS), WIDTH)),
                bias=tensor(weights["head.bias"], (len(MOOD_LABELS),)))


def build(experiment, output):
    if output.exists():
        raise FileExistsError(f"Output already exists: {output}")
    licenses = json.loads((LICENSE_DIR / "artifact-licenses.json").read_text(encoding="utf-8"))
    checkpoint = experiment / CHECKPOINT
    weights = checkpoint / "model.safetensors"
    sources = [weights, checkpoint / "config.json", checkpoint / "preprocessor_config.json",
               checkpoint / "modeling_MERT.py", checkpoint / "configuration_MERT.py",
               experiment / AROUSAL_PROBE, experiment / VOCAL_PROBE, experiment / GENRE_PROBE,
               experiment / MOOD_PROBE]
    source_hashes = {path.relative_to(experiment).as_posix(): digest(path) for path in sources}
    checkpoint_hash = source_hashes[weights.relative_to(experiment).as_posix()]
    probes = load_probes(experiment, checkpoint_hash)
    mood = load_mood_probe(experiment, checkpoint_hash)
    preprocessor = json.loads((checkpoint / "preprocessor_config.json").read_text(encoding="utf-8"))
    if preprocessor["sampling_rate"] != SAMPLE_RATE or not preprocessor["do_normalize"]:
        raise ValueError("Unexpected MERT waveform processor")
    model_config = json.loads((checkpoint / "config.json").read_text(encoding="utf-8"))
    output.parent.mkdir(parents=True, exist_ok=True)
    torch.set_num_threads(4)
    with tempfile.TemporaryDirectory(prefix=".mert-export-", dir=output.parent) as staging:
        package = Path(staging) / "package"
        package.mkdir()
        files = {}
        for precision, dtype in (("fp32", torch.float32), ("fp16", torch.float16)):
            name = f"mert-{precision}.onnx"
            print(f"Exporting {name}", flush=True)
            export_graph(checkpoint, package / name, dtype)
            files[precision] = dict(file=name, sha256=digest(package / name))
        write_json(package / "probes.json", probes)
        write_mood(package / "mood-probe.json", mood)
        manifest = dict(
            version=1, licenses=licenses, opset=OPSET, sources=source_hashes,
            sampleRate=SAMPLE_RATE, chunkSamples=CHUNK_SAMPLES, width=WIDTH, layers=LAYERS,
            minSamples=minimum_samples(model_config["conv_kernel"], model_config["conv_stride"]),
            preprocessing=PREPROCESSING, output=POOLED_OUTPUT,
            models=files, probes=dict(file="probes.json", sha256=digest(package / "probes.json")),
            mood=dict(file="mood-probe.json", sha256=digest(package / "mood-probe.json")),
        )
        write_json(package / "manifest.json", manifest)
        for notice in licenses["notices"]:
            copyfile(LICENSE_DIR / notice, package / notice)
        package.rename(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--experiment", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--mood-only", action="store_true",
                        help="Export only mood-probe.json to the specified file")
    args = parser.parse_args()
    if args.mood_only:
        write_mood(args.output, load_mood_probe(args.experiment.resolve(), BACKBONE_HASH))
    else:
        build(args.experiment.resolve(), args.output.resolve())


if __name__ == "__main__":
    main()
