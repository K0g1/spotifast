#!/usr/bin/env python3
"""Compare two pacer implementations in matched offline arm64 app runs on one VM."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from prepare import VARIANTS, HERE, archive, digest, verify
import build
import trials
import analysis


def write_json(out, data):
    out.write_text(json.dumps(data, indent=2, allow_nan=False) + "\n")


def compile_variants(repo, scratch, out):
    version = build.output("rustc", "--version", cwd=repo)
    if not version.startswith("rustc 1.98.0 "):
        raise RuntimeError("Unexpected Rust compiler")
    clock = scratch / "clock"
    subprocess.run(["swiftc", "-O", HERE.parent / "display/clock.swift", "-o", clock], check=True)
    subprocess.run([sys.executable, "-B", HERE.parent / "display/smoke.py", clock], check=True)
    target = scratch / "target"
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), RUSTUP_TOOLCHAIN="1.98.0",
               CARGO_PROFILE_RELEASE_PANIC="unwind")
    data = {"base_revision": trials.MOTION, "base_tree": build.TREES["motion"],
            "lock_sha256": build.LOCK["motion"], "os": build.output("sw_vers", "-productVersion"),
            "hardware": build.output("sysctl", "-n", "hw.model"), "rustc": version,
            "deployment_target": "11.0", "build": build.BUILD, "panic": "unwind",
            "workload_sha256": digest(HERE.parent / "workload.rs"),
            "probe_sha256": digest(HERE / "probes.rs"), "metal_probe": False,
            "lab_revision": os.environ["GITHUB_SHA"]}
    for variant in VARIANTS:
        destination = scratch / variant
        tree, original = archive(repo, destination, variant)
        if variant == "before":
            subprocess.run(["cargo", "fetch", "--locked", "--target", build.TARGET],
                           cwd=tree, env=env, check=True)
        for path in ("build.rs", "src/lib.rs", "src/spotifast.rs", "src/pacing.rs"):
            (tree / path).touch()
        subprocess.run(build.BUILD, cwd=tree, env=env, check=True)
        verify(tree / "Cargo.lock", build.LOCK["motion"])
        verify(tree / "build.rs", build.LINKED_BUILD)
        binary = destination / "motion.bin"
        shutil.copy2(target / build.TARGET / "release/spotifast", binary)
        shutil.copy2(clock, destination / "clock")
        if build.output("lipo", "-archs", binary) != "arm64":
            raise RuntimeError("Native ARM64 builds required")
        subprocess.run(["codesign", "--verify", "--strict", binary], check=True)
        data[variant] = {"binary_sha256": digest(binary), "before_probes": original,
                         "timed_pacing_sha256": digest(tree / "src/pacing.rs")}
        write_json(out / "build.json", data)
        print(variant, data[variant], flush=True)
    if data["before"]["binary_sha256"] == data["after"]["binary_sha256"]:
        raise RuntimeError("Stale binary")
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("motion", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    if not trials.hosted() or os.getenv("MACOSX_DEPLOYMENT_TARGET") != "11.0":
        parser.error("A fresh GitHub-hosted Apple Silicon VM targeting macOS 11 is required")
    out = args.out.resolve()
    out.mkdir()
    with tempfile.TemporaryDirectory(prefix="motion-wake-") as temporary:
        scratch = Path(temporary)
        data = compile_variants(args.motion.resolve(), scratch, out)
        for variant, condition, cap, repeat in analysis.schedule():
            folder = out / variant / condition
            folder.mkdir(parents=True, exist_ok=True)
            print(variant, condition, cap, repeat, flush=True)
            verify(scratch / variant / "motion.bin", data[variant]["binary_sha256"])
            try:
                trials.run_one(scratch / variant, folder, "motion", cap, repeat, pilot=False,
                               observe=condition != "bare", expected_power=int(condition == "saver"))
            except Exception as exc:
                print("Trial unavailable:", variant, condition, cap, repeat, str(exc), flush=True)
    result = analysis.report_all(out)
    if result["status"] != "confirmed":
        raise SystemExit("Wake result: " + result["status"])


if __name__ == "__main__":
    main()
