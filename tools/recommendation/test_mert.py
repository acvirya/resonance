import tempfile
from pathlib import Path
import unittest

import numpy as np

from export_mert import CHUNK_SAMPLES, LAYERS, WIDTH, digest, minimum_samples, tensor
from verify_mert import checked_file, infer_track, normalize_batch, score, vocal_class


class MertContractTests(unittest.TestCase):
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
