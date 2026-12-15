#!/usr/bin/env python3
"""Produce two instrumented demo binaries in a disposable, credential-free macOS VM."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from instrument import LOCK, instrument
from trials import HERE, REVISIONS, hosted

TARGET = "aarch64-apple-darwin"
TREES = {
    "stock": "df4fed5115d7f234b5fd318fbd74ba4afcb87f36",
    "motion": "6988b7ffd4b0034748ac2fb1191e603b3b953a3a",
}
BUILD = ["cargo", "build", "--offline", "--locked", "--target", TARGET,
         "--release", "--features", "demo", "--bin", "spotifast"]


def output(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def checked_source(repo, arm, destination):
    """No patch is ever applied to a checkout, let alone a distribution build."""
    revision = REVISIONS[arm]
    if (output("git", "rev-parse", "HEAD", cwd=repo) != revision
            or output("git", "rev-parse", "HEAD^{tree}", cwd=repo) != TREES[arm]):
        raise RuntimeError(f"Unexpected {arm} source revision")
    destination.mkdir()
    with subprocess.Popen(["git", "archive", revision], cwd=repo, stdout=subprocess.PIPE) as source:
        subprocess.run(["tar", "xf", "-"], cwd=destination, stdin=source.stdout, check=True)
        if source.wait() != 0:
            raise RuntimeError("git archive failed")
    instrument(destination, arm)


# The only difference between these build scripts is linkage of the active
# Clang's compiler-rt for @available(macOS 14.2, *). Do not change any
# availability gates, minimum OS, features or playback code in the baseline.
STOCK_BUILD = "94455b205a786155d9c4b8c4ad48a9f097d54d52ba11f3bd030a5e36e9f5f9f5"
LINKED_BUILD = "072d8b78dbb5fd62ead640f09be231b8c8a6b91a824e40fe39600b2bbbc13291"


def normalize_linker(tree, arm, motion):
    if not (tree.parent / ".benchmark-scratch").is_file() or (tree / ".git").exists():
        raise RuntimeError("Only a disposable build archive is allowed")
    script = tree / "build.rs"
    expected = {"motion": LINKED_BUILD, "stock": STOCK_BUILD}[arm]
    linked = (motion / "build.rs").read_bytes()
    if (hashlib.sha256(script.read_bytes()).hexdigest() != expected
            or hashlib.sha256(linked).hexdigest() != LINKED_BUILD):
        raise RuntimeError("Unexpected compiler configuration")
    if arm == "stock":
        script.write_bytes(linked)


def build_arm(repo, arm, work, binaries, env, motion):
    tree = work / arm
    checked_source(repo, arm, tree)
    normalize_linker(tree, arm, motion)
    subprocess.run(["cargo", "fetch", "--locked", "--target", TARGET], cwd=tree,
                   check=True, env=env)
    probe = "not applicable"
    if arm == "motion":
        try:
            subprocess.run([sys.executable, "-B", HERE / "metal/prepare.py", tree],
                           cwd=tree, check=True, env=env)
            subprocess.run(BUILD, cwd=tree, env=env, check=True)
            probe = "instrumented"
        except subprocess.CalledProcessError:
            # Retain the same renderer choices and workload. A broken observer
            # must not suppress callback evidence or turn it into a Metal claim.
            print("::warning::Metal instrumentation unavailable; retrying unchanged graphics",
                  flush=True)
            tree = work / "motion-no-metal-probe"
            checked_source(repo, arm, tree)
            normalize_linker(tree, arm, motion)
            probe = "unsupported"
    if probe != "instrumented":
        subprocess.run(BUILD, cwd=tree, env=env, check=True)
    source = Path(env["CARGO_TARGET_DIR"]) / TARGET / "release/spotifast"
    binary = binaries / f"{arm}.bin"
    shutil.copy2(source, binary)
    if output("lipo", "-archs", binary) != "arm64":
        raise RuntimeError("Both demos must be native Apple Silicon")
    subprocess.run(["codesign", "--verify", "--strict", binary], check=True)
    return {"revision": REVISIONS[arm], "tree": TREES[arm], "original_lock_sha256": LOCK[arm],
            "compiled_lock_sha256": hashlib.sha256((tree/"Cargo.lock").read_bytes()).hexdigest(),
            "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
            "original_build_rs": STOCK_BUILD if arm == "stock" else LINKED_BUILD,
            "compiled_build_rs": hashlib.sha256((tree/"build.rs").read_bytes()).hexdigest(),
            "metal_probe": probe, "free_gib_after_build": round(shutil.disk_usage(work).free / 2**30, 1)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("stock", "motion", "binaries", "out"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    if not hosted():
        parser.error("requires a fresh GitHub-hosted Apple Silicon VM")
    if os.getenv("MACOSX_DEPLOYMENT_TARGET") != "11.0":
        parser.error("the deployment target must match the distribution")
    out = args.out.resolve()
    binaries = args.binaries.resolve()
    binaries.mkdir()
    out.mkdir()
    evidence = {"runner": os.environ.get("RUNNER_ARCH"), "deployment_target": "11.0",
                "os": output("sw_vers", "-productVersion"), "sdk": output("xcrun", "--show-sdk-version"),
                "hardware": output("sysctl", "-n", "hw.model"),
                "rustc": output("rustc", "--version", cwd=args.motion),
                "cmake": output("cmake", "--version").splitlines()[0],
                "build": BUILD, "panic": "unwind", "display_probe": False}
    if (not evidence["rustc"].startswith("rustc 1.98.0 ")
            or output("rustc", "--version", cwd=args.stock) != evidence["rustc"]):
        raise RuntimeError("wrong Rust compiler")
    with tempfile.TemporaryDirectory(prefix="motion-benchmark-") as temporary:
        scratch = Path(temporary)
        (scratch / ".benchmark-scratch").touch()
        env = dict(os.environ, CARGO_TARGET_DIR=str(scratch/"target"),
                   RUSTUP_TOOLCHAIN="1.98.0", CARGO_PROFILE_RELEASE_PANIC="unwind")
        try:
            clock = scratch / "clock"
            subprocess.run(["swiftc", "-O", HERE/"display/clock.swift", "-o", clock], check=True)
            subprocess.run([sys.executable, "-B", HERE/"display/smoke.py", clock], check=True)
            shutil.copy2(clock, binaries / "clock")
            evidence["display_probe"] = True
        except subprocess.CalledProcessError:
            print("::warning::Display clock unavailable. UI callback timings can still be reported.")
        finally:
            (out / "build.json").write_text(json.dumps(evidence, indent=2) + "\n")
        for arm, repo in (("stock", args.stock), ("motion", args.motion)):
            evidence[arm] = build_arm(repo.resolve(), arm, scratch, binaries, env, args.motion.resolve())
            (out / "build.json").write_text(json.dumps(evidence, indent=2) + "\n")
            print(arm, evidence[arm], flush=True)


if __name__ == "__main__":
    main()
