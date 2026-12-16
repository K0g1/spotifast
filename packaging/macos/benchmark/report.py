#!/usr/bin/env python3
"""Summarize local Spotifast Motion benchmark records without contacting a service.

Clock domains: frame starts are relative to the UI probe's start, Metal
timestamps are absolute CACurrentMediaTime, and a display clock measures
opportunities, not physical presentation. See --help for output paths.
"""
from __future__ import annotations

import argparse
from collections import Counter, defaultdict
import json
import math
from pathlib import Path
import re
import sys
import stat
import tempfile

SCHEMA_VERSION = 1
REQUIRED_PHASES = ("idle", "scroll", "drawer")
ACTIVE_PHASES = ("scroll", "drawer", "library")
PHASES = ("idle", *ACTIVE_PHASES)
LIBRARY_ACTIONS = 16
LIBRARY_ACTION_STEP_S = .3
UI_COLUMNS = (
    "frame", "t_s", "ui_ms", "offset_pt", "panel", "passes", "width_pt",
    "height_pt", "pixels_per_point", "screen_hz", "focused", "visible", "power_budget",
)
METAL_COLUMNS = (
    "index", "surface", "drawable_id", "submitted_s", "presented_s",
    "callback_s", "mode", "status",
)
METAL_STATES = ("presented", "zero", "missing", "unsupported", "invalid")
CLOCK_COLUMNS = (
    "callback_host_seconds", "current_timestamp_host_seconds",
    "target_timestamp_host_seconds",
)
RESULT_BYTES_LIMIT = 64 * 1024 * 1024
HOST_CLOCK = "CACurrentMediaTime"
HOST_CLOCKS = (HOST_CLOCK, "Mach absolute time; host seconds use the CACurrentMediaTime clock")
SCROLL_TARGET_PT = 1000.0
SCROLL_TOLERANCE_PT = 50.0
MIN_STABLE_CLOCK_GAPS = 8
FIXED_CLOCK_TOLERANCE = 0.10
HOST_TIMESTAMP_TOLERANCE_S = .0001
MIN_ACTIVE_PRESENTS = 10
MIN_ACTIVE_PRESENT_COVERAGE = .90
# Conservative benchmark health guard, not a promise about physical refresh.
CAP_HEALTH_MIN_RATE = .75
CAP_HEALTH_BURST_PERIODS = 3
CAP_HEALTH_BURST_FRACTION = .05
CAP_HEALTH_MIN_BURSTS = 3
CAP_HEALTH_MIN_COVERAGE = .90
CAP_HEALTH_DISPLAY_TOLERANCE = .98
CAP_HEALTH_MIN_CONTROLS = 2


def finite(value, *, minimum=None, maximum=None):
    """JSON numbers, not booleans or strings. Null is unavailable."""
    if type(value) not in (int, float):
        return None
    try:
        value = float(value)
    except OverflowError:
        return None
    if not math.isfinite(value):
        return None
    if (minimum is not None and value < minimum) or (maximum is not None and value > maximum):
        return None
    return value


def integer(value, *, minimum=0):
    value = finite(value, minimum=minimum, maximum=2**53 - 1)
    return int(value) if value is not None and value.is_integer() else None


def string(value, *, maximum=256):
    return value if isinstance(value, str) and value.strip() and len(value) <= maximum else None


def mapping(value):
    return value if isinstance(value, dict) else {}


def issue(issues, code, detail, level="warning"):
    issues.append({"level": level, "code": code, "detail": detail})


def read_local(path, issues, *, required=False):
    """Limit file reads and never follow symlinks outside the result folder."""
    if path.is_symlink():
        issue(issues, "linked_input", f"{path.name}: refusing a linked input", "error")
        return None
    try:
        if not stat.S_ISREG(path.stat().st_mode):
            raise ValueError("input is not a regular file")
        with path.open("rb") as stream:
            payload = stream.read(RESULT_BYTES_LIMIT + 1)
        if len(payload) > RESULT_BYTES_LIMIT:
            raise ValueError("file is larger than the report input limit")
        return payload.decode("utf-8")
    except FileNotFoundError:
        if required:
            issue(issues, "missing_input", f"{path.name} is missing", "error")
    except (OSError, ValueError) as exc:
        issue(issues, "unreadable_input", f"{path.name}: {exc}", "error")
    return None


def read_object(path, issues, *, required=False):
    raw = read_local(path, issues, required=required)
    if raw is None:
        return None
    try:
        value = json.loads(raw)
    except (ValueError, RecursionError) as exc:
        issue(issues, "invalid_json", f"{path.name}: {exc}", "error")
        return None
    if not isinstance(value, dict):
        issue(issues, "invalid_object", f"{path.name} must contain a JSON object", "error")
        return None
    return value


def quantiles(values):
    """Linear interpolation at (n - 1) * percentile; never pool runs."""
    data = sorted(values)
    result = {"n": len(data), "min": None, "p05": None, "median": None,
              "p95": None, "p99": None, "max": None}
    if not data:
        return result
    result["min"], result["max"] = data[0], data[-1]
    for key, q in (("p05", .05), ("median", .5), ("p95", .95), ("p99", .99)):
        rank = q * (len(data) - 1)
        lower, upper = math.floor(rank), math.ceil(rank)
        result[key] = data[lower] + (data[upper] - data[lower]) * (rank - lower)
    return result


def rate(times):
    if len(times) < 2 or times[-1] - times[0] < 1e-9:
        return None
    return (len(times) - 1) / (times[-1] - times[0])


def deltas_ms(times):
    return [(b - a) * 1000.0 for a, b in zip(times, times[1:])]


def gaps_above(gaps, threshold_ms):
    if threshold_ms is None or not gaps:
        return None
    # A mathematically exact threshold must not count as greater because
    # subtracting two absolute timestamps lost a few nanoseconds of precision.
    count = sum(gap > threshold_ms and not math.isclose(gap, threshold_ms, abs_tol=1e-6)
                for gap in gaps)
    return {"threshold_ms": threshold_ms, "count": count, "of": len(gaps)}


def outside(gaps, milliseconds):
    return gaps_above(gaps, 1.5 * milliseconds if milliseconds else None)


def budget_gaps(gaps, budget, cap):
    interval = budget["interval_ms"]
    return {
        "above_1_5x_display_budget": outside(gaps, interval),
        "above_1_5x_intentional_cap_budget": (
            outside(gaps, max(interval, 1000.0 / cap))
            if interval is not None and cap is not None and cap > 0 else None
        ),
    }


def envelope(raw, run_id, issues):
    raw = mapping(raw)
    if raw.get("id") != run_id:
        issue(issues, "run_id_mismatch", "Run ID must match the result filename", "error")
    arm = raw.get("arm")
    cap = integer(raw.get("cap"))
    os_name = raw.get("os")
    fields = {
        "id": run_id,
        "arm": arm if arm in ("stock", "motion") else None,
        "cap": cap if cap in (0, 30, 60, 120) else None,
        "trial": integer(raw.get("trial")),
        "revision": string(raw.get("revision")),
        "cpu_s": finite(raw.get("cpu_s"), minimum=0, maximum=1e7),
        "peak_rss_mib": finite(raw.get("peak_rss_mib"), minimum=0, maximum=1e7),
        "elapsed_s": finite(raw.get("elapsed_s"), minimum=1e-6, maximum=1e6),
        "os": os_name if os_name in ("darwin", "linux") else None,
    }
    absent = [key for key, value in fields.items() if value is None]
    if absent:
        issue(issues, "incomplete_run", "Unavailable run fields: " + ", ".join(absent), "error")
    # Optional runner extensions can qualify comparisons without hiding data.
    for key in ("pair_id", "host_id", "workload", "cpu_method", "rss_method", "order", "arch",
                "binary_sha256", "base_revision", "source_revision", "build_revision"):
        value = string(raw.get(key))
        if value is not None:
            fields[key] = value
    for key in ("exit_code", "returncode"):
        if key in raw:
            fields["exit_code"] = integer(raw[key], minimum=-255)
            if fields["exit_code"] != 0:
                issue(issues, "unclean_exit", "The benchmark process did not exit cleanly", "error")
            break
    if raw.get("timed_out") is True or raw.get("completed") is False:
        issue(issues, "incomplete_process", "The runner marked this process incomplete", "error")
    for key in ("ui_callbacks", "active_hooks", "hidden_hooks"):
        fields[key] = integer(raw.get(key))
    if type(raw.get("observers_requested")) is bool:
        fields["observers_requested"] = raw["observers_requested"]
    if "clock_status" in raw:
        fields["clock_status"] = integer(raw["clock_status"], minimum=-255)
        if fields["clock_status"] is None:
            fields["clock_status"] = string(raw["clock_status"])
    size = raw.get("requested_size")
    if isinstance(size, list) and len(size) == 2:
        fields["requested_size"] = [integer(value, minimum=1) for value in size]
    for message in raw.get("validation_errors", []) if isinstance(raw.get("validation_errors"), list) else ["Invalid validation_errors field"]:
        issue(issues, "runner_validation", string(message, maximum=2000) or "Runner validation failed", "error")
    return fields


def toggle_records(raw, key, values, issues):
    toggles = raw.get(key, [])
    if not isinstance(toggles, list):
        issue(issues, "invalid_toggle_table", f"{key} trace must be an array", "error")
        return []
    result = []
    for row in toggles:
        if not isinstance(row, list) or len(row) != 3:
            issue(issues, "invalid_toggle", f"{key} trace row has an unexpected shape", "error")
            continue
        scheduled, dispatched, action = (finite(value, minimum=0, maximum=1e6) for value in row)
        if (scheduled is None or dispatched is None or dispatched < scheduled or action not in values
                or result and dispatched < result[-1][1]):
            issue(issues, "invalid_toggle", f"{key} trace row has invalid times or action", "error")
            continue
        result.append((scheduled, dispatched, int(action)))
    return result


def read_ui(raw, issues):
    empty = {"renderer": None, "adapter": None, "timebase": None, "start_host_s": None,
             "phases": {}, "frames": [], "invalid_rows": 0, "excluded_phases": [],
             "toggles": [], "library_toggles": [], "active_hooks": None, "hidden_hooks": None}
    if raw is None:
        return empty
    result = {**empty, "renderer": string(raw.get("renderer")),
              "adapter": string(raw.get("adapter")), "timebase": raw.get("timebase")}
    if raw.get("schema_version") != 1:
        issue(issues, "unsupported_ui_schema", "UI probe schema must be version 1", "error")
        return empty
    if result["timebase"] == HOST_CLOCK:
        result["start_host_s"] = finite(raw.get("start_host_s"), minimum=1e-6, maximum=1e10)
        if result["start_host_s"] is None:
            issue(issues, "missing_host_epoch", "UI capture has no usable absolute host start")
    elif result["timebase"] != "relative":
        issue(issues, "unknown_ui_clock", "Relative UI timing kept; host clock is not recognized")
        result["timebase"] = None
    if result["renderer"] is None:
        issue(issues, "missing_renderer", "UI probe did not report a renderer")
    if result["adapter"] is None:
        issue(issues, "missing_adapter", "UI probe did not report a graphics adapter")
    phases = defaultdict(list)
    for phase in raw["phases"] if isinstance(raw.get("phases"), list) else []:
        phase = mapping(phase)
        name = phase.get("name")
        if name not in PHASES:
            issue(issues, "unknown_phase", f"Ignoring a UI phase outside {', '.join(PHASES)}")
            continue
        start = finite(phase.get("start_s"), minimum=0, maximum=1e6)
        end = finite(phase.get("end_s"), minimum=0, maximum=1e6)
        phases[name].append((start, end))
    for name in PHASES:
        items = phases[name]
        if not items and name not in REQUIRED_PHASES:
            continue
        if len(items) != 1 or None in items[0] or items[0][1] <= items[0][0]:
            issue(issues, "invalid_phase", f"Missing, duplicate or invalid {name} interval", "error")
            result["excluded_phases"].append(name)
        else:
            result["phases"][name] = items[0]
    # A bad phase must not taint the other, non-overlapping phases.
    invalid = set()
    for name, (lo, hi) in result["phases"].items():
        for other, (a, b) in result["phases"].items():
            if other != name and max(a, lo) < min(b, hi):
                invalid.update((name, other))
    for name in sorted(invalid):
        issue(issues, "overlapping_phase", f"{name} interval overlaps a distinct phase", "error")
        result["excluded_phases"].append(name)
        del result["phases"][name]

    cols = raw.get("columns")
    if (not isinstance(cols, list) or not all(isinstance(c, str) for c in cols)
            or len(cols) != len(set(cols)) or not set(UI_COLUMNS).issubset(cols)):
        issue(issues, "invalid_ui_columns", "UI probe columns are missing or duplicated", "error")
        return result
    data = raw.get("frames")
    if not isinstance(data, list):
        issue(issues, "invalid_frame_table", "UI frames must be a JSON array", "error")
        return result
    positions = [cols.index(col) for col in UI_COLUMNS]
    library_column = cols.index("library_visible") if "library_visible" in cols else None
    frames = result["frames"]
    for row in data:
        if not isinstance(row, list) or len(row) != len(cols):
            result["invalid_rows"] += 1
            continue
        f, t, ui, off, panel, passes, width, height, scale, hz, focus, visible, power = (
            finite(row[i]) for i in positions
        )
        library_visible = finite(row[library_column]) if library_column is not None else None
        if ((library_column is not None and library_visible not in (0, 1))
                or f is None or not (0 <= f < 2**53 and f.is_integer())
                or t is None or not 0 <= t <= 1e6 or ui is None or not 0 <= ui <= 1e7
                or off is None or abs(off) > 1e9 or panel not in (0, 1, 2, 3)
                or passes is None or not (1 <= passes <= 100 and passes.is_integer())
                or width is None or not 0 < width <= 1e5 or height is None or not 0 < height <= 1e5
                or scale is None or not 0 < scale <= 100 or focus not in (0, 1)
                or visible not in (-1, 0, 1) or power not in (0, 1, 2)
                or (frames and (f <= frames[-1][0] or t <= frames[-1][1]))):
            result["invalid_rows"] += 1
            continue
        frames.append((int(f), t, ui, off, int(panel), int(passes), width, height, scale,
                       hz if hz is not None and 0 < hz <= 10000 else None,
                       int(focus), int(visible), int(power),
                       int(library_visible) if library_visible is not None else None))
    if result["invalid_rows"]:
        issue(issues, "invalid_ui_rows",
              f"{result['invalid_rows']} UI rows were invalid or out of capture order", "error")
    if not frames:
        issue(issues, "no_ui_frames", "No usable UI frame rows were recorded", "error")
    result["toggles"] = toggle_records(raw, "toggles", (0, 1, 2, 3), issues)
    result["library_toggles"] = toggle_records(raw, "library_toggles", (0, 1), issues)
    for key in ("active_hooks", "hidden_hooks"):
        result[key] = integer(raw.get(key))
    return result


def read_display(raw, issues):
    empty = {"host": {}, "window": {}, "display": {}, "probe_status": "absent",
             "clock": {"status": "absent", "source": None, "timebase": None, "samples": [],
                       "invalid_rows": 0}}
    if raw is None:
        issue(issues, "display_unavailable", "No companion display report", "note")
        return empty
    if raw.get("schema_version") != 1:
        issue(issues, "unsupported_display_schema", "Display probe schema must be version 1")
        return empty
    host = mapping(raw.get("host"))
    window = mapping(raw.get("window"))
    display = mapping(raw.get("display"))
    meta = {
        "host": {k: string(host.get(k)) for k in (
            "runner_environment", "runner_os", "runner_arch", "os_version", "os_build",
            "hardware_model", "virtualization_evidence"
        )},
        "window": {
            "id": integer(window.get("id")), "display_id": integer(window.get("display_id")),
            "frontmost": window.get("frontmost") if type(window.get("frontmost")) is bool else None,
            "bounds_points": {k: finite(mapping(window.get("bounds_points")).get(k))
                              for k in ("x", "y", "width", "height")},
            "display_intersection_fraction": finite(window.get("display_intersection_fraction"),
                                                    minimum=0, maximum=1),
        } if window else {},
        "display": {k: finite(display.get(k), minimum=0) for k in (
            "id", "backing_scale", "mode_width_points", "mode_height_points", "mode_pixel_width",
            "mode_pixel_height", "mode_refresh_hz", "maximum_fps",
            "minimum_refresh_interval_seconds", "maximum_refresh_interval_seconds",
        )} if display else {},
        "probe_status": string(raw.get("status")) or "unspecified",
    }
    virtualized = host.get("virtualized")
    meta["host"]["virtualized"] = virtualized if type(virtualized) is bool else None
    for k in ("mode_refresh_hz", "maximum_fps"):
        if meta["display"].get(k) == 0:
            meta["display"][k] = None
    clock = mapping(raw.get("clock"))
    meta["clock"] = {
        "status": string(clock.get("status")) or "unspecified",
        "source": string(clock.get("source")), "timebase": string(clock.get("timebase")),
        "samples": [], "invalid_rows": 0,
    }
    rows = clock.get("samples")
    if not rows:
        issue(issues, "no_display_clock",
              f"Display opportunity clock did not supply samples ({meta['clock']['status']})", "note")
        return meta
    cols = clock.get("sample_columns")
    if (not isinstance(rows, list) or not isinstance(cols, list)
            or not all(isinstance(c, str) for c in cols) or len(cols) != len(set(cols))
            or not set(CLOCK_COLUMNS).issubset(cols)):
        issue(issues, "invalid_display_clock", "Display clock samples or columns are invalid")
        return meta
    positions = [cols.index(col) for col in CLOCK_COLUMNS]
    samples = meta["clock"]["samples"]
    for row in rows:
        if not isinstance(row, list) or len(row) != len(cols):
            meta["clock"]["invalid_rows"] += 1
            continue
        cb, current, target = (finite(row[p], minimum=1e-6, maximum=1e10) for p in positions)
        if (cb is None or current is None or target is None or target <= current
                or (samples and (cb <= samples[-1][0] or target <= samples[-1][2]))):
            meta["clock"]["invalid_rows"] += 1
            continue
        samples.append((cb, current, target))
    if meta["clock"]["invalid_rows"]:
        issue(issues, "invalid_display_rows",
              f"{meta['clock']['invalid_rows']} opportunity timestamps were invalid or nonmonotonic")
    return meta


def clock_metrics(samples, *, reliable):
    callback, current, target = (list(col) for col in zip(*samples)) if samples else ([], [], [])
    gaps = deltas_ms(target)
    target_stats = quantiles(gaps)
    horizon = quantiles((t-c) * 1000.0 for t, c in zip(target, current))
    mid = target_stats["median"]
    stable = bool(
        reliable and len(gaps) >= MIN_STABLE_CLOCK_GAPS and mid is not None and 1 <= mid <= 250
        and all(stats["p05"] >= mid * (1 - FIXED_CLOCK_TOLERANCE)
                and stats["p95"] <= mid * (1 + FIXED_CLOCK_TOLERANCE)
                for stats in (target_stats, horizon))
    )
    return {
        "samples": len(samples), "observer_callback_rate_hz": rate(callback),
        "observed_target_rate_hz": rate(target),
        "target_span_s": target[-1] - target[0] if len(target) >= 2 else None,
        "observer_callback_interval_ms": quantiles(deltas_ms(callback)),
        "target_interval_ms": target_stats,
        "target_minus_current_ms": horizon,
        "callback_minus_current_host_ms": quantiles((a-b) * 1000 for a, b in zip(callback, current)),
        "stable": stable,
    }


def display_budget(phase_clock, run_clock, display):
    if phase_clock is not None and phase_clock["stable"]:
        label, interval = "measured_phase_opportunities", phase_clock["target_interval_ms"]["median"]
    elif phase_clock is None and run_clock["stable"]:
        label, interval = "measured_run_opportunities_unaligned", run_clock["target_interval_ms"]["median"]
    else:
        hz = finite(display.get("mode_refresh_hz"), minimum=1, maximum=10000)
        return {"source": "reported_display_mode" if hz else "unknown",
                "interval_ms": 1000.0 / hz if hz else None, "hz": hz}
    return {"source": label, "interval_ms": interval, "hz": 1000.0 / interval}



def text_number(value, *, minimum=0, maximum=1e10):
    try:
        return finite(float(value), minimum=minimum, maximum=maximum)
    except (TypeError, ValueError):
        return None


def text_integer(value, *, minimum=0):
    value = value.strip() if isinstance(value, str) else ""
    return integer(int(value), minimum=minimum) if re.fullmatch(r"[0-9]{1,16}", value) else None


def read_metal(raw, issues):
    result = {"status": "absent", "footer": None, "rows": [], "invalid_rows": 0,
              "missing_trace_rows": None}
    if raw is None:
        issue(issues, "no_metal_trace", "No Metal presentation trace; actual presentation is unknown", "note")
        return result
    lines = raw.splitlines()
    if not lines or tuple(lines[0].split("\t")) != METAL_COLUMNS:
        result["status"] = "invalid"
        issue(issues, "invalid_metal_header", "Metal trace columns are unexpected")
        return result
    indices = set()
    footer_count = 0
    for line in lines[1:]:
        row = line.split("\t")
        if row and row[0] == "# end":
            footer_count += 1
            expected = ("submissions", "written", "overflow")
            if len(row) == 4 and tuple(item.partition("=")[0] for item in row[1:]) == expected:
                values = [text_integer(item.partition("=")[2]) for item in row[1:]]
                if all(v is not None for v in values):
                    result["footer"] = dict(zip(expected, values))
            continue
        if row and row[0].startswith("#"):
            continue
        if len(row) != len(METAL_COLUMNS) or footer_count:
            result["invalid_rows"] += 1
            continue
        index, surface, drawable, submitted, presented, callback, mode, status = row
        index = text_integer(index, minimum=1)
        surface = text_integer(surface, minimum=1)
        drawable_id = text_integer(drawable)
        submitted = text_number(submitted, minimum=1e-6)
        presented = text_number(presented)
        callback = text_number(callback, minimum=1e-6)
        if index is None or index in indices:
            result["invalid_rows"] += 1
            continue
        indices.add(index)
        if status in ("presented", "zero"):
            complete_timing = (
                mode in ("queue", "transaction") and surface is not None and drawable_id is not None
                and submitted is not None and presented is not None and callback is not None
                and submitted <= callback + HOST_TIMESTAMP_TOLERANCE_S
            )
            if not complete_timing or (status == "presented" and not (
                    presented > 0 and submitted - HOST_TIMESTAMP_TOLERANCE_S <= presented
                    <= callback + HOST_TIMESTAMP_TOLERANCE_S)) or (status == "zero" and presented != 0):
                # Keep the row as unknown when the timing fields contradict
                # what a documented completed callback could have reported.
                status = "invalid"
        elif status not in METAL_STATES:
            status = "invalid"
        result["rows"].append({
            "index": index, "surface": surface, "drawable_id": drawable_id,
            "submitted_s": submitted, "presented_s": presented,
            "callback_s": callback, "mode": mode if mode in ("queue", "transaction") else None,
            "status": status,
        })
    footer = result["footer"]
    trace_rows = len(indices)
    # Count recorder omissions, not display drops. Missing callback rows
    # are different: they have a recorded submission and no completion.
    result["missing_trace_rows"] = max(0, footer["submissions"] - trace_rows) if footer else None
    contiguous = not indices or (min(indices) == 1 and max(indices) == trace_rows)
    result["status"] = "complete" if (
        footer_count == 1 and footer and not result["invalid_rows"] and contiguous
        and footer["overflow"] == 0 and footer["submissions"] == footer["written"] == trace_rows
    ) else "partial"
    if result["status"] == "partial":
        issue(issues, "incomplete_metal_trace",
              "Metal footer, counter, gap or overflow indicates incomplete presentation evidence")
    return result


def surface_key(row):
    return str(row["surface"]) if row["surface"] is not None else "unknown"


def metal_stats(submissions, presentations, budget, cap, active_duration=None):
    submitted_status = Counter(row["status"] for row in submissions)
    positive_times = [row["presented_s"] for row in presentations]
    times = sorted(set(positive_times))
    gaps = deltas_ms(times)
    latencies = [max(0.0, row["presented_s"] - row["submitted_s"]) * 1000.0
                 for row in submissions if row["status"] == "presented"]
    coverage = (times[-1] - times[0]) / active_duration if times and active_duration else None
    quality = (
        "not_available" if len(times) < 2 else
        "sample_only" if active_duration is None or len(times) < MIN_ACTIVE_PRESENTS
        or coverage < MIN_ACTIVE_PRESENT_COVERAGE else "phase_covered"
    )
    return {
        "submission_rows": len(submissions), "by_status": {key: submitted_status[key] for key in METAL_STATES},
        "explicit_zero_presented_time": submitted_status["zero"],
        "unknown_presentation_outcome": sum(submitted_status[name] for name in ("missing", "unsupported", "invalid")),
        "without_callback_timestamp": sum(row["callback_s"] is None for row in submissions),
        "positive_presentations": len(positive_times),
        "unique_presented_timestamps": len(times),
        "duplicate_presented_timestamps": len(positive_times) - len(times),
        "first_presented_s": times[0] if times else None,
        "last_presented_s": times[-1] if times else None,
        "observed_presentation_rate_hz": rate(times),
        "observed_presentation_coverage": coverage, "presentation_rate_quality": quality,
        "presentation_gap_ms": quantiles(gaps),
        "submission_to_presentation_ms": quantiles(latencies),
        "invalid_latency_count": submitted_status["presented"] - len(latencies),
        **budget_gaps(gaps, budget, cap),
    }


def summarize_metal(metal, ui, phases, issues, cap):
    rows = metal["rows"]
    groups = defaultdict(list)
    for row in rows:
        groups[surface_key(row)].append(row)
    if len(groups.keys() - {"unknown"}) > 1:
        issue(issues, "multiple_metal_surfaces",
              "Metal observations are split by surface; a combined displayed rate would double-count")
    if metal["status"] != "absent" and not rows:
        issue(issues, "no_metal_submissions", "Metal trace has no usable drawable rows", "note")
    invalid = sum(row["status"] == "invalid" for row in rows)
    if invalid:
        issue(issues, "metal_invalid_outcomes", f"{invalid} drawables have invalid presentation metadata")
    missing = sum(row["status"] == "missing" for row in rows)
    if missing:
        issue(issues, "metal_callbacks_missing",
              f"{missing} drawable submissions have no completion callback and unknown outcomes")

    epoch = ui["start_host_s"] if ui["timebase"] == HOST_CLOCK else None
    phase_aligned = epoch is not None and any(
        row["submitted_s"] is not None and
        any(epoch + lo <= row["submitted_s"] < epoch + hi for lo, hi in ui["phases"].values())
        for row in rows
    )
    if rows and not phase_aligned:
        issue(issues, "unmatched_metal_clock",
              "Metal timestamps cannot be placed inside UI phases on the same absolute clock")
    total = {
        **{k: v for k, v in metal.items() if k != "rows"},
        "phase_aligned": phase_aligned or False,
        "rows_without_submission_timestamp": sum(row["submitted_s"] is None for row in rows),
        "rows_without_callback_timestamp": sum(row["callback_s"] is None for row in rows),
        "by_status": {state: sum(row["status"] == state for row in rows) for state in METAL_STATES},
        "modes": sorted({row["mode"] for row in rows if row["mode"]}),
        "surfaces": {},
    }

    for key, records in groups.items():
        positive = [row for row in records if row["status"] == "presented"]
        total["surfaces"][key] = metal_stats(records, positive, {"interval_ms": None}, cap)
        if not phase_aligned:
            continue
        for name, phase in phases.items():
            lo, hi = epoch + phase["start_s"], epoch + phase["end_s"]
            inputs = [row for row in records if row["submitted_s"] is not None
                      and lo <= row["submitted_s"] < hi]
            displayed = [row for row in positive if lo <= row["presented_s"] < hi]
            if inputs or displayed:
                duration = phase["duration_s"] if name in ACTIVE_PHASES else None
                phase["metal_surfaces"][key] = metal_stats(
                    inputs, displayed, phase["display_budget"], cap, active_duration=duration,
                )
    return total


def transitions(values):
    return [value for i, value in enumerate(values) if not i or values[i-1] != value]


def library_workload(bounds, frames, toggles):
    """The Library starts visible. Its first measured callback may already be collapsed."""
    lo, hi = bounds
    states = transitions([frame[13] for frame in frames if frame[13] is not None])
    matches = []
    for i, (due, sent, visible) in enumerate(toggles):
        until = min(hi, due + LIBRARY_ACTION_STEP_S)
        on_schedule = math.isclose(due, lo + i * LIBRARY_ACTION_STEP_S, abs_tol=1e-6)
        matches.append(
            on_schedule and due <= sent < until and visible == i % 2
            and any(sent <= frame[1] < until and frame[13] == visible for frame in frames)
        )
    verified = len(toggles) == LIBRARY_ACTIONS and len(states) >= LIBRARY_ACTIONS and all(matches)
    return {
        "verified": verified, "states": states, "state_changes": max(0, len(states) - 1),
        "actions_dispatched": len(toggles), "states_confirmed_by_deadline": sum(matches),
    }


def scene(name, bounds, frames, budget, cap, clock, issues, library_toggles):
    lo, hi = bounds
    frames = [frame for frame in frames if lo <= frame[1] < hi]
    times = [f[1] for f in frames]
    stride_gaps = sum(b[0] - a[0] - 1 for a, b in zip(frames, frames[1:]))
    consecutive_gaps = [(b[1] - a[1]) * 1000 for a, b in zip(frames, frames[1:]) if b[0] == a[0] + 1]
    panels = [frame[4] for frame in frames]
    changes = transitions(panels)
    offsets = [frame[3] for frame in frames]
    span = max(offsets) - min(offsets) if offsets else None
    sizes = sorted({(round(f[6], 3), round(f[7], 3), round(f[8], 4)) for f in frames})
    capture_span = times[-1] - times[0] if times else 0.0
    coverage = capture_span / (hi - lo)
    focus = Counter(f[10] for f in frames)
    visibility = Counter(f[11] for f in frames)
    power = Counter(f[12] for f in frames)
    nonzero_ts = len(times) >= 2
    library = library_workload(bounds, frames, library_toggles) if name == "library" else None
    workload_ok = {
        "idle": bool(times),
        "scroll": span is not None and abs(span - SCROLL_TARGET_PT) <= SCROLL_TOLERANCE_PT,
        "drawer": set(changes) == {0, 1, 2, 3},
        "library": library is not None and library["verified"],
    }[name]
    if not workload_ok and name != "idle":
        if name == "scroll":
            detail = f"scroll span {span} pt; expected about 1000 pt"
        elif name == "drawer":
            detail = f"drawer sampled panels {sorted(set(changes))}; expected 0, 1, 2 and 3"
        else:
            detail = f"Library reported {library['states_confirmed_by_deadline']}/{LIBRARY_ACTIONS} alternating target states in time"
        issue(issues, f"{name}_workload_incomplete", detail, "error")
    if stride_gaps:
        issue(issues, "ui_sequence_missing", f"{name}: {stride_gaps} frame indices are absent")
    if len(consecutive_gaps) < 20 and name != "idle":
        issue(issues, "sparse_ui_samples", f"{name}: only {len(consecutive_gaps)} consecutive callback intervals; tail percentiles are weak")
    if name != "idle" and nonzero_ts and coverage < .5:
        issue(issues, "short_phase_coverage", f"{name}: callbacks span less than half the defined phase")
    if name != "idle" and focus[0]:
        issue(issues, "ui_unfocused", f"{name}: {focus[0]} sampled app callbacks were unfocused")
    if name != "idle" and visibility[0]:
        issue(issues, "ui_not_visible", f"{name}: {visibility[0]} sampled app callbacks were not visible")
    return {
        "start_s": lo, "end_s": hi, "duration_s": hi-lo,
        "workload_observed": workload_ok,
        "observed_app_callbacks": len(times), "first_callback_s": times[0] if times else None,
        "last_callback_s": times[-1] if times else None, "callback_coverage": coverage if times else None,
        "observed_callback_rate_hz": rate(times), "app_callback_gap_ms": quantiles(consecutive_gaps),
        "app_callback_gaps_over_ms": {
            str(ms): gaps_above(consecutive_gaps, ms) for ms in (25, 50, 100)
        },
        "app_callback_gaps_over_3_cap_periods": gaps_above(
            consecutive_gaps, CAP_HEALTH_BURST_PERIODS * 1000.0 / cap
        ) if cap else None,
        "missing_ui_sequence_indices": stride_gaps,
        "ui_work_ms": quantiles(f[2] for f in frames),
        "passes": {"total": sum(f[5] for f in frames), "multiple_pass_callbacks": sum(f[5] > 1 for f in frames)},
        "viewport_width_height_scale": sizes,
        "ui_reported_screen_hz": sorted({f[9] for f in frames if f[9] is not None}),
        "focused_callbacks": focus[1], "unfocused_callbacks": focus[0],
        "visible_callbacks": visibility[1], "not_visible_callbacks": visibility[0],
        "unknown_visibility_callbacks": visibility[-1],
        "power_budget": {"normal": power[0], "saver": power[1], "background": power[2]},
        "scroll_span_pt": span, "scroll_travel_pt": sum(abs(b-a) for a, b in zip(offsets, offsets[1:])) if offsets else None,
        "panels_observed": sorted(set(changes)), "panel_sequence": changes,
        **({"library": library} if library is not None else {}),
        "display_clock": clock, "display_budget": budget,
        "metal_surfaces": {},
        **budget_gaps(consecutive_gaps, budget, cap),
    }


def summarize_run(root, run_id):
    issues = []
    path = lambda suffix: root / (run_id + suffix)
    run = envelope(read_object(path(".run.json"), issues, required=True), run_id, issues)
    ui = read_ui(read_object(path(".ui.json"), issues, required=True), issues)
    display = read_display(read_object(path(".display.json"), issues), issues)
    if display["host"].get("virtualized") is True:
        issue(issues, "virtualized_host", "Hosted macOS results cannot establish physical ProMotion cadence", "note")
    if display["window"].get("frontmost") is False:
        issue(issues, "window_not_frontmost", "Display probe saw a window behind another app")
    if display["window"].get("display_intersection_fraction") is not None and display["window"]["display_intersection_fraction"] < .95:
        issue(issues, "window_split_or_offscreen", "The test window did not lie wholly on the selected display")
    clock = display["clock"]
    reliable_clock = clock["invalid_rows"] == 0 and clock["timebase"] in HOST_CLOCKS
    run_clock = clock_metrics(clock["samples"], reliable=reliable_clock)
    if clock["samples"] and not run_clock["stable"]:
        issue(issues, "variable_or_sparse_display_clock",
              "Display opportunities were not stable enough for one measured refresh budget", "note")
    align = (
        ui["timebase"] == HOST_CLOCK and ui["start_host_s"] is not None
        and clock["timebase"] in HOST_CLOCKS
    )
    phases = {}
    for name, (lo, hi) in ui["phases"].items():
        sample_slice = [s for s in clock["samples"] if lo <= s[2] - ui["start_host_s"] < hi] if align else []
        phase_clock = clock_metrics(sample_slice, reliable=reliable_clock) if align else None
        budget = display_budget(phase_clock, run_clock, display["display"])
        phases[name] = scene(name, (lo, hi), ui["frames"], budget, run["cap"], phase_clock, issues,
                             ui["library_toggles"])
    for key in ("active_hooks", "hidden_hooks"):
        if run[key] is not None and ui[key] is not None and run[key] != ui[key]:
            issue(issues, "hook_count_disagreement", f"Run and UI disagree on {key}", "error")
    if run["ui_callbacks"] is not None and run["ui_callbacks"] != len(ui["frames"]):
        issue(issues, "ui_count_disagreement", "The runner's callback count differs from usable UI rows", "error")
    elapsed = run["elapsed_s"]
    if elapsed and any(phase["end_s"] > elapsed + .5 for phase in phases.values()):
        issue(issues, "phase_exceeds_process", "A UI phase ends after the recorded process elapsed time", "error")

    metal = summarize_metal(
        read_metal(read_local(path(".metal.tsv"), issues), issues),
        ui, phases, issues, run["cap"],
    )
    return {
        **run, "state": "partial" if any(i["level"] == "error" for i in issues) else "recorded",
        "renderer": ui["renderer"], "adapter": ui["adapter"], "ui_timebase": ui["timebase"],
        "ui_start_host_s": ui["start_host_s"], "ui_rows_retained": len(ui["frames"]),
        "ui_invalid_rows": ui["invalid_rows"], "phases": phases,
        "ui_hook_counts": {key: ui[key] for key in ("active_hooks", "hidden_hooks")},
        **{
            summary: {"count": len(ui[key]), "actions": [row[2] for row in ui[key]],
                      "dispatch_delay_ms": quantiles((row[1]-row[0]) * 1000 for row in ui[key])}
            for key, summary in (("toggles", "toggle_timing"), ("library_toggles", "library_toggle_timing"))
        },
        "display": {**display, "clock": {**{k: v for k, v in clock.items() if k != "samples"},
                                         "phase_aligned": align and bool(clock["samples"]),
                                         "statistics": run_clock}},
        "metal": metal, "issues": issues,
    }



def difference(stock, motion):
    if stock is None or motion is None:
        return None
    return {"stock": stock, "motion": motion, "difference": motion - stock,
            "percent_difference": 100.0 * (motion / stock - 1) if stock else None}


def one_surface(run, name):
    surfaces = run["phases"].get(name, {}).get("metal_surfaces", {})
    if len(surfaces) == 1 and "unknown" not in surfaces:
        return next(iter(surfaces.values()))
    return None


def comparable_pair(stock, motion):
    mismatch = []
    caveats = []
    backend_changes = []
    for run in (stock, motion):
        if run["state"] != "recorded":
            mismatch.append(f"{run['arm']} has an incomplete run or workload")
        window = run["display"]["window"]
        if window.get("frontmost") is False:
            mismatch.append(f"{run['arm']} window was not frontmost")
        intersection = window.get("display_intersection_fraction")
        if intersection is not None and intersection < .95:
            mismatch.append(f"{run['arm']} straddled displays or was partly offscreen")
    for key in ("os", "arch", "renderer", "adapter", "host_id", "pair_id", "workload", "requested_size"):
        a, b = stock.get(key), motion.get(key)
        if a is not None and b is not None and a != b:
            bucket = backend_changes if key in ("renderer", "adapter") else mismatch
            bucket.append(f"different {key}: {a} vs {b}")
        elif key in ("os", "renderer") and (a is None or b is None):
            mismatch.append(f"{key} unknown")
        elif key == "adapter" and (a is None or b is None):
            caveats.append("adapter identity is incomplete")
    for section, keys in (
        ("host", ("runner_arch", "os_build", "hardware_model", "virtualized")),
        ("display", ("mode_pixel_width", "mode_pixel_height", "backing_scale", "mode_refresh_hz")),
    ):
        for key in keys:
            a, b = (run["display"][section].get(key) for run in (stock, motion))
            if a is not None and b is not None and a != b:
                mismatch.append(f"different {section} {key}")
    if any(not run["display"]["display"] for run in (stock, motion)):
        caveats.append("display metadata missing")
    if any(run["display"]["host"].get("virtualized") is not False for run in (stock, motion)):
        caveats.append("virtualized or unconfirmed physical display; not proof of ProMotion")
    for phase in ACTIVE_PHASES:
        a, b = (run["phases"].get(phase) for run in (stock, motion))
        if phase == "library" and a is None and b is None:
            continue
        if a is None or b is None:
            mismatch.append(f"{phase} timing window unavailable")
            continue
        if not (a["workload_observed"] and b["workload_observed"]):
            mismatch.append(f"{phase} workload did not match the prescribed stimulus")
        if not math.isclose(a["duration_s"], b["duration_s"], rel_tol=.02, abs_tol=.1):
            mismatch.append(f"{phase} durations differ")
        if (len(a["viewport_width_height_scale"]) != 1 or
                a["viewport_width_height_scale"] != b["viewport_width_height_scale"]):
            mismatch.append(f"{phase} viewport or scale differs or changed during capture")
        if any(x["app_callback_gap_ms"]["n"] < 2 or (x["callback_coverage"] or 0) < .5 for x in (a, b)):
            mismatch.append(f"{phase} callback coverage is insufficient")
        if any(x["unfocused_callbacks"] or x["not_visible_callbacks"] for x in (a, b)):
            mismatch.append(f"{phase} ran unfocused or out of view")
        if any(x["power_budget"]["saver"] or x["power_budget"]["background"] for x in (a, b)):
            mismatch.append(f"{phase} did not remain at the normal power budget")
        if any(x["unknown_visibility_callbacks"] for x in (a, b)):
            caveats.append(f"{phase} visibility partly unknown")
        if any(x["missing_ui_sequence_indices"] for x in (a, b)):
            caveats.append(f"{phase} frame telemetry sequence has holes")
        hz, other_hz = a["display_budget"]["hz"], b["display_budget"]["hz"]
        if hz and other_hz and not math.isclose(hz, other_hz, rel_tol=.05):
            caveats.append(f"{phase} observed display opportunity budgets differ")
        if hz is None or other_hz is None:
            caveats.append(f"{phase} display budget unknown")
        elif not a["display_budget"]["source"].startswith("measured") or not b["display_budget"]["source"].startswith("measured"):
            caveats.append(f"{phase} display budget includes a mode estimate")
        if (phase == "scroll" and a["scroll_travel_pt"] is not None and b["scroll_travel_pt"] is not None
                and not math.isclose(a["scroll_travel_pt"], b["scroll_travel_pt"], rel_tol=.06, abs_tol=50)):
            mismatch.append("scroll travel differs despite similar range")
        if phase == "drawer" and a["panel_sequence"] != b["panel_sequence"]:
            mismatch.append("drawer panel sequences differ")
    for key in ("toggle_timing", "library_toggle_timing"):
        if stock[key]["actions"] != motion[key]["actions"]:
            mismatch.append(f"recorded {key.replace('_', ' ')} dispatch sequences differ")
    if stock.get("observers_requested") != motion.get("observers_requested") or (
            (stock["metal"]["status"] == "absent") != (motion["metal"]["status"] == "absent")):
        caveats.append("observation work may differ between arms; process resources include instrumentation")
    if backend_changes:
        caveats.extend(backend_changes)
        caveats.append("products as run only; cannot attribute differences to code alone or compare presentation rates across renderers")
    state = ("unmatched" if mismatch else "product_defaults" if backend_changes
             else "qualified" if caveats else "matched")
    result = {
        "cap": stock["cap"], "trial": stock["trial"], "state": state,
        "stock_id": stock["id"], "motion_id": motion["id"],
        "stock_revision": stock["revision"], "motion_revision": motion["revision"],
        "mismatches": mismatch, "caveats": caveats,
        "process_comparison_exclusion": None, "display_comparison_exclusions": {},
        "metrics": {},
    }
    if mismatch:
        return result
    if (not math.isclose(stock["elapsed_s"], motion["elapsed_s"], rel_tol=.08, abs_tol=.4)
            or any(stock.get(k) != motion.get(k) for k in ("cpu_method", "rss_method"))):
        result["process_comparison_exclusion"] = "process elapsed time or resource-collection methods differ"
    else:
        for k in ("cpu_s", "peak_rss_mib"):
            result["metrics"][k] = difference(stock[k], motion[k])
    for name in PHASES:
        a, b = (run["phases"].get(name) for run in (stock, motion))
        if not a or not b:
            continue
        metrics = result["metrics"][name] = {}
        for key in ("observed_callback_rate_hz", "observed_app_callbacks"):
            metrics[key] = difference(a[key], b[key])
        for key in ("ui_work_ms", "app_callback_gap_ms"):
            metrics[key] = {stat: difference(a[key][stat], b[key][stat])
                            for stat in ("median", "p95", "p99")}
        # A paired Metal rate needs a same-epoch, complete, single-surface
        # record in both arms. Independent positive values still appear.
        ma, mb = (one_surface(run, name) for run in (stock, motion))
        if backend_changes:
            exclusion = "cross-renderer or adapter comparison; no comparative presentation evidence"
        elif (not ma or not mb or any(
                run["metal"]["status"] != "complete" or not run["metal"]["phase_aligned"]
                or len(run["metal"]["surfaces"]) != 1 for run in (stock, motion))):
            exclusion = "complete Metal evidence unavailable for both arms"
        elif stock["metal"]["modes"] != motion["metal"]["modes"]:
            exclusion = "Metal present modes differ"
        elif any(s["unknown_presentation_outcome"] or s["presentation_rate_quality"] != "phase_covered"
                 for s in (ma, mb)):
            exclusion = "drawable outcomes are unknown or there are too few presents across the phase"
        else:
            exclusion = None
            metrics["observed_presentation_rate_hz"] = difference(
                ma["observed_presentation_rate_hz"], mb["observed_presentation_rate_hz"]
            )
            for key in ("presentation_gap_ms", "submission_to_presentation_ms"):
                metrics[key] = {stat: difference(ma[key][stat], mb[key][stat])
                                for stat in ("median", "p95", "p99")}
        if exclusion:
            result["display_comparison_exclusions"][name] = exclusion
    return result


def pairs_for(runs):
    groups = defaultdict(list)
    for run in runs:
        key = (run["cap"], run["trial"], run.get("pair_id"))
        if run["arm"] is not None and key[0] is not None and key[1] is not None:
            groups[key].append(run)
    for (cap, trial, pair_id), items in sorted(groups.items(), key=lambda kv: (*kv[0][:2], kv[0][2] or "")):
        indices = {arm: [r for r in items if r["arm"] == arm] for arm in ("stock", "motion")}
        if all(len(values) == 1 for values in indices.values()):
            pair = comparable_pair(indices["stock"][0], indices["motion"][0])
        else:
            dedup = {f"{arm}_ids": [r["id"] for r in by_arm] for arm, by_arm in indices.items()}
            cap_sanity = bool(cap and indices["motion"] and not indices["stock"] and len(items) == 1)
            pair = {"cap": cap, "trial": trial, "state": "cap_sanity" if cap_sanity else "unmatched",
                    "mismatches": [] if cap_sanity else ["requires one stock and one Motion run at the same cap and trial"],
                    "caveats": ["single Motion cap sanity trial; no stock delta"] if cap_sanity else [],
                    "metrics": {}, **dedup}
        if pair_id is not None:
            pair["pair_id"] = pair_id
        yield pair



COHORT_FIELDS = (
    ("cpu_s",), ("peak_rss_mib",), ("idle", "observed_app_callbacks"),
    *((phase, "observed_callback_rate_hz") for phase in ACTIVE_PHASES),
    *((phase, family, q) for phase in ACTIVE_PHASES
      for family in ("ui_work_ms", "app_callback_gap_ms", "presentation_gap_ms",
                     "submission_to_presentation_ms")
      for q in ("median", "p95", "p99")),
    *((phase, "observed_presentation_rate_hz") for phase in ACTIVE_PHASES),
)


def cohorts_for(runs, pairs):
    """Robust repeated-result overview; distinct renderer configurations are never pooled."""
    by_id = {run["id"]: run for run in runs}
    grouped = defaultdict(list)
    keys_by_group = {}
    for pair in pairs:
        if pair["state"] not in ("matched", "qualified", "product_defaults"):
            continue
        controls = []
        for arm in ("stock", "motion"):
            run = by_id[pair[f"{arm}_id"]]
            # Bundle identity, runtime renderer, and verified control settings.
            # Actual windows can be under different dynamic refresh schedules;
            # keep reported mode and target geometry in the group key.
            controls.append({
                **{k: run.get(k) for k in ("arm", "revision", "renderer", "adapter", "os", "arch",
                                         "host_id", "workload", "requested_size", "observers_requested")},
                "viewport": run["phases"]["scroll"]["viewport_width_height_scale"][0],
                "phase_durations_s": {name: round(phase["duration_s"], 3)
                                      for name, phase in run["phases"].items()},
                "hardware_model": run["display"]["host"].get("hardware_model"),
                "os_build": run["display"]["host"].get("os_build"),
                "mode_refresh_hz": run["display"]["display"].get("mode_refresh_hz"),
            })
        key = (pair["cap"], pair["state"], json.dumps(controls, sort_keys=True))
        keys_by_group[key] = controls
        grouped[key].append(pair)
    for (cap, state, controls_key), items in sorted(grouped.items()):
        metrics = {}
        for path in COHORT_FIELDS:
            observations = []
            for pair in items:
                node = pair["metrics"]
                for key in path:
                    node = mapping(node).get(key)
                if node:
                    observations.append(node)
            if observations:
                metrics[".".join(path)] = {
                    "paired_n": len(observations),
                    **{
                        key + "_median": quantiles(x[key] for x in observations if x[key] is not None)["median"]
                        for key in ("stock", "motion", "difference", "percent_difference")
                    },
                }
        yield {
            "cap": cap, "state": state, "pair_n": len(items),
            "runs": [{"stock": pair["stock_id"], "motion": pair["motion_id"]} for pair in items],
            "controls": keys_by_group[(cap, state, controls_key)], "metrics": metrics,
        }




def active_scroll_rate(run):
    """Return app cadence only if the phase actually exercised the workload."""
    phase = run["phases"].get("scroll", {})
    if (run["state"] != "recorded" or not phase.get("workload_observed")
            or (phase.get("callback_coverage") or 0) < .75
            or phase["app_callback_gap_ms"]["n"] < 20 or phase["missing_ui_sequence_indices"]
            or phase["unfocused_callbacks"] or phase["not_visible_callbacks"]
            or phase["power_budget"]["background"] or phase["power_budget"]["saver"]):
        return None
    return phase["observed_callback_rate_hz"]


def cap_controls_match(capped, default):
    if any(capped.get(k) != default.get(k) for k in (
            "revision", "os", "arch", "renderer", "adapter", "workload", "requested_size",
            "host_id", "observers_requested", "binary_sha256",
    )):
        return False
    left, right = (run["phases"]["scroll"] for run in (capped, default))
    if (len(left["viewport_width_height_scale"]) != 1
            or left["viewport_width_height_scale"] != right["viewport_width_height_scale"]
            or not math.isclose(left["duration_s"], right["duration_s"], rel_tol=.02, abs_tol=.1)
            or not math.isclose(left["scroll_travel_pt"], right["scroll_travel_pt"], rel_tol=.06, abs_tol=50)):
        return False
    for section, keys in (("display", ("mode_pixel_width", "mode_pixel_height", "mode_refresh_hz")),
                          ("host", ("hardware_model", "os_build"))):
        for key in keys:
            a, b = (run["display"][section].get(key) for run in (capped, default))
            if a is not None and b is not None and a != b:
                return False
    return True


def cap_display_blocker(run, cap):
    """Strict health needs sustained observations from the measured capped phase."""
    phase = run["phases"]["scroll"]
    if (phase["callback_coverage"] or 0) < CAP_HEALTH_MIN_COVERAGE:
        return "app callbacks did not cover at least 90% of active scrolling"
    window = run["display"]["window"]
    if window.get("frontmost") is False or (window.get("display_intersection_fraction") is not None
            and window["display_intersection_fraction"] < .95):
        return "frontmost, fully visible display placement could not be verified"
    clock = phase["display_clock"]
    budget = phase["display_budget"]
    if (budget["source"] != "measured_phase_opportunities"
            or run["display"]["clock"]["status"] != "available"
            or not clock or not clock["stable"]
            or (clock["target_span_s"] or 0) < phase["duration_s"] * CAP_HEALTH_MIN_COVERAGE
            or (clock["observed_target_rate_hz"] or 0) < budget["hz"] * CAP_HEALTH_MIN_COVERAGE):
        return "no sustained, phase-aligned display opportunity measurement"
    if budget["hz"] < cap * CAP_HEALTH_DISPLAY_TOLERANCE:
        return "the measured display opportunity rate was below the requested cap"
    return None


def cap_regression_check(run, uncapped_runs):
    """Check one capped Motion run against same-binary uncapped Motion runs.

    Inputs are dicts returned by summarize_run. This intentionally needs no
    stock arm or Metal trace, so a dedicated capped/uncapped rerun can call
    it directly. Only fresh, sustained same-phase evidence can fail a gate.
    """
    cap = run["cap"]
    if run["arm"] != "motion" or not cap:
        raise ValueError("cap_regression_check requires a capped Motion run")
    limit = cap * 1.05
    floor = cap * CAP_HEALTH_MIN_RATE
    observed = active_scroll_rate(run)
    matched = [
        (base, hz) for base in uncapped_runs if observed is not None and base["arm"] == "motion"
        and base["cap"] == 0 and (hz := active_scroll_rate(base)) is not None
        and cap_controls_match(run, base)
    ]
    ref = quantiles(hz for _, hz in matched)

    phase = run["phases"].get("scroll", {})
    p95_gap = phase.get("app_callback_gap_ms", {}).get("p95")
    opportunity_hz = phase.get("display_budget", {}).get("hz")
    burst_gaps = phase.get("app_callback_gaps_over_3_cap_periods")
    burst_threshold = CAP_HEALTH_BURST_PERIODS * 1000.0 / cap
    burst_count = (max(CAP_HEALTH_MIN_BURSTS, math.ceil(burst_gaps["of"] * CAP_HEALTH_BURST_FRACTION))
                   if burst_gaps else None)
    flags = []
    if observed is not None and observed < floor:
        flags.append("severe_underspeed")
    if burst_count is not None and burst_gaps["count"] >= burst_count:
        flags.append("repeated_long_gaps")

    faster_healthy = []
    if observed is None:
        blocker = "active scroll capture was missing, sparse, unfocused or invalid"
    else:
        blocker = cap_display_blocker(run, cap)
        sha = run.get("binary_sha256")
        if blocker is None and not re.fullmatch(r"[0-9a-f]{64}", sha or ""):
            blocker = "no validated binary fingerprint for the capped and uncapped traces"
        if blocker is None:
            for base, hz in matched:
                control_gap = base["phases"]["scroll"]["app_callback_gap_ms"]["p95"]
                if (base["binary_sha256"] == sha and hz > limit and control_gap is not None
                        and control_gap <= 2 * 1000.0 / cap and cap_display_blocker(base, cap) is None):
                    faster_healthy.append(base["id"])
            faster_healthy = sorted(set(faster_healthy))
            if len(faster_healthy) < CAP_HEALTH_MIN_CONTROLS:
                blocker = "need at least two faster, steady uncapped controls from the same binary"
    guard_applies = blocker is None and ref["median"] is not None and ref["median"] > limit
    if blocker is None and not guard_applies:
        blocker = "matched uncapped median did not demonstrate a faster opportunity"

    if observed is None:
        state, reason = "not_exercised", blocker
    elif not matched:
        state, reason = "not_exercised", "no same-binary, same-renderer uncapped Motion scroll reference"
    elif ref["median"] <= limit:
        if opportunity_hz is not None and opportunity_hz <= limit:
            state, reason = "display_or_renderer_bound", "uncapped callback cadence and the display budget did not exceed the cap tolerance"
        else:
            state, reason = "not_exercised", "uncapped callback cadence did not demonstrate a faster opportunity"
    elif guard_applies and flags:
        reasons = []
        if "severe_underspeed" in flags:
            reasons.append(f"{observed:.1f} callbacks/s is below the severe underspeed floor of {floor:g}/s")
        if "repeated_long_gaps" in flags:
            reasons.append(f"{burst_gaps['count']}/{burst_gaps['of']} callback gaps exceeded {burst_threshold:g} ms")
        state, reason = "severe_callback_regression", "; ".join(reasons)
    elif flags:
        state, reason = "not_exercised", f"slow or bursty callbacks observed, but {blocker}"
    elif observed > limit:
        state, reason = "above_callback_ceiling", "effective app callback cadence exceeded the cap tolerance"
    elif guard_applies:
        state, reason = "consistent_with_callback_ceiling", "callback cadence stayed within tolerance without severe underspeed or repeated long gaps"
    else:
        state, reason = "consistent_with_callback_ceiling", f"no overshoot observed; strict health was inconclusive: {blocker}"
    return {
        "run_id": run["id"], "cap": cap, "trial": run["trial"], "state": state, "reason": reason,
        "cap_tolerance_hz": limit, "active_scroll_callback_hz": observed,
        "matched_uncapped_runs": [base["id"] for base, _ in matched], "uncapped_callback_hz": ref,
        "display_opportunity_hz": opportunity_hz,
        "guard_applies": guard_applies, "guard_limitation": blocker,
        "faster_healthy_control_ids": faster_healthy, "severe_underspeed_floor_hz": floor,
        "active_scroll_gap_p95_ms": p95_gap, "gaps_over_3_cap_periods": burst_gaps,
        "min_long_gap_count_to_fail": burst_count, "observed_red_flags": flags,
    }


def cap_sanity_for(runs):
    for run in runs:
        if run["arm"] == "motion" and run["cap"]:
            yield cap_regression_check(run, runs)



METHODOLOGY = [
    "App callback rate is (observed frame starts − 1) / first-to-last elapsed seconds, not displayed FPS. "
    "Gap tails use adjacent recorded frame indices only; missing trace rows are not slow frames. "
    "UI work includes all UI passes in a callback, not GPU work.",
    "Metal rate uses positive drawable presentation timestamps on each surface, deduplicated and timed "
    "from the first to last observed timestamp. It is not command submission, callback arrival or physical "
    "panel refresh. For a phase, presentation is attributed by presented time; zero/unknown and latency "
    "statistics are attributed by submission time. A comparable observed rate requires at least ten distinct "
    "timestamps spanning at least 90% of each active phase; shorter observations are sample-only.",
    "A zero presentedTime is an observed Metal callback with no positive presentation timestamp; Apple "
    "allows not yet presented or dropped. Missing callbacks, unsupported/invalid outcomes, recorder omissions "
    "and long gaps are separate observations. No dropped-frame count is inferred.",
    "A display clock observes opportunities only. Stable measured opportunities take precedence over a "
    "reported mode estimate. Maximum FPS is a capability, not a measured rate. "
    "A raw gap over 1.5× the display budget is only a timing count and may be intentional with a lower cap or during idle.",
    "Percentiles are per-run linear interpolation. Resources are whole-process CPU seconds and peak resident "
    "memory, not steady-state/GPU consumption. Same-renderer pairs and products-as-run comparisons are separate, and each uses the median of per-trial statistics. "
    "Hosted VM results do not establish physical ProMotion performance.",
    "Cap checks use effective app callback cadence during active scrolling, with 5% tolerance. They "
    "exercise a limit only if comparable uncapped Motion callbacks ran faster. They do not prove "
    "every individual callback met the limit or that a physical display presented at that rate.",
    "Strict cap health rejects delivery below 75% of target or at least 5% (minimum three) of gaps "
    "longer than three cap intervals, only with sustained, adequate same-phase display opportunities "
    "and two faster, steady same-binary controls. Metal presentation outcomes do not determine this gate.",
]


def summarize(root):
    root = Path(root)
    runs = [summarize_run(root, file.name[:-len(".run.json")]) for file in sorted(root.glob("*.run.json"))]
    runs.sort(key=lambda row: (row["cap"] if row["cap"] is not None else -1,
                               row["trial"] if row["trial"] is not None else -1,
                               row["arm"] or "", row["id"]))
    pairs = list(pairs_for(runs))
    ids = {run["id"] for run in runs}
    orphaned = sorted(
        path.name for suffix in (".ui.json", ".display.json", ".metal.tsv")
        for path in root.glob("*" + suffix) if path.name[:-len(suffix)] not in ids
    )
    return {
        "schema_version": SCHEMA_VERSION,
        "status": "no_runs" if not runs else "partial" if any(r["state"] != "recorded" for r in runs) else "recorded",
        "runs": runs, "paired_comparisons": pairs, "orphaned_companions": orphaned,
        "cohorts": list(cohorts_for(runs, pairs)),
        "cap_sanity": list(cap_sanity_for(runs)),
        "methodology": METHODOLOGY,
    }


def esc(value):
    text = str(value).encode("utf-8", errors="replace").decode("utf-8").replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    # Driver/model strings are data, not Markdown or HTML.
    text = re.sub(r"([\\|\[\]()*_#\x60])", r"\\\1", text)
    return " ".join(text.split())


def show(value, digits=2):
    return f"{value:.{digits}f}" if value is not None else "—"


def tail(stats):
    return "/".join(show(stats[key]) for key in ("median", "p95", "p99"))


def count_gap(value):
    return f"{value['count']}/{value['of']}" if value else "—"


def markdown(report):
    lines = ["# Spotifast Motion benchmark", ""]
    runs = report["runs"]
    if not runs:
        lines.append("No run records were produced. There is no performance result to compare.")
    else:
        lines.extend([
            f"{len(runs)} run(s). Cap 0 means follow the display/default behavior. "
            "Full per-run percentiles, clock data and validation notes are in summary.json.",
            "", "## Stock → Motion, at matched workload and viewport", "",
        ])
        for cohort in report["cohorts"]:
            stock, motion = cohort["controls"]
            backend = f"{esc(stock['renderer'])} → {esc(motion['renderer'])}"
            qualification = cohort["state"].replace("_", " ")
            if cohort["state"] == "product_defaults":
                qualification += "; renderer/adapter changes included, not isolated"
            lines.extend([
                f"**Cap {cohort['cap']}, {cohort['pair_n']} pair(s), {backend} ({qualification}).**",
                "| Process CPU s | Peak RSS MiB | Scroll app Hz / gap p95 ms | Drawer app Hz / gap p95 ms |",
                "| ---: | ---: | ---: | ---: |",
            ])
            def cohorts_cell(*fields):
                return " / ".join(
                    (f"{show(item['stock_median'], digits)} → {show(item['motion_median'], digits)}"
                     if (item := cohort["metrics"].get(field)) else "—")
                    for field, digits in fields
                )
            cells = [
                cohorts_cell(("cpu_s", 2)), cohorts_cell(("peak_rss_mib", 1)),
                cohorts_cell(("scroll.observed_callback_rate_hz", 1), ("scroll.app_callback_gap_ms.p95", 2)),
                cohorts_cell(("drawer.observed_callback_rate_hz", 1), ("drawer.app_callback_gap_ms.p95", 2)),
            ]
            lines.extend(["| " + " | ".join(cells) + " |", ""])
        if not report["cohorts"]:
            lines.extend(["No stock/Motion pair met the workload and environment checks.", ""])

        library_present = any("library" in run["phases"] for run in runs)
        headings = " | ".join(
            label + ": Hz · gap ms p50/95/99 · > budget"
            for label in (["Scroll", "Drawer", "Library"] if library_present else ["Scroll", "Drawer"])
        )
        lines.extend([
            "## Per-run app timing", "",
            f"| Run · cap · trial | Renderer / viewport | State | CPU s / peak MiB | Idle callbacks | {headings} |",
            "| --- | --- | --- | ---: | ---: | ---: | ---: |" + (" ---: |" if library_present else ""),
        ])
        for run in runs:
            phases = run["phases"]
            views = phases.get("scroll", {}).get("viewport_width_height_scale", [])
            viewport = (f"{views[0][0]:g}×{views[0][1]:g} at {views[0][2]:g}×" if len(views) == 1
                        else "varied" if views else "unknown")
            def scene_cell(name):
                phase = phases.get(name)
                if not phase:
                    return "—"
                budget = phase["display_budget"]
                suffix = (" measured" if budget["source"].startswith("measured") else " mode")
                timing = f"{show(phase['observed_callback_rate_hz'], 1)} · {tail(phase['app_callback_gap_ms'])}"
                gaps = count_gap(phase["above_1_5x_display_budget"])
                if budget["hz"]:
                    return f"{timing} · {gaps} ({show(budget['hz'], 1)} Hz{suffix})"
                long = phase["app_callback_gaps_over_ms"]
                return f"{timing} · {count_gap(long['50'])} >50 ms (budget unknown)"
            lines.append(
                f"| {esc(run['id'])} · {run['cap'] if run['cap'] is not None else '—'} · "
                f"{run['trial'] if run['trial'] is not None else '—'} | {esc(run['renderer'] or 'unknown')} / {viewport} | "
                f"{run['state']} | {show(run['cpu_s'])} / {show(run['peak_rss_mib'], 1)} | "
                f"{phases.get('idle', {}).get('observed_app_callbacks', '—')} | {scene_cell('scroll')} | {scene_cell('drawer')} |"
                + (f" {scene_cell('library')} |" if library_present else "")
            )

        if report["cap_sanity"]:
            lines.extend([
                "", "## Frame-rate cap sanity checks", "",
                "| Cap | Active scroll callbacks/s | Matched uncapped callbacks/s, median | Gap p95 ms | Gaps >3 cap periods | Result |",
                "| ---: | ---: | ---: | ---: | ---: | --- |",
            ])
            for cap in report["cap_sanity"]:
                lines.append(
                    f"| {cap['cap']} | {show(cap['active_scroll_callback_hz'], 1)} | "
                    f"{show(cap['uncapped_callback_hz']['median'], 1)} | {show(cap['active_scroll_gap_p95_ms'])} | "
                    f"{count_gap(cap['gaps_over_3_cap_periods'])} | "
                    f"{'**FAIL:** ' if cap['state'] == 'severe_callback_regression' else ''}{esc(cap['reason'])} |"
                )

        lines.extend(["", "## Actual Metal drawable timestamps", ""])
        if all(not run["metal"]["surfaces"] for run in runs):
            lines.append("No Metal timing evidence was recorded. Displayed FPS is unknown.")
        else:
            lines.extend([
                "| Run · trace state | Phase · surface | Observed presents/s | Unique positive times / zero / unknown | Present gap ms p50/95/99 | Submit → present ms p50/95/99 | >1.5× display budget |",
                "| --- | --- | ---: | ---: | ---: | ---: | ---: |",
            ])
            for run in runs:
                scopes = [(name, phase["metal_surfaces"]) for name, phase in run["phases"].items()
                          if name != "idle" and phase["metal_surfaces"]]
                if not scopes:
                    scopes = [("whole trace", run["metal"]["surfaces"])]
                if not any(surface_map for _, surface_map in scopes):
                    lines.append(f"| {esc(run['id'])} · {run['metal']['status']} | — | — | — | — | — | — |")
                for name, surfaces in scopes:
                    for surface, stat in surfaces.items():
                        presents = show(stat["observed_presentation_rate_hz"], 1)
                        if stat["presentation_rate_quality"] == "sample_only":
                            presents += " (sample only)"
                        lines.append(
                            f"| {esc(run['id'])} · {run['metal']['status']} | {name} · {surface} | "
                            f"{presents} | {stat['unique_presented_timestamps']} / "
                            f"{stat['explicit_zero_presented_time']} / {stat['unknown_presentation_outcome']} | "
                            f"{tail(stat['presentation_gap_ms'])} | {tail(stat['submission_to_presentation_ms'])} | "
                            f"{count_gap(stat['above_1_5x_display_budget'])} |"
                        )
        if not any(any("observed_presentation_rate_hz" in pair["metrics"].get(name, {})
                       for name in PHASES) for pair in report["paired_comparisons"]):
            lines.extend(["", "Stock-to-Motion displayed FPS is **unavailable**. There is no comparable "
                           "positive, complete phase-aligned Metal record on both arms."])
        pair_notes = sorted({
            note for pair in report["paired_comparisons"] for note in pair["mismatches"] + pair["caveats"]
        })
        warnings = sorted({item["detail"] for run in runs for item in run["issues"] if item["level"] != "note"})
        if pair_notes or warnings:
            lines.extend(["", "## What limits the comparison", ""])
            lines.extend(f"- {esc(detail)}." for detail in sorted(set(pair_notes + warnings)))
    if report["orphaned_companions"]:
        lines.extend(["", "Ignored companions without matching run records: " +
                      ", ".join(esc(name) for name in report["orphaned_companions"]) + "."])
    lines.extend(["", "## How to read this", ""])
    lines.extend("- " + note for note in report["methodology"])
    return "\n".join(lines) + "\n"



def write_atomic(path, contents):
    temp = None
    try:
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent,
                                         prefix=f".{path.name}.", delete=False) as stream:
            temp = Path(stream.name)
            stream.write(contents)
        temp.replace(path)
    finally:
        if temp is not None:
            temp.unlink(missing_ok=True)


def main(args=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("result_folder", type=Path, help="directory with *.run.json and matching traces")
    parser.add_argument("--strict", action="store_true",
                        help="write reports then return 1 for incomplete/unmatched runs or a verified severe cap regression")
    parser.add_argument("--expect-pairs", type=int, metavar="N",
                        help="require exactly N usable stock/Motion pairs at cap 0")
    parser.add_argument("--expect-caps", type=int, choices=(30, 60, 120), nargs="+",
                        help="require one valid unpaired Motion sanity run for each listed cap")
    options = parser.parse_args(args)
    root = options.result_folder
    if not root.is_dir():
        parser.error(f"{root} is not a result directory")
    try:
        report = summarize(root)
        write_atomic(root / "summary.json", json.dumps(report, allow_nan=False, indent=2) + "\n")
        write_atomic(root / "summary.md", markdown(report))
    except (OSError, ValueError) as exc:
        print(f"Benchmark report could not be written: {exc}", file=sys.stderr)
        return 2
    print(f"Benchmark report: {len(report['runs'])} run(s); {root / 'summary.md'}")
    pairs = report["paired_comparisons"]
    comparable = [pair for pair in pairs if pair["state"] in ("qualified", "matched", "product_defaults")]
    incomplete = options.strict and (
        report["status"] != "recorded" or report["orphaned_companions"] or not comparable
        or any(pair["state"] == "unmatched" for pair in pairs)
    )
    if options.expect_pairs is not None:
        found = sum(pair["cap"] == 0 for pair in comparable)
        if found != options.expect_pairs:
            print(f"Expected {options.expect_pairs} usable cap-0 pairs, found {found}", file=sys.stderr)
            incomplete = True
    if options.expect_caps:
        states = {run["id"]: run["state"] for run in report["runs"]}
        found = Counter(pair["cap"] for pair in pairs if pair["state"] == "cap_sanity"
                        and states[pair["motion_ids"][0]] == "recorded")
        if any(found[cap] != 1 for cap in set(options.expect_caps)):
            print(f"Expected one complete Motion sanity run per requested cap; found {dict(found)}", file=sys.stderr)
            incomplete = True
    if options.strict:
        for check in report["cap_sanity"]:
            if check["state"] == "severe_callback_regression":
                print(f"{check['run_id']}: strict cap health failed: {check['reason']}", file=sys.stderr)
                incomplete = True
    if incomplete:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
