"""No screen, process or network access needed."""
import copy
import hashlib
import tempfile
from pathlib import Path
import unittest

from build import normalize_linker
from instrument import instrument
from trials import REVISIONS, schedule, validate_stimulus, verify_binaries


def synthetic():
    data = {"frames": [], "columns": ["t_s", "focused", "visible", "power_budget", "offset_pt", "panel"],
            "hidden_hooks": 0, "toggles": []}
    for n in range(3):
        for dt, offset in [(0, 0), (2, 1000)]:
            data["frames"].append([5+4*n+dt, 1, 1, 0, offset, 0])
    panel = 0
    for i in range(32):
        action = (1, 1, 1, 2, 3, 1, 1, 1)[i % 8]
        panel = 0 if action == panel else action
        time = 17 + i*.3
        data["toggles"].append([time, time+.01, action])
        data["frames"].append([time+.02, 1, 1, 0, 0, panel])
    data["columns"].append("library_visible")
    for frame in data["frames"]:
        frame.append(1)
    data["library_toggles"] = []
    for i in range(16):
        time = 26.6 + i*.3
        data["library_toggles"].append([time, time+.01, i % 2])
        data["frames"].append([time+.02, 1, 1, 0, 0, panel, i % 2])
    data["active_hooks"] = len(data["frames"])
    return data


class InputInvariants(unittest.TestCase):
    def test_schedule(self):
        self.assertEqual(list(schedule())[:8], [
            ("stock", 0, 1), ("motion", 0, 1), ("motion", 0, 2), ("stock", 0, 2),
            ("motion", 0, 3), ("stock", 0, 3), ("stock", 0, 4), ("motion", 0, 4)])
        self.assertEqual(list(schedule())[8:], [("motion", rate, 1) for rate in (30, 60, 120)])

    def test_lost_input(self):
        valid = synthetic()
        self.assertEqual(validate_stimulus(valid), [])
        for index, field, value in [(0, 1, 0), (0, 2, 0), (1, 3, 1), (3, 4, 100), (6, 5, 3)]:
            altered = copy.deepcopy(valid)
            altered["frames"][index][field] = value
            self.assertTrue(validate_stimulus(altered))
        contaminated = synthetic()
        contaminated["active_hooks"] += 3
        self.assertTrue(validate_stimulus(contaminated))
        contaminated = synthetic()
        contaminated["hidden_hooks"] = 1
        self.assertTrue(validate_stimulus(contaminated))
        late = synthetic()
        late["toggles"][9][1] += .34
        self.assertTrue(validate_stimulus(late))
        incomplete = synthetic()
        incomplete["toggles"].pop()
        self.assertTrue(validate_stimulus(incomplete))

    def test_library_not_toggled(self):
        invalid = synthetic()
        invalid["frames"][-2][-1] = 1
        self.assertIn("library state 15 not reached", validate_stimulus(invalid))
        invalid = synthetic()
        invalid["library_toggles"][9][1] += .34
        self.assertTrue(validate_stimulus(invalid))
        invalid = synthetic()
        invalid["library_toggles"].pop()
        self.assertTrue(validate_stimulus(invalid))

    def test_mislabeled_binary_rejected(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root)
            records = {}
            for arm, revision in REVISIONS.items():
                binary = arm.encode()
                (path / f"{arm}.bin").write_bytes(binary)
                records[arm] = {"revision": revision,
                                "binary_sha256": hashlib.sha256(binary).hexdigest()}
            verify_binaries(path, records)
            (path / "stock.bin").write_bytes(b"motion")
            with self.assertRaises(ValueError):
                verify_binaries(path, records)

    def test_unknown_linker_inputs_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            stock = root / "stock"
            stock.mkdir()
            (stock / "build.rs").write_bytes(b"unknown")
            with self.assertRaisesRegex(RuntimeError, "disposable"):
                normalize_linker(stock, "stock", root)
            (root / ".benchmark-scratch").touch()
            (root / "build.rs").write_bytes(b"unsupported")
            with self.assertRaisesRegex(RuntimeError, "compiler configuration"):
                normalize_linker(stock, "stock", root)
            (stock / ".git").mkdir()
            with self.assertRaisesRegex(RuntimeError, "disposable"):
                normalize_linker(stock, "stock", root)
            self.assertEqual((stock / "build.rs").read_bytes(), b"unknown")

    def test_never_instrument_checkouts(self):
        with tempfile.TemporaryDirectory() as d:
            parent = Path(d)
            tree = parent / "source"
            tree.mkdir()
            with self.assertRaises(RuntimeError):
                instrument(tree, "stock")
            (parent / ".benchmark-scratch").touch()
            (tree / ".git").mkdir()
            with self.assertRaises(RuntimeError):
                instrument(tree, "motion")
            self.assertEqual(list(tree.iterdir()), [tree/".git"])


if __name__ == "__main__":
    unittest.main()
