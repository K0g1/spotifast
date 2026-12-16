"""Offline controls: python3 -m unittest discover -s packaging/macos/benchmark."""
from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import io
import json
from pathlib import Path
import tempfile
import unittest

import report


HOST = 1000.0


def ui(*, renderer="Metal", epoch=HOST, clock=report.HOST_CLOCK, visible=1, power=0,
       scroll_hz=40):
    frames = [
        [0, .2, 1.0, 0, 0, 1, 1200, 800, 2.0, 0, 1, visible, power],
    ]
    scroll_count = 2 * scroll_hz
    offsets = ([0, 500, 1000, 500] * 20 if scroll_hz == 40 else
               [1000*(1-abs(1-2*i/(scroll_count-1))) for i in range(scroll_count)])
    panels = [0, 1, 0, 2, 0, 3, 0, 0] * 10
    for frame, sample in enumerate(offsets + panels, start=1):
        scroll = frame <= scroll_count
        t = (2 + (frame-1)/scroll_hz) if scroll else (4 + (frame-scroll_count-1)/40)
        frames.append([frame, t, 2.0, sample if scroll else 0, 0 if scroll else sample,
                       1, 1200, 800, 2.0, 0, 1, visible, power])
    return {
        "schema_version": 1, "renderer": renderer, "adapter": "test adapter",
        "timebase": clock, "start_host_s": epoch, "columns": list(report.UI_COLUMNS), "frames": frames,
        "phases": [{"name": "idle", "start_s": 0, "end_s": 1},
                   {"name": "scroll", "start_s": 2, "end_s": 4},
                   {"name": "drawer", "start_s": 4, "end_s": 6}],
        "active_hooks": scroll_count + len(panels), "hidden_hooks": 0,
        "toggle_columns": ["scheduled_s", "dispatched_s", "action"],
        "toggles": [[4, 4.01, 1], [4.3, 4.31, 2]],
    }


def library_ui(*, include_initial_frame=False, bad_transition=False):
    data = ui()
    data["columns"].append("library_visible")
    for frame in data["frames"]:
        frame.append(1)
    data["phases"].append({"name": "library", "start_s": 6, "end_s": 10.8})
    next_frame = data["frames"][-1][0] + 1
    data["library_toggles"] = []
    if include_initial_frame:
        data["frames"].append([next_frame, 6.001, 2.0, 0, 0, 1, 1200, 800, 2, 0, 1, 1, 0, 1])
        next_frame += 1
    for action in range(16):
        due = 6 + .3 * action
        target_visible = action % 2
        data["library_toggles"].append([due, due + .005, target_visible])
        for frame in range(10):
            state = 1 - target_visible if bad_transition and action == 8 else target_visible
            data["frames"].append([next_frame, due + .012 + frame * .025, 2.0, 0, 0, 1,
                                   1200, 800, 2, 0, 1, 1, 0, state])
            next_frame += 1
    return data


def display(*, mode_hz=60, max_fps=120, clock_hz=60, virtualized=True,
            clock_mode=report.HOST_CLOCK, horizon_hz=None, width=2400):
    samples = []
    if clock_hz:
        for i in range(1, 6*clock_hz):
            target = HOST + i/clock_hz
            current = target - 1/(horizon_hz or clock_hz)
            samples.append([i, current + .002, current, target])
    return {
        "schema_version": 1, "status": "ok", "app_pid": 47,
        "host": {"virtualized": virtualized, "runner_arch": "ARM64", "os_build": "test build"},
        "window": {"frontmost": True, "display_intersection_fraction": 1},
        "display": {"id": 1, "mode_refresh_hz": mode_hz, "maximum_fps": max_fps,
                    "backing_scale": 2, "mode_pixel_width": width, "mode_pixel_height": 1600},
        "clock": {"source": "test clock", "status": "available" if samples else "no_callbacks",
                  "timebase": clock_mode, "sample_columns": ["callback_mach_absolute_ticks", *report.CLOCK_COLUMNS],
                  "samples": samples},
    }


def metal(rows, *, footer=True, submissions=None, overflow=0):
    header = "\t".join(report.METAL_COLUMNS)
    body = "\n".join("\t".join(map(str, row)) for row in rows)
    footer_text = f"\n# end\tsubmissions={len(rows) if submissions is None else submissions}\twritten={len(rows)}\toverflow={overflow}" if footer else ""
    return header + ("\n" + body if body else "") + footer_text + "\n"


class ReportTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.out = Path(self.tmp.name)

    def write(self, name, data):
        if isinstance(data, str):
            (self.out/name).write_text(data, encoding="utf-8")
        else:
            (self.out/name).write_text(json.dumps(data), encoding="utf-8")

    def run_fixture(self, run_id="motion-0-1", *, arm="motion", cap=0, trial=1,
                    meta=None, ui_data=True, clock_data=True, metal_data=None):
        self.write(run_id+".run.json", {
            "id": run_id, "arm": arm, "cap": cap, "trial": trial, "revision": arm + "-rev",
            "cpu_s": 5 if arm == "motion" else 6, "peak_rss_mib": 80 if arm == "motion" else 90,
            "elapsed_s": 7, "os": "darwin", "returncode": 0, "validation_errors": [], **(meta or {}),
        })
        if ui_data is not None:
            self.write(run_id+".ui.json", ui() if ui_data is True else ui_data)
        if clock_data is not None:
            self.write(run_id+".display.json", display() if clock_data is True else clock_data)
        if metal_data is not None:
            self.write(run_id+".metal.tsv", metal_data)
        return report.summarize_run(self.out, run_id)

    def cli(self, *args):
        with redirect_stdout(io.StringIO()):
            return report.main([str(self.out), *args])

    def test_quantiles_and_first_to_last_rate(self):
        stats = report.quantiles([20, 0, 10])
        self.assertEqual((stats["n"], stats["median"], stats["p95"]), (3, 10, 19))
        self.assertAlmostEqual(stats["p99"], 19.8)
        self.assertIsNone(report.quantiles([])["median"])
        self.assertEqual(report.rate([2, 2.125, 2.5]), 4)
        self.assertIsNone(report.rate([2]))

    def test_unavailable_mode_is_not_replaced_by_maximum_fps_or_ui_hint(self):
        raw = ui()
        for row in raw["frames"]:
            row[9] = 120
        run = self.run_fixture(ui_data=raw, clock_data=display(mode_hz=0, clock_hz=0))
        phase = run["phases"]["scroll"]
        self.assertEqual(phase["ui_reported_screen_hz"], [120])
        self.assertEqual(run["display"]["display"]["maximum_fps"], 120)
        self.assertEqual(phase["display_budget"]["source"], "unknown")
        self.assertIsNone(phase["above_1_5x_display_budget"])
        self.assertEqual(phase["observed_callback_rate_hz"], 40)
        self.assertEqual(run["metal"]["status"], "absent")

    def test_observed_clock_wins_over_an_explicit_mode_rate_without_claiming_presentations(self):
        run = self.run_fixture(clock_data=display(mode_hz=60, clock_hz=120))
        phase = run["phases"]["scroll"]
        self.assertEqual(phase["display_budget"]["source"], "measured_phase_opportunities")
        self.assertAlmostEqual(phase["display_budget"]["hz"], 120, places=7)
        self.assertAlmostEqual(phase["observed_callback_rate_hz"], 40)
        self.assertTrue(phase["display_clock"]["stable"])
        self.assertEqual(phase["metal_surfaces"], {})
        self.assertTrue(run["display"]["host"]["virtualized"])

    def test_disagreeing_clock_horizon_does_not_define_measured_budget(self):
        run = self.run_fixture(clock_data=display(mode_hz=60, clock_hz=120, horizon_hz=60))
        budget = run["phases"]["scroll"]["display_budget"]
        self.assertFalse(run["display"]["clock"]["statistics"]["stable"])
        self.assertEqual((budget["source"], budget["hz"]), ("reported_display_mode", 60))

    def test_gap_exactly_one_point_five_budget_is_not_over(self):
        run = self.run_fixture(clock_data=display(clock_hz=0, mode_hz=60), cap=30)
        phase = run["phases"]["scroll"]
        self.assertEqual(phase["above_1_5x_display_budget"], {"count": 0, "of": 79, "threshold_ms": 25.0})
        self.assertEqual(phase["above_1_5x_intentional_cap_budget"]["threshold_ms"], 50)

    def test_missing_ui_sequence_numbers_are_not_timing_gaps(self):
        data = ui()
        del data["frames"][5:9]
        run = self.run_fixture(ui_data=data)
        phase = run["phases"]["scroll"]
        self.assertEqual(phase["missing_ui_sequence_indices"], 4)
        self.assertEqual(phase["app_callback_gap_ms"]["n"], 74)
        self.assertAlmostEqual(phase["app_callback_gap_ms"]["max"], 25.0)
        self.assertLess(phase["observed_callback_rate_hz"], 40)

    def test_metal_sorting_unique_timestamps_and_zero_vs_unknown(self):
        rows = [
            [1, 1, 0, 1002.005, 1002.061, 1002.101, "queue", "presented"],
            [2, 1, 1, 1002.012, 1002.021, 1002.056, "queue", "presented"],
            [3, 1, 2, 1002.014, 1002.061, 1002.122, "queue", "presented"],
            [4, 1, 0, 1002.09, 0, 1002.13, "queue", "zero"],
            [5, 1, 3, 1002.11, "", "", "queue", "missing"],
            [6, 1, "", 1002.12, "", "", "queue", "unsupported"],
            [7, 2, 9, 1002.13, 1002.133, 1002.143, "transaction", "presented"],
        ]
        run = self.run_fixture(metal_data=metal(rows))
        self.assertEqual(run["metal"]["status"], "complete")
        self.assertTrue(run["metal"]["phase_aligned"])
        self.assertIsNone(run["phases"]["scroll"]["metal_surfaces"]["2"]["observed_presentation_rate_hz"])
        first = run["phases"]["scroll"]["metal_surfaces"]["1"]
        self.assertAlmostEqual(first["observed_presentation_rate_hz"], 25)
        self.assertEqual(first["positive_presentations"], 3)
        self.assertEqual(first["unique_presented_timestamps"], 2)
        self.assertEqual(first["explicit_zero_presented_time"], 1)
        self.assertEqual(first["unknown_presentation_outcome"], 2)
        self.assertEqual(first["without_callback_timestamp"], 2)
        self.assertEqual(first["by_status"]["missing"], 1)
        self.assertEqual(first["by_status"]["unsupported"], 1)
        self.assertEqual(first["above_1_5x_display_budget"]["count"], 1)
        self.assertAlmostEqual(first["submission_to_presentation_ms"]["min"], 9)
        self.assertIn("multiple_metal_surfaces", {item["code"] for item in run["issues"]})

    def test_metal_uses_submission_cohort_for_status_and_latency_presentation_phase_for_rate(self):
        rows = [
            [1, 1, 1, 1003.995, 1004.009, 1004.015, "queue", "presented"],
            [2, 1, 2, 1004.011, 1004.027, 1004.038, "queue", "presented"],
        ]
        run = self.run_fixture(metal_data=metal(rows))
        scroll, drawer = (run["phases"][name]["metal_surfaces"]["1"] for name in ("scroll", "drawer"))
        self.assertEqual(scroll["positive_presentations"], 0)
        self.assertEqual(scroll["submission_to_presentation_ms"]["n"], 1)
        self.assertEqual(drawer["positive_presentations"], 2)
        self.assertEqual(drawer["submission_rows"], 1)
        self.assertAlmostEqual(drawer["observed_presentation_rate_hz"], 1000/18)

    def test_unrelated_absolute_clock_preserves_whole_trace_only(self):
        rows = [[1, 1, 1, 1002.001, 1002.009, 1002.019, "queue", "presented"]]
        run = self.run_fixture(ui_data=ui(epoch=3000), metal_data=metal(rows))
        self.assertFalse(run["metal"]["phase_aligned"])
        self.assertEqual(run["metal"]["surfaces"]["1"]["positive_presentations"], 1)
        self.assertEqual(run["phases"]["scroll"]["metal_surfaces"], {})

    def test_overflow_and_missing_footer_are_recording_loss_not_zero(self):
        rows = [[1, 1, 1, 1002.001, "", "", "queue", "missing"]]
        for fixture, missing in [(metal(rows, submissions=9, overflow=8), 8), (metal(rows, footer=False), None)]:
            run = self.run_fixture(metal_data=fixture)
            self.assertEqual(run["metal"]["status"], "partial")
            self.assertEqual(run["metal"]["missing_trace_rows"], missing)
            self.assertEqual(run["metal"]["surfaces"]["1"]["explicit_zero_presented_time"], 0)
            self.assertEqual(run["metal"]["surfaces"]["1"]["unknown_presentation_outcome"], 1)

    def test_zero_without_callback_and_bad_positive_are_invalid_not_drops(self):
        rows = [
            [1, 1, 1, 1002.001, 0, "", "queue", "zero"],
            [2, 1, 1, 1002.002, 0, 1002.011, "queue", "presented"],
        ]
        run = self.run_fixture(metal_data=metal(rows))
        stat = run["phases"]["scroll"]["metal_surfaces"]["1"]
        self.assertEqual(stat["by_status"]["invalid"], 2)
        self.assertEqual(stat["explicit_zero_presented_time"], 0)
        self.assertIsNone(stat["observed_presentation_rate_hz"])

    def test_missing_ui_and_bad_run_metadata_still_emit_partial_report(self):
        self.write("broken.run.json", "{bad")
        self.write("orphan.ui.json", {})
        self.run_fixture(ui_data=None)
        self.assertEqual(self.cli(), 0)
        self.assertEqual(self.cli("--strict"), 1)
        document = json.loads((self.out/"summary.json").read_text())
        self.assertEqual(document["status"], "partial")
        self.assertEqual(document["orphaned_companions"], ["orphan.ui.json"])
        motion = next(row for row in document["runs"] if row["id"] == "motion-0-1")
        self.assertEqual(motion["peak_rss_mib"], 80)
        self.assertEqual(motion["phases"], {})

    def test_empty_result_folder_gracefully_reports_no_runs(self):
        self.assertEqual(self.cli(), 0)
        self.assertEqual(self.cli("--strict"), 1)
        self.assertIn("No run records", (self.out/"summary.md").read_text())

    def test_linked_companion_is_not_read(self):
        self.write("outside.json", ui())
        (self.out/"motion-0-1.ui.json").symlink_to(self.out/"outside.json")
        run = self.run_fixture(ui_data=None)
        self.assertEqual(run["phases"], {})
        self.assertIn("linked_input", {item["code"] for item in run["issues"]})

    def test_overlapping_and_empty_phases_do_not_hide_other_measurements(self):
        raw = ui()
        raw["phases"][2]["start_s"] = 3.0
        run = self.run_fixture(ui_data=raw)
        self.assertEqual(run["state"], "partial")
        self.assertIn("idle", run["phases"])
        self.assertNotIn("drawer", run["phases"])
        self.assertEqual(run["cpu_s"], 5)

    def test_malformed_or_nonchronological_rows_dont_crash_and_preserve_other_data(self):
        raw = ui()
        raw["frames"][3][2] = float("nan")
        raw["frames"][5][2] = False
        raw["frames"][7][1] = raw["frames"][6][1]
        run = self.run_fixture(ui_data=raw)
        self.assertEqual(run["ui_invalid_rows"], 3)
        self.assertEqual(run["phases"]["drawer"]["observed_app_callbacks"], 80)
        self.assertEqual(self.cli(), 0)

    def test_cross_backend_pair_has_product_default_metrics_not_presentation_delta(self):
        self.run_fixture("stock-0-1", arm="stock", ui_data=ui(renderer="OpenGL"))
        self.run_fixture("motion-0-1", ui_data=ui(renderer="Metal"))
        doc = report.summarize(self.out)
        pair = doc["paired_comparisons"][0]
        self.assertEqual(pair["state"], "product_defaults")
        self.assertEqual(pair["metrics"]["cpu_s"]["difference"], -1)
        self.assertTrue(any("different renderer" in s for s in pair["caveats"]))
        self.assertNotIn("observed_presentation_rate_hz", pair["metrics"]["scroll"])
        self.assertEqual(len(doc["runs"]), 2)

    def test_virtualized_pairs_are_qualified_and_unpaired_caps_keep_raw_sanity_data(self):
        self.run_fixture("stock-0-1", arm="stock")
        self.run_fixture()
        self.run_fixture("motion-120-1", cap=120)
        self.assertEqual(self.cli("--strict"), 0)
        pairs = report.summarize(self.out)["paired_comparisons"]
        self.assertEqual([p["state"] for p in pairs], ["qualified", "cap_sanity"])
        self.assertEqual(pairs[0]["metrics"]["cpu_s"]["difference"], -1)
        self.assertNotIn("observed_presentation_rate_hz", pairs[0]["metrics"]["scroll"])
        self.assertIn("not proof of ProMotion", " ".join(pairs[0]["caveats"]))

    def test_runner_validation_blocks_comparison_but_preserves_timing(self):
        self.run_fixture("stock-0-1", arm="stock")
        self.run_fixture(meta={"returncode": 8, "validation_errors": ["fixture left foreground"]})
        doc = report.summarize(self.out)
        self.assertEqual(doc["status"], "partial")
        self.assertEqual(doc["paired_comparisons"][0]["state"], "unmatched")
        self.assertEqual(doc["runs"][0]["toggle_timing"]["actions"], [1, 2])
        self.assertIn("runner_validation", {item["code"] for item in doc["runs"][0]["issues"]})

    def test_cli_checks_expected_runs_without_requiring_native_presentation(self):
        self.run_fixture("stock-0-1", arm="stock", clock_data=None)
        self.run_fixture(clock_data=None)
        for cap in (30, 60, 120):
            self.run_fixture(f"motion-{cap}-1", cap=cap, clock_data=None)
        self.assertEqual(self.cli("--strict", "--expect-pairs", "1", "--expect-caps", "30", "60", "120"), 0)
        with redirect_stdout(io.StringIO()):
            self.assertEqual(self.cli("--strict", "--expect-pairs", "4"), 1)
        self.assertTrue((self.out/"summary.json").is_file())

    def test_cohort_medians_preserve_same_renderer_and_product_defaults_as_separate_groups(self):
        for trial in (1, 2, 3):
            self.run_fixture(f"stock-0-{trial}", arm="stock", trial=trial, ui_data=ui(renderer="OpenGL"))
            self.run_fixture(f"motion-0-{trial}", trial=trial,
                             ui_data=ui(renderer="Metal" if trial == 3 else "OpenGL"),
                             meta={"cpu_s": [0, 3, 7, 11][trial]})
        cohorts = {g["state"]: g for g in report.summarize(self.out)["cohorts"]}
        self.assertEqual(cohorts["qualified"]["pair_n"], 2)
        self.assertEqual(cohorts["product_defaults"]["pair_n"], 1)
        self.assertEqual(cohorts["qualified"]["metrics"]["cpu_s"]["motion_median"], 5)
        self.assertEqual(cohorts["product_defaults"]["metrics"]["cpu_s"]["motion_median"], 11)

    def test_clock_observer_with_unknown_timebase_never_supplies_measured_budget(self):
        run = self.run_fixture(clock_data=display(mode_hz=0, clock_hz=120, clock_mode="relative"))
        self.assertFalse(run["display"]["clock"]["phase_aligned"])
        self.assertFalse(run["display"]["clock"]["statistics"]["stable"])
        self.assertEqual(run["phases"]["scroll"]["display_budget"]["source"], "unknown")

    def test_unpaired_or_failed_trial_does_not_get_averaged_into_a_cohort(self):
        self.run_fixture("stock-0-1", arm="stock")
        self.run_fixture("motion-0-2", trial=2)
        self.run_fixture("motion-60-1", cap=60, meta={"validation_errors": ["simulated missing input"]})
        d = report.summarize(self.out)
        self.assertEqual(d["cohorts"], [])
        self.assertEqual(d["status"], "partial")

    def test_cap_sanity_needs_faster_matched_uncapped_opportunity(self):
        # Same fixture, workload, viewport and renderer. This only tests
        # app callbacks, not Metal or physical present rate.
        self.run_fixture(ui_data=ui(scroll_hz=120), clock_data=display(clock_hz=120, mode_hz=0))
        self.run_fixture("motion-30-1", cap=30, ui_data=ui(scroll_hz=33),
                         clock_data=display(clock_hz=120, mode_hz=0))
        self.run_fixture("motion-60-1", cap=60, ui_data=ui(scroll_hz=60),
                         clock_data=display(clock_hz=120, mode_hz=0))
        self.run_fixture("motion-120-1", cap=120, ui_data=ui(scroll_hz=118),
                         clock_data=display(clock_hz=120, mode_hz=0))
        checks = {x["cap"]: x for x in report.summarize(self.out)["cap_sanity"]}
        self.assertEqual(checks[30]["state"], "above_callback_ceiling")
        self.assertEqual(checks[60]["state"], "consistent_with_callback_ceiling")
        self.assertEqual(checks[120]["state"], "display_or_renderer_bound")
        self.assertEqual(checks[60]["matched_uncapped_runs"], ["motion-0-1"])

    def test_cap_without_comparable_renderer_or_uncapped_run_is_not_exercised(self):
        self.run_fixture(ui_data=ui(renderer="OpenGL", scroll_hz=120))
        self.run_fixture("motion-60-1", cap=60, ui_data=ui(scroll_hz=60))
        checks = report.summarize(self.out)["cap_sanity"]
        self.assertEqual(checks[0]["state"], "not_exercised")

    def test_library_accepts_15_or_16_transition_edges_and_16_confirmed_targets(self):
        for initial in (False, True):
            run = self.run_fixture(ui_data=library_ui(include_initial_frame=initial), meta={"elapsed_s": 12})
            phase = run["phases"]["library"]
            self.assertEqual(run["state"], "recorded")
            self.assertTrue(phase["workload_observed"])
            self.assertEqual(phase["library"]["states_confirmed_by_deadline"], 16)
            self.assertEqual(phase["library"]["state_changes"], 16 if initial else 15)
            self.assertEqual(run["library_toggle_timing"]["count"], 16)

    def test_library_missing_state_or_late_click_is_flagged_without_erasing_other_phases(self):
        for mode in ("badpaint", "late", "nocOLUMN"):
            data = library_ui(bad_transition=mode == "badpaint")
            if mode == "late":
                data["library_toggles"][-1][1] += .31
            elif mode == "nocOLUMN":
                data["columns"].pop()
                for frame in data["frames"]:
                    frame.pop()
            run = self.run_fixture(ui_data=data, meta={"elapsed_s": 12})
            self.assertEqual(run["state"], "partial")
            self.assertFalse(run["phases"]["library"]["workload_observed"])
            self.assertTrue(run["phases"]["scroll"]["workload_observed"])

    def test_library_pair_gets_separate_timing_and_older_workload_isnt_pooled(self):
        for trial in [1, 2]:
            for arm in ("motion", "stock"):
                self.run_fixture(f"{arm}-0-{trial}", arm=arm, trial=trial,
                                 ui_data=library_ui() if trial == 1 else ui(), meta={"elapsed_s": 12})
        result = report.summarize(self.out)
        self.assertEqual(len(result["cohorts"]), 2)
        new, old = result["paired_comparisons"]
        self.assertIn("library", new["metrics"])
        self.assertNotIn("library", old["metrics"])
        self.assertIn("Library: Hz", report.markdown(result))

    def test_malformed_metal_clock_rows_and_export_race_do_not_become_presentations(self):
        rows = [
            [1, 1, 0, 1002.10, 1002.05, 1002.13, "queue", "presented"],
            [2, 1, 1, 1002.12, 1002.20, 1002.15, "queue", "presented"],
            [3, 1, 2, 1002.14, 1002.16, "", "queue", "presented"],
            [4, "", "", "", "", "", "", "missing"],
        ]
        outcome = self.run_fixture(metal_data=metal(rows))["metal"]
        self.assertEqual(outcome["status"], "complete")  # every submission recorded
        self.assertEqual(outcome["by_status"], {
            "presented": 0, "zero": 0, "missing": 1, "unsupported": 0, "invalid": 3,
        })
        self.assertEqual(outcome["surfaces"]["1"]["positive_presentations"], 0)

    def test_sparse_presentation_remains_sample_only_but_full_phase_can_be_compared(self):
        rows = [[i+1, 1, i, 1002.001 + i*.025, 1002.009 + i*.025, 1002.011 + i*.025,
                 "queue", "presented"] for i in range(160)]
        self.run_fixture("stock-0-1", arm="stock", metal_data=metal(rows))
        run = self.run_fixture(metal_data=metal(rows[:3]))
        scroll = run["phases"]["scroll"]["metal_surfaces"]["1"]
        self.assertEqual(scroll["presentation_rate_quality"], "sample_only")
        self.assertAlmostEqual(scroll["observed_presentation_rate_hz"], 40)
        below = report.summarize(self.out)["paired_comparisons"][0]
        self.assertNotIn("observed_presentation_rate_hz", below["metrics"]["scroll"])
        run = self.run_fixture(metal_data=metal(rows))
        self.assertGreater(run["phases"]["scroll"]["metal_surfaces"]["1"]["observed_presentation_coverage"], .9)
        matched = report.summarize(self.out)["paired_comparisons"][0]
        self.assertAlmostEqual(matched["metrics"]["scroll"]["observed_presentation_rate_hz"]["stock"], 40)

    def test_absolute_callback_gaps_survive_unknown_display_budget(self):
        data = ui()
        for i, row in enumerate(data["frames"][2:81]):
            row[1] = 2.11 + 1.85*i/78
        result = self.run_fixture(ui_data=data, clock_data=None)
        scroll = result["phases"]["scroll"]
        self.assertEqual(scroll["display_budget"]["source"], "unknown")
        self.assertIsNone(scroll["above_1_5x_display_budget"])
        counts = scroll["app_callback_gaps_over_ms"]
        self.assertEqual({key: entry["count"] for key, entry in counts.items()}, {"25": 1, "50": 1, "100": 1})

    def cap_health_fixture(self, capped_ui, *, capped_clock=True, controls=2,
                           reference_clock=True, reference_hz=120, cap_sha="a"*64,
                           metal_data=None):
        for trial in range(1, controls + 1):
            for arm in ("stock", "motion"):
                self.run_fixture(
                    f"{arm}-0-{trial}", arm=arm, trial=trial, ui_data=ui(scroll_hz=reference_hz),
                    clock_data=reference_clock, meta={"binary_sha256": "a"*64 if arm == "motion" else "c"*64},
                )
        return self.run_fixture(
            "motion-30-1", cap=30, ui_data=capped_ui, clock_data=capped_clock,
            meta={"binary_sha256": cap_sha}, metal_data=metal_data,
        )

    @staticmethod
    def redistribute_scroll_gaps(raw, *, long_gaps, long_ms):
        """Same work and extent, but a few large stalls inside it."""
        frames = [row for row in raw["frames"] if 2 <= row[1] < 4]
        gap_count = len(frames) - 1
        span = 1.95
        short_gap = (span - long_gaps * long_ms / 1000) / (gap_count - long_gaps)
        time = 2.0
        for i, frame in enumerate(frames):
            frame[1] = time
            time += long_ms / 1000 if i % 4 == 0 and i // 4 < long_gaps else short_gap
        return raw

    def test_severe_underspeed_fails_strict_after_preserving_reports(self):
        self.cap_health_fixture(ui(scroll_hz=15), capped_clock=display(clock_hz=120))
        self.assertEqual(self.cli(), 0)
        with redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(self.cli("--strict", "--expect-pairs", "2", "--expect-caps", "30"), 1)
        self.assertIn("strict cap health failed", errors.getvalue())
        data = json.loads((self.out/"summary.json").read_text())
        health = data["cap_sanity"][0]
        self.assertEqual(health["state"], "severe_callback_regression")
        self.assertEqual(health["observed_red_flags"], ["severe_underspeed"])
        self.assertEqual(health["faster_healthy_control_ids"], ["motion-0-1", "motion-0-2"])
        self.assertIn("**FAIL:**", (self.out/"summary.md").read_text())

    def test_burst_only_regression_fails_with_approximately_correct_mean_rate(self):
        capped = self.redistribute_scroll_gaps(ui(scroll_hz=30), long_gaps=6, long_ms=140)
        run = self.cap_health_fixture(capped)
        controls = [report.summarize_run(self.out, f"motion-0-{trial}") for trial in (1, 2)]
        health = report.cap_regression_check(run, controls)
        self.assertTrue(health["guard_applies"])
        self.assertEqual(health["observed_red_flags"], ["repeated_long_gaps"])
        self.assertEqual(health["state"], "severe_callback_regression")
        self.assertAlmostEqual(health["active_scroll_callback_hz"], 59/1.95)
        self.assertGreaterEqual(health["active_scroll_gap_p95_ms"], 139)
        self.assertEqual(health["gaps_over_3_cap_periods"], {"count": 6, "of": 59, "threshold_ms": 100})
        with redirect_stderr(io.StringIO()):
            self.assertEqual(self.cli("--strict"), 1)

    def test_one_stall_and_all_zero_metal_are_not_severe_regressions(self):
        capped = self.redistribute_scroll_gaps(ui(scroll_hz=30), long_gaps=1, long_ms=230)
        row = [1, 1, 0, 1002.12, 0, 1002.13, "queue", "zero"]
        self.cap_health_fixture(capped, metal_data=metal([row]))
        health = report.summarize(self.out)["cap_sanity"][0]
        self.assertTrue(health["guard_applies"])
        self.assertEqual(health["state"], "consistent_with_callback_ceiling")
        self.assertEqual(health["gaps_over_3_cap_periods"]["count"], 1)
        self.assertEqual(self.cli("--strict", "--expect-pairs", "2", "--expect-caps", "30"), 0)

    def test_stale_thin_limited_or_unmeasured_display_never_fails_cap_guard(self):
        stale = display()
        stale["clock"]["samples"] = stale["clock"]["samples"][:30]  # all outside 2–4 s
        thin = display()
        thin["clock"]["samples"] = thin["clock"]["samples"][120:150]  # stable but little phase coverage
        limited = display(clock_hz=24, mode_hz=60)
        mode_only = display(clock_hz=0, mode_hz=120)
        for clock_data, reason in [
            (stale, "no sustained"),
            (thin, "no sustained"),
            (mode_only, "no sustained"),
            (limited, "below the requested cap"),
        ]:
            with self.subTest(reason=reason):
                self.cap_health_fixture(ui(scroll_hz=15), capped_clock=clock_data)
                health = report.summarize(self.out)["cap_sanity"][0]
                self.assertFalse(health["guard_applies"])
                self.assertEqual(health["state"], "not_exercised")
                self.assertEqual(health["observed_red_flags"], ["severe_underspeed"])
                self.assertIn(reason, health["guard_limitation"])
                self.assertEqual(self.cli("--strict", "--expect-pairs", "2", "--expect-caps", "30"), 0)

    def test_one_uncapped_control_or_mismatched_binary_does_not_fail_strict(self):
        self.cap_health_fixture(ui(scroll_hz=15), controls=1)
        health = report.summarize(self.out)["cap_sanity"][0]
        self.assertFalse(health["guard_applies"])
        self.assertIn("two faster", health["guard_limitation"])
        self.assertEqual(self.cli("--strict", "--expect-pairs", "1", "--expect-caps", "30"), 0)

        self.cap_health_fixture(ui(scroll_hz=15), controls=2, cap_sha="b"*64)
        health = report.summarize(self.out)["cap_sanity"][0]
        self.assertFalse(health["guard_applies"])
        self.assertEqual(health["matched_uncapped_runs"], [])
        self.assertEqual(health["state"], "not_exercised")
        self.assertEqual(self.cli("--strict", "--expect-pairs", "2", "--expect-caps", "30"), 0)

    def test_archived_sparse_callback_capture_is_not_severe(self):
        raw = ui(scroll_hz=15)
        # Sufficient motion to establish the range, but last observations
        # trail off and cannot attest the full live active phase.
        raw["frames"] = [r for r in raw["frames"] if not 3.5 <= r[1] < 4]
        for i, row in enumerate(raw["frames"]):
            row[0] = i
        self.cap_health_fixture(raw)
        health = report.summarize(self.out)["cap_sanity"][0]
        self.assertFalse(health["guard_applies"])
        self.assertEqual(health["state"], "not_exercised")
        self.assertEqual(self.cli("--strict", "--expect-pairs", "2", "--expect-caps", "30"), 0)

    def test_uncapped_control_must_actually_run_faster(self):
        self.cap_health_fixture(ui(scroll_hz=15), reference_hz=29)
        health = report.summarize(self.out)["cap_sanity"][0]
        self.assertFalse(health["guard_applies"])
        self.assertEqual(health["state"], "not_exercised")
        self.assertEqual(health["faster_healthy_control_ids"], [])
        self.assertIn("faster opportunity", health["reason"])


    def test_offscreen_or_growing_viewport_disqualifies_same_backend_fixture(self):
        self.run_fixture("stock-0-1", arm="stock")
        data = ui(visible=0)
        data["frames"][20][6] = 1192
        self.run_fixture(ui_data=data)
        pair = report.summarize(self.out)["paired_comparisons"][0]
        self.assertEqual(pair["state"], "unmatched")
        self.assertIn("scroll viewport or scale differs or changed during capture", pair["mismatches"])
        self.assertIn("drawer ran unfocused or out of view", pair["mismatches"])


if __name__ == "__main__":
    unittest.main()
