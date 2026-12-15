import json
import tempfile
from pathlib import Path
import unittest
from unittest.mock import patch

import numpy as np

from export_mert import (
    AROUSAL_PROBE, CHECKPOINT, CHUNK_SAMPLES, GENRE_PROBE, LAYERS, SAMPLE_RATE,
    MOOD_LABELS, MOOD_PROBE, VOCAL_PROBE, WIDTH, build, digest, load_mood_probe, minimum_samples, tensor, write_json,
)
from verify_mert import checked_file, infer_track, normalize_batch, score, vocal_class


class MertContractTests(unittest.TestCase):
    def test_export_labels_each_probe_and_includes_the_license_notices(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            checkpoint = root / CHECKPOINT
            checkpoint.mkdir(parents=True)
            for relative in (CHECKPOINT / "model.safetensors", CHECKPOINT / "modeling_MERT.py",
                             CHECKPOINT / "configuration_MERT.py", AROUSAL_PROBE, VOCAL_PROBE, GENRE_PROBE, MOOD_PROBE):
                path = root / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"fixture")
            write_json(checkpoint / "preprocessor_config.json", {"sampling_rate": SAMPLE_RATE, "do_normalize": True})
            write_json(checkpoint / "config.json", {"conv_kernel": [5], "conv_stride": [2]})
            package = root / "artifacts"
            probes = {"arousal": {}, "vocal": {}, "genre": {}}

            def export_fixture(_checkpoint, destination, _dtype):
                destination.write_bytes(b"graph")

            with (patch("export_mert.load_probes", return_value=probes),
                  patch("export_mert.load_mood_probe", return_value={"labels": MOOD_LABELS}),
                  patch("export_mert.export_graph", side_effect=export_fixture),
                  patch("export_mert.torch.set_num_threads")):
                build(root, package)

            manifest = json.loads((package / "manifest.json").read_text(encoding="utf-8"))
            self.assertNotIn("license", manifest)
            self.assertEqual(manifest["licenses"]["backbone"], "CC-BY-NC-4.0")
            self.assertEqual(manifest["licenses"]["probes"], {
                "arousal": "LicenseRef-Resonance-Heads",
                "vocal": "LicenseRef-Resonance-Heads",
                "genre": "CC-BY-NC-SA-4.0",
                "mood": "CC-BY-NC-SA-4.0",
            })
            probe_file = checked_file(package, manifest["probes"], "probes.json")
            self.assertEqual(json.loads(probe_file.read_text(encoding="utf-8")), probes)
            mood_file = checked_file(package, manifest["mood"], "mood-probe.json")
            self.assertEqual(json.loads(mood_file.read_text(encoding="utf-8"))["labels"], MOOD_LABELS)
            for notice, expected in (("ATTRIBUTION.txt", "https://creativecommons.org/licenses/by-nc-sa/4.0/"),
                                     ("RESONANCE-HEAD-LICENSE.txt", "noncommercial inference")):
                self.assertIn(notice, manifest["licenses"]["notices"])
                self.assertIn(expected, (package / notice).read_text(encoding="utf-8"))

    def test_mood_export_rejects_an_incompatible_backbone_and_nonpositive_scale(self):
        checkpoint = {
            "candidate": {"feature": "L7", "hidden": 0}, "labels": MOOD_LABELS,
            "embedding_spec": {"model_weights_sha256": "fixture", "sample_rate": SAMPLE_RATE,
                               "chunk_samples": CHUNK_SAMPLES, "storage_dtype": "float16",
                               "width": WIDTH, "chunk_pooling": "frame_mean_float32"},
            "center": np.zeros(WIDTH), "scale": np.ones(WIDTH),
            "weights": {"head.weight": np.zeros((len(MOOD_LABELS), WIDTH)),
                        "head.bias": np.zeros(len(MOOD_LABELS))},
        }
        with patch("export_mert.torch.load", return_value=checkpoint) as load:
            self.assertEqual(load_mood_probe(Path("fixture"), "fixture")["layer"], 7)
            self.assertTrue(load.call_args.kwargs["weights_only"])
            with self.assertRaisesRegex(ValueError, "another MERT configuration"):
                load_mood_probe(Path("fixture"), "different")
            checkpoint["scale"][-1] = 0
            with self.assertRaisesRegex(ValueError, "must be positive"):
                load_mood_probe(Path("fixture"), "fixture")

    def test_minimum_input_counts_the_entire_convolution_stack(self):
        self.assertEqual(minimum_samples([5, 3, 3], [2, 2, 2]), 17)
        with self.assertRaises(ValueError):
            minimum_samples([5, 3], [2])

    def test_normalizes_each_chunk_before_padding(self):
        result = normalize_batch([[1, 3], [10, 14], [7, 7]], 4, np.float32)
        np.testing.assert_allclose(result, [[-1, 1, 0, 0], [-1, 1, 0, 0], [0, 0, 0, 0]], atol=1e-6)

    def test_batches_full_chunks_and_passes_short_tail_separately(self):
        seen = []

        def run(waveforms):
            seen.append((waveforms.shape, waveforms.dtype))
            return np.zeros((len(waveforms), len(LAYERS), WIDTH), dtype=np.float32)

        audio = np.ones(CHUNK_SAMPLES * 3 + 1, dtype=np.float32)
        self.assertEqual(infer_track(run, audio, 400, np.float16, 2).shape, (4, len(LAYERS), WIDTH))
        self.assertEqual(seen, [((2, CHUNK_SAMPLES), np.float16), ((1, CHUNK_SAMPLES), np.float16),
                                ((1, 400), np.float16)])
        with self.assertRaisesRegex(ValueError, "nonempty mono PCM"):
            infer_track(run, audio[:0], 400, np.float16, 2)

    def test_vocal_thresholds_include_both_edges_of_the_unknown_band(self):
        for above, total, expected in ((0, 0, "unknown"), (1, 5, "instrumental"), (1, 4, "unknown"),
                                       (2, 5, "unknown"), (3, 5, "vocal")):
            with self.subTest(above=above, total=total):
                self.assertEqual(vocal_class([.60] * above + [.5999] * (total - above), .60), expected)

    def test_weighted_probes_distinguish_full_chunk_from_tail(self):
        unit = np.zeros(WIDTH, dtype=np.float32)
        unit[0] = 1
        chunks = np.zeros((2, len(LAYERS), WIDTH), dtype=np.float32)
        chunks[:, 0, 0] = [1, -2]
        chunks[:, 1, 0] = [-1, 2]
        chunks[:, 3, 0] = [1, 3]
        probes = dict(arousal=dict(layer=9, coefficients=unit, intercept=4),
                      vocal=dict(layer=7, coefficients=unit, intercept=0, threshold=.60),
                      genre=dict(layer=6, chunkInputPrecision="fp16", center=np.zeros(WIDTH), weights=np.stack([unit, -unit]),
                                 bias=[0, 1]))
        arousal, probabilities, vocal, genre = score(chunks, np.array([3, 1]), probes)
        self.assertEqual(arousal, 5.5)
        self.assertLess(probabilities[0], .6)
        self.assertGreater(probabilities[1], .6)
        self.assertEqual(vocal, "vocal")
        np.testing.assert_allclose(genre, [np.sqrt(WIDTH), 1 - np.sqrt(WIDTH)])

    def test_probe_tensor_rejects_wrong_shape_and_nonfinite_values(self):
        self.assertEqual(tensor(np.ones(2), (2,)), [1.0, 1.0])
        with self.assertRaises(ValueError):
            tensor([[1, 2]], (2,))
        with self.assertRaises(ValueError):
            tensor([1, np.nan], (2,))

    def test_manifest_rejects_changed_artifacts_and_path_redirection(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            asset = root / "probes.json"
            asset.write_bytes(b"{}")
            entry = dict(file=asset.name, sha256=digest(asset))
            self.assertEqual(checked_file(root, entry, asset.name), asset)
            with self.assertRaisesRegex(ValueError, "does not match"):
                checked_file(root, dict(entry, file="../probes.json"), asset.name)
            asset.write_bytes(b"modified")
            with self.assertRaisesRegex(ValueError, "does not match"):
                checked_file(root, entry, asset.name)


if __name__ == "__main__":
    unittest.main()
