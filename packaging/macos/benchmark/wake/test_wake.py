"""Side-effect-free analysis and provenance tests. No measured results are generated."""
from pathlib import Path
import tempfile
import unittest

import analysis as a
import prepare
from test_runner import synthetic
from trials import validate_stimulus


def examples():
    rows = []
    for variant, mode, cap, repeat in a.schedule():
        limited = cap == 30 or mode == "saver"
        old = variant == "before" and limited
        gaps = [133., 2.] * 60 if old else [1000 / (30 if limited else 60)] * 120
        times = [5.]
        for step in gaps:
            times.append(times[-1] + step / 1000)
        waits = a.wait_summary([
            [5 + n / 30, 15 if limited else 0, 130 if old else (15.2 if limited else .001),
             int(limited and not old), 1, 60, cap, int(mode == "saver")] for n in range(350)
        ])
        rows.append({"variant": variant, "condition": mode, "cap": cap, "repeat": repeat,
                     "limited": limited, "wait": waits, "adapter": "fixture",
                     "idle_callbacks": 1, "resume_requested_ms": 0, "resume_offset_ms": 3,
                     "clock_hz": None if mode == "bare" else 60, "cpu_s": 5 if limited else 9,
                     "phases": {k: a.callback_summary(times) for k in ("scroll", "drawer", "library")}})
    return rows


class WakeTest(unittest.TestCase):
    def test_identity_and_order(self):
        cases = list(a.schedule())
        self.assertEqual(len(cases), 18)
        self.assertEqual(len(set(cases)), 18)
        self.assertEqual([v for v, mode, cap, _ in cases if (mode, cap) == ("normal", 30)],
                         ["after", "before", "before", "after"])
        self.assertEqual([v for v, mode, _, _ in cases if mode == "saver"],
                         ["before", "after", "after", "before"])
        for first, second in zip(cases[::2], cases[1::2]):
            self.assertEqual(first[1:], second[1:])
            self.assertNotEqual(first[0], second[0])

    def test_corrected_signal_repeats_with_and_without_observer(self):
        rows = examples()
        self.assertEqual(a.assess(rows), ("confirmed", []))
        self.assertIn("not displayed frames", a.markdown(dict(status="fixture", trials=rows, findings=[])))
        bare = next(r for r in rows if r["condition"] == "bare" and r["variant"] == "before")
        bare["wait"]["over_50ms_late"] = 0
        self.assertEqual(a.assess(rows)[0], "inconclusive")

    def test_no_oversleep_no_attribution(self):
        rows = examples()
        for r in rows:
            r["wait"]["over_50ms_late"] = 0
        self.assertEqual(a.assess(rows)[0], "inconclusive")

    def test_power_budget_requires_explicit_simulation(self):
        ui = synthetic()
        for frame in ui["frames"]:
            frame[ui["columns"].index("power_budget")] = 1
        self.assertTrue(validate_stimulus(ui))
        self.assertEqual(validate_stimulus(ui, expected_power=1), [])
        ui["frames"][0][ui["columns"].index("focused")] = 0
        self.assertTrue(validate_stimulus(ui, expected_power=1))

    def test_reject_changed_idle_default_or_saver(self):
        for case in ("idle", "resume", "timer", "background", "cap", "drawer", "tail", "bare", "cpu"):
            with self.subTest(case):
                rows = examples()
                active = [r for r in rows if r["variant"] == "after"]
                saver = next(r for r in active if r["condition"] == "saver")
                if case == "idle":
                    saver["idle_callbacks"] = 40
                if case == "resume":
                    saver["resume_requested_ms"] = 29
                if case == "timer":
                    saver["wait"]["native_queue"] = 0
                if case == "background":
                    active[0]["wait"]["waits"] = 1
                if case == "cap":
                    saver["phases"]["scroll"]["callbacks_s"] = 25
                if case == "drawer":
                    saver["phases"]["drawer"]["gap_ms"]["p95"] = 133
                if case == "tail":
                    saver["phases"]["scroll"]["gap_ms"]["p99"] = 80
                if case == "bare":
                    active[-1]["phases"]["scroll"]["long_then_short"] = 10
                if case == "cpu":
                    for row in active:
                        if row["limited"]:
                            row["cpu_s"] = 18
                self.assertEqual(a.assess(rows)[0], "review")

    def test_incomplete_runs(self):
        rows = examples()
        self.assertEqual(a.assess(rows[1:])[0], "incomplete")
        self.assertEqual(a.assess(rows + rows[:1])[0], "incomplete")
        rows[0]["adapter"] = "another"
        self.assertEqual(a.assess(rows)[0], "incomplete")

    def test_malformed_and_out_of_order_samples(self):
        for times in ([], [2], [1, 2] * 50):
            with self.assertRaises(ValueError):
                a.callback_summary(times)
        for waits in ([], [[0] * 8] * 5, [[float("nan")] * 8], [[0] * 9]):
            with self.assertRaises(ValueError):
                a.wait_summary(waits)

    def test_patch_identity_and_boundary(self):
        prepare.verify(prepare.HERE / "candidate/pacing.patch", prepare.PATCH)
        prepare.verify(prepare.HERE / "candidate/pacing/one_shot.rs", prepare.TIMER)
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            tree = root / "source"
            tree.mkdir()
            with self.assertRaises(ValueError):
                prepare.prepare(tree, "after")
            (root / ".benchmark-scratch").touch()
            (tree / ".git").touch()
            with self.assertRaises(ValueError):
                prepare.prepare(tree, "after")


if __name__ == "__main__":
    unittest.main()
