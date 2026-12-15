"""Predefined acceptance checks for UI callback and in-process wait timings, not FPS."""
from pathlib import Path
import json
import math
from statistics import median
import sys

from prepare import VARIANTS, BASE, PROPOSAL, TIMER
from report import deltas_ms, quantiles, rate, summarize_run
import trials


def schedule():
    # Reverse each repeated trial. Separate clock-free controls never enter the primary pair.
    for condition, cap, trial, reverse in [
        ("normal", 0, 1, False), ("normal", 30, 1, True), ("saver", 0, 1, False),
        ("normal", 60, 1, True), ("normal", 120, 1, False), ("saver", 0, 2, True),
        ("normal", 30, 2, False), ("normal", 0, 2, True), ("bare", 30, 1, False),
    ]:
        for variant in VARIANTS[::-1] if reverse else VARIANTS:
            yield variant, condition, cap, trial


def wait_summary(waits):
    if not waits or any(len(w) != 8 or any(not math.isfinite(x) for x in w)
                        or not 0 <= w[1] <= 33.34 or w[2] < 0 or w[3] not in (0, 1)
                        for w in waits) or min(deltas_ms([w[0] for w in waits])) <= 0:
        raise ValueError("Missing or invalid wait samples")
    slept = [w for w in waits if w[1] > 0]
    return {"samples": len(waits), "waits": len(slept),
            "native_queue": sum(int(w[3]) for w in slept),
            "requested_ms": quantiles(w[1] for w in slept),
            "elapsed_ms": quantiles(w[2] for w in slept),
            "lateness_ms": quantiles(w[2] - w[1] for w in slept),
            "over_50ms_late": sum(w[2] - w[1] > 50 for w in slept)}


def callback_summary(times):
    gaps = deltas_ms(times)
    if len(gaps) < 12 or min(gaps) <= 0:
        raise ValueError("Insufficient ordered callbacks")
    return {"callbacks_s": rate(times), "gap_ms": quantiles(gaps),
            "over_50ms": sum(gap > 50 for gap in gaps),
            "over_100ms": sum(gap > 100 for gap in gaps),
            "long_then_short": sum(a > 65 and b < 8 for a, b in zip(gaps, gaps[1:]))}


def trial(root, build, variant, condition, cap, repeat):
    folder = root / variant / condition
    name = f"motion-{cap}-{repeat}"
    raw = json.loads((folder / (name + ".ui.json")).read_text())
    data = summarize_run(folder, name)
    wait_rows = raw["waits"]
    waits = [w for w in wait_rows if 5 <= w[0] < 31.4]
    saver = condition == "saver"
    limited = cap == 30 or saver
    if (data["revision"] != trials.MOTION or data["binary_sha256"] != build[variant]["binary_sha256"]
            or data["state"] != "recorded" or data["renderer"] != "Metal"
            or data["cap"] != cap or data["trial"] != repeat
            or data["observers_requested"] != (condition != "bare")
            or data["exit_code"] != 0 or raw["transition_assertions"] is not True
            or abs(len(waits) - raw["active_hooks"]) > 2
            or any(w[4] != 1 or w[5] != 60 or w[6] != cap or w[7] != int(saver) for w in waits)
            or trials.validate_stimulus(raw, expected_power=int(saver))):
        raise ValueError("Source, renderer, focus, power, window or workload mismatch")
    stats = data["display"]["clock"]["statistics"]
    display = stats.get("observed_target_rate_hz")
    win = data["display"]["window"]
    if condition != "bare" and (not stats["stable"] or not display or not 55 <= display <= 65
                                or win.get("frontmost") is not True
                                or (win.get("display_intersection_fraction") or 0) < .95):
        raise ValueError("Expected a stable 60 Hz VM clock with a frontmost app window")
    frames = [dict(zip(raw["columns"], row, strict=True)) for row in raw["frames"]]
    phases = {}
    for key in ("scroll", "drawer", "library"):
        phase = data["phases"][key]
        if (phase["viewport_width_height_scale"] != [(960., 600., 1.)]
                or phase["callback_coverage"] < .90 or not phase["workload_observed"]):
            raise ValueError("Incomplete " + key)
        times = [r["t_s"] for r in frames if phase["start_s"] <= r["t_s"] < phase["end_s"]]
        phases[key] = callback_summary(times)
    idle = data["phases"]["idle"]["observed_app_callbacks"]
    resume_wait = waits[0][1]
    old_timestamp = max(w[0] for w in wait_rows if w[0] < 5)
    if waits[0][0] - old_timestamp < .08:
        # A normal repaint occurred immediately before the input. Not an idle wake.
        resume_wait = None
    return {"variant": variant, "condition": condition, "cap": cap, "repeat": repeat,
            "limited": limited, "renderer": data["renderer"], "adapter": data["adapter"],
            "idle_callbacks": idle, "resume_requested_ms": resume_wait,
            "resume_offset_ms": (waits[0][0] - 5) * 1000,
            "clock_hz": display, "phases": phases, "wait": wait_summary(waits),
            "elapsed_s": data["elapsed_s"], "cpu_s": data["cpu_s"],
            "peak_mib": data["peak_rss_mib"]}


def narrow_failure(row):
    s = row["phases"]["scroll"]
    return (s["callbacks_s"] < 22.5 and s["gap_ms"]["p95"] > 100
            and row["wait"]["over_50ms_late"] >= 10 and s["long_then_short"] >= 5)


def assess(rows):
    expected = set(schedule())
    actual = {(r["variant"], r["condition"], r["cap"], r["repeat"]) for r in rows}
    if actual != expected or len(rows) != len(expected) or len({r["adapter"] for r in rows}) != 1:
        return "incomplete", ["Missing, duplicated or unmatched trials"]
    findings = []
    controls = {}
    for r in rows:
        label = f"{r['variant']}/{r['condition']}/{r['cap']}/{r['repeat']}"
        w = r["wait"]
        if (r["idle_callbacks"] > 8 or (r["resume_requested_ms"] or 0) > 0
                or r["resume_offset_ms"] > 200):
            findings.append(label + ": idle or first input wake was delayed")
        if r["limited"]:
            if r["variant"] == "after":
                if (w["waits"] < 150 or w["native_queue"] < .95 * w["waits"]
                        or w["lateness_ms"]["p95"] > 10 or w["over_50ms_late"] > 2):
                    findings.append(label + ": timer wakes not confirmed")
                scroll = r["phases"]["scroll"]
                if (not 28.5 <= scroll["callbacks_s"] <= 31.5 or scroll["gap_ms"]["p95"] > 50
                        or scroll["gap_ms"]["p99"] > 67 or scroll["long_then_short"] > 1):
                    findings.append(label + ": 30-cap scroll did not recover")
                for key in ("drawer", "library"):
                    p = r["phases"][key]
                    if not 27 <= p["callbacks_s"] <= 31.5 or p["gap_ms"]["p95"] > 55:
                        findings.append(label + ": " + key + " cadence degraded")
        else:
            controls.setdefault((r["variant"], r["cap"]), []).append(r["phases"]["scroll"]["callbacks_s"])
            if w["waits"]:
                findings.append(label + ": unexpected sub-refresh timer")
    for cap in (0, 60, 120):
        a, b = (median(controls[(v, cap)]) for v in VARIANTS)
        if min(a, b) < 45 or b < .90 * a:
            findings.append(f"{cap}: controls insufficient or slower")
    for v in VARIANTS:
        if not any(r["resume_requested_ms"] == 0 for r in rows if r["variant"] == v and r["limited"]):
            findings.append(v + ": no isolated idle wake")
    capped = [r["cpu_s"] for r in rows if r["variant"] == "after" and r["limited"]]
    normal = [r["cpu_s"] for r in rows if r["variant"] == "after" and not r["limited"]]
    if median(capped) > 1.2 * median(normal):
        findings.append("High CPU in new capped path")
    if findings:
        return "review", findings
    reproduced = [r for r in rows if r["variant"] == "before" and r["limited"] and narrow_failure(r)]
    if (sum(r["condition"] == "normal" for r in reproduced) != 2
            or not any(r["condition"] == "bare" for r in reproduced)):
        return "inconclusive", ["Original wait overrun not repeated on and off the display observer"]
    return "confirmed", []


def markdown(result):
    text = ["# Matched wake experiment: " + result["status"], "",
            "Same Apple Silicon guest. UI callback gaps are not displayed frames or display drops.",
            "Saver is a synthetic power condition. Focus/hidden/refocus are separate pacer replays.",
            "Bare runs omit the display observer. Neither binary installs a Metal observer.", "",
            "Variant | Condition | Cap | Trial | Clock Hz | Scroll /s | p95 / p99 ms | >100 ms | Long→short | Wait p95 requested / actual ms | Idle | CPU s",
            "---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:"]
    f = lambda x: "–" if x is None else f"{x:.2f}"
    for r in result["trials"]:
        s, w = r["phases"]["scroll"], r["wait"]
        text.append(" | ".join(map(str, [r["variant"], r["condition"], r["cap"], r["repeat"],
                      f(r["clock_hz"]), f(s["callbacks_s"]),
                      f(s["gap_ms"]["p95"]) + " / " + f(s["gap_ms"]["p99"]),
                      s["over_100ms"], s["long_then_short"],
                      f(w["requested_ms"]["p95"]) + " / " + f(w["elapsed_ms"]["p95"]),
                      r["idle_callbacks"], f(r["cpu_s"])])))
    return "\n".join(text + [""] + ["* " + s for s in result["findings"]]) + "\n"


def report_all(root):
    data = json.loads((root / "build.json").read_text())
    if (data["base_revision"] != trials.MOTION or data["before"]["before_probes"] != {"src/pacing.rs": BASE}
            or data["after"]["before_probes"] != {"src/pacing.rs": PROPOSAL, "src/pacing/one_shot.rs": TIMER}
            or data["before"]["binary_sha256"] == data["after"]["binary_sha256"]):
        raise ValueError("Invalid source or binary identities")
    rows, issues = [], []
    for case in schedule():
        try:
            rows.append(trial(root, data, *case))
        except (ValueError, KeyError, TypeError, IndexError, OSError) as exc:
            issues.append(str(case) + ": " + type(exc).__name__ +
                          (": " + str(exc) if isinstance(exc, ValueError) else ""))
    status, findings = assess(rows)
    result = {"status": status, "findings": issues + findings, "trials": rows}
    (root / "summary.json").write_text(json.dumps(result, indent=2, allow_nan=False) + "\n")
    message = markdown(result)
    (root / "summary.md").write_text(message)
    print(message)
    return result


if __name__ == "__main__":
    raise SystemExit(0 if report_all(Path(sys.argv[1]))["status"] == "confirmed" else 1)
