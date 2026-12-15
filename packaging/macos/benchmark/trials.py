#!/usr/bin/env python3
"""Run paired, account-free GUI trials on one disposable runner, never the installed app."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "probe"))
from smoke import offline_env, seed_art  # noqa: E402

STOCK = "fbda30df6d7420b8bb07d1541c69455cc2005bdd"
MOTION = "6eea16426cd24fa0623a235757bee2d721edbaff"
REVISIONS = {"stock": STOCK, "motion": MOTION}
CAPS = (30, 60, 120)
SIZE = (960, 600)


def schedule(pilot=False):
    # Balanced crossover. Caps are separate sanity checks, never matched to stock.
    for index, order in enumerate(("AB",) if pilot else ("AB", "BA", "BA", "AB"), 1):
        for letter in order:
            yield ("stock" if letter == "A" else "motion", 0, index)
    if not pilot:
        for cap in CAPS:
            yield "motion", cap, 1


def hosted():
    return (sys.platform == "darwin" and platform.machine() == "arm64"
            and os.environ.get("GITHUB_ACTIONS") == "true"
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.environ.get("RUNNER_OS") == "macOS")


def focus_linux(child):
    """A bare Xvfb display has no window manager to give the demo focus."""
    def x(*args):
        return subprocess.run(["xdotool", *map(str, args)], timeout=2,
                              capture_output=True, text=True).stdout.strip()
    for _ in range(80):
        for window in x("search", "--onlyvisible", "--pid", child.pid).split():
            geometry = x("getwindowgeometry", "--shell", window).split()
            if f"WIDTH={SIZE[0]}" in geometry and f"HEIGHT={SIZE[1]}" in geometry:
                x("windowfocus", window)
                if x("getwindowfocus", "-f") == window:
                    return
        time.sleep(.025)
    raise RuntimeError("Xvfb pilot did not acquire focus")


def validate_stimulus(ui, expected_power=0):
    """Detect invalid focus, collapsed stimuli or raw-input calls with no paint."""
    problems = []
    rows = [dict(zip(ui["columns"], row, strict=True)) for row in ui["frames"]]
    active = [f for f in rows if 5 <= f["t_s"] < 31.4]
    if not active or ui["hidden_hooks"] or any(
            f["focused"] != 1 or f["visible"] == 0 or f["power_budget"] != expected_power
            for f in active):
        problems.append("unfocused, occluded or power limited")
    if abs(ui["active_hooks"] - len(active)) > 1:
        problems.append("raw input and visible callback counts diverged")
    for n in range(3):
        window = [f["offset_pt"] for f in active if 5 + 4*n <= f["t_s"] < 9 + 4*n]
        if not window or max(window) - min(window) < 950:
            problems.append(f"scroll cycle {n+1} incomplete")
    toggles = ui["toggles"]
    if len(toggles) != 32:
        problems.append(f"{len(toggles)}/32 panel actions sent")
    panel = 0
    for n, (due, sent, action) in enumerate(toggles):
        expected = (1, 1, 1, 2, 3, 1, 1, 1)[n % 8]
        panel = 0 if panel == expected else expected
        if action != expected or abs(due - (17 + n*.3)) > 1e-6 or not (due <= sent < due+.3):
            problems.append(f"late or mismatched panel action {n+1}")
        if not any(sent <= f["t_s"] < due+.3 and f["panel"] == panel for f in active):
            problems.append(f"panel state {n+1} not reached")
    library = ui["library_toggles"]
    if len(library) != 16:
        problems.append(f"{len(library)}/16 library actions sent")
    for n, (due, sent, target) in enumerate(library):
        if target != n % 2 or abs(due - (26.6 + n*.3)) > 1e-6 or not (due <= sent < due+.3):
            problems.append(f"late or mismatched library action {n+1}")
        if not any(sent <= f["t_s"] < due+.3 and f["library_visible"] == target for f in active):
            problems.append(f"library state {n+1} not reached")
    return problems


def run_one(binaries, output, arm, cap, trial, pilot, observe=True, expected_power=0):
    identity = f"{arm}-{cap}-{trial}"
    stem = output / identity
    binary = binaries / f"{arm}.bin"
    metadata = dict(id=identity, arm=arm, cap=cap, trial=trial, revision=REVISIONS[arm],
                    os=sys.platform, arch=platform.machine(), requested_size=list(SIZE),
                    observers_requested=bool(observe and not pilot),
                    binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest())
    ui_path = stem.with_suffix(".ui.json")
    display_path = stem.with_suffix(".display.json")
    metal_path = stem.with_suffix(".metal.tsv")
    if any(output.glob(f"{identity}.*")):
        raise FileExistsError(identity)
    with tempfile.TemporaryDirectory(prefix="motion-offline-") as scratch:
        root = Path(scratch)
        profile = root / "fixture"
        seed_art(profile)
        allowed = ("HOME", "LANG", "PATH", "SHELL", "TMPDIR", "LC_ALL", "DISPLAY", "XAUTHORITY",
                   "XDG_RUNTIME_DIR", "XDG_SESSION_TYPE", "LD_LIBRARY_PATH", "LIBGL_ALWAYS_SOFTWARE",
                   "WINIT_UNIX_BACKEND", "LP_NUM_THREADS", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY",
                   "NO_PROXY", "MOTION_LOCAL_ART")
        env = {k:v for k,v in offline_env().items() if k in allowed or k.upper() in allowed}
        env.update(HOME=str(root), TMPDIR=str(root), XDG_CONFIG_HOME=str(root/"config"),
                   XDG_STATE_HOME=str(root/"state"), XDG_CACHE_HOME=str(root/"cache"),
                   MOTION_UI_TRACE=str(ui_path), MOTION_BENCH_CAP=str(cap))
        if observe and arm == "motion" and not pilot:
            env["MOTION_METAL_TRACE"] = str(metal_path)
        args = [str(binary), "--demo", "--demo-data", str(profile), "--demo-page", "playlist:pl1",
                "--demo-show", "friends,dark", "--demo-size", f"{SIZE[0]}x{SIZE[1]}"]
        witness = None
        with (root/"app.log").open("w") as logfile:
            start = time.monotonic()
            child = subprocess.Popen(args, env=env, cwd=root, stdout=logfile, stderr=subprocess.STDOUT)
            try:
                if pilot:
                    focus_linux(child)
                elif observe and (binaries / "clock").is_file():
                    # The helper observes only this child's window metadata. No pixels or titles.
                    witness = subprocess.Popen([str(binaries / "clock"), str(child.pid),
                                                str(display_path)])
                while True:
                    pid, code, usage = os.wait4(child.pid, os.WNOHANG)
                    if pid:
                        break
                    if time.monotonic() - start > 65:
                        raise TimeoutError(identity)
                    time.sleep(.05)
                child.returncode = os.waitstatus_to_exitcode(code)
                metadata.update(
                    elapsed_s=round(time.monotonic() - start, 5),
                    peak_rss_mib=round(usage.ru_maxrss / (1024 if pilot else 1048576), 4),
                    cpu_s=round(usage.ru_utime + usage.ru_stime, 5),
                    returncode=child.returncode)
            finally:
                if child.returncode is None:
                    child.kill()
                    child.wait()
                if witness is not None:
                    try:
                        metadata["clock_status"] = witness.wait(timeout=8)
                    except subprocess.TimeoutExpired:
                        witness.kill()
                        witness.wait()
                        metadata["clock_status"] = "screen monitor timed out"
        if child.returncode or not ui_path.is_file():
            error = (root/"app.log").read_text(errors="replace")[-2500:]
            print(error, file=sys.stderr)
            raise RuntimeError(f"{identity}: missing UI trace or exit {child.returncode}")
    ui = json.loads(ui_path.read_text())
    problems = validate_stimulus(ui, expected_power)
    metadata.update(validation_errors=problems, ui_callbacks=len(ui["frames"]),
                    hidden_hooks=ui["hidden_hooks"], active_hooks=ui["active_hooks"])
    stem.with_suffix(".run.json").write_text(json.dumps(metadata, indent=2) + "\n")
    print(identity, ui["renderer"], ui["adapter"], len(ui["frames"]), "callbacks;",
          metadata["peak_rss_mib"], "MiB peak;", "verified" if not problems else problems, flush=True)
    return problems


def verify_binaries(binaries, build):
    """Do not attribute a GUI trace to a revision using only its file name."""
    for arm, revision in REVISIONS.items():
        binary = binaries / f"{arm}.bin"
        digest = hashlib.sha256(binary.read_bytes()).hexdigest()
        if (build[arm]["revision"] != revision or build[arm]["binary_sha256"] != digest):
            raise ValueError(f"{arm} does not match build record")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binaries", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--linux-pilot", action="store_true")
    args = parser.parse_args()
    if not hosted() and not (args.linux_pilot and sys.platform == "linux"
                              and os.environ.get("LIBGL_ALWAYS_SOFTWARE") == "1"):
        parser.error("requires an isolated hosted Apple Silicon VM or explicit software Linux pilot")
    if args.linux_pilot and sys.platform != "linux":
        parser.error("Linux pilot requires Linux")
    output = args.output.resolve()
    output.mkdir(exist_ok=True)
    if not args.linux_pilot:
        verify_binaries(args.binaries, json.loads((output/"build.json").read_text()))
    failed = []
    for case in schedule(args.linux_pilot):
        try:
            issues = run_one(args.binaries.resolve(), output, *case, args.linux_pilot)
            if issues:
                failed.append((case, issues))
        except Exception as error:
            failed.append((case, str(error)))
            print(f"Rejected: {case}: {error}", file=sys.stderr, flush=True)
    if not args.linux_pilot:
        # A separate A/B with both optional observers disabled. Never pool
        # these with the timed runs or claim a single pair measures overhead.
        controls = output / "controls"
        controls.mkdir()
        for arm in ("motion", "stock"):
            try:
                issues = run_one(args.binaries.resolve(), controls, arm, 0, 1, False, observe=False)
                if issues:
                    failed.append((f"control: {arm}", issues))
            except Exception as error:
                failed.append((f"control: {arm}", str(error)))
    if failed:
        raise SystemExit(f"Invalid or incomplete trials: {failed}")


if __name__ == "__main__":
    main()
