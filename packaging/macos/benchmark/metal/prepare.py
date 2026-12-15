#!/usr/bin/env python3
"""Prepare only a disposable Spotifast source archive for Metal tracing.

No network, global Cargo cache changes, compiler changes, or system hooks.
Requires a pre-fetched crates.io archive for the exact locked wgpu-hal.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import tarfile
import tempfile
import tomllib

HERE = Path(__file__).resolve().parent
VERSION = "30.0.1"
CRATE = f"wgpu-hal-{VERSION}"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
SHA256 = "b6b7fb58561a792bc237628ba0792e332de418fefe145f13b5ed8201e6d52f58"
UPSTREAM_REV = "40f4a34ebaf56f9a046231f54125ad046239d3f3"
PATCH_DIR = ".motion-metal-benchmark"


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def replace_once(text: str, old: str, new: str) -> str:
    if text.count(old) != 1:
        raise ValueError(f"pinned source invariant not met: {old[:75]!r}")
    return text.replace(old, new, 1)


def patch_lock(original: str) -> str:
    rows = [pkg for pkg in tomllib.loads(original)["package"] if pkg["name"] == "wgpu-hal"]
    if len(rows) != 1:
        raise ValueError("expected exactly one wgpu-hal in candidate Cargo.lock")
    row = rows[0]
    if (row["version"], row.get("source"), row.get("checksum")) != (VERSION, REGISTRY, SHA256):
        raise ValueError(f"unexpected wgpu-hal lock identity: {row}")
    package = f'[[package]]\nname = "wgpu-hal"\nversion = "{VERSION}"\n'
    registry = f'source = "{REGISTRY}"\nchecksum = "{SHA256}"\n'
    path_lock = replace_once(original, package + registry, package)

    # Typed presentedTime requires objc2-metal's optional Core Foundation
    # feature, using the *already locked* objc2-core-foundation crate.
    # Preserve all package versions and change exactly this dependency edge.
    prefix = '\n[[package]]\nname = "objc2-metal"\nversion = "0.3.2"\n'
    start = path_lock.index(prefix)
    stop = path_lock.index("\n[[package]]\n", start + len(prefix))
    metal = path_lock[start:stop]
    cf = ' "objc2-core-foundation",\n'
    after = ' "objc2-foundation 0.3.2",\n'
    if cf not in metal:
        metal = replace_once(metal, after, cf + after)
    return path_lock[:start] + metal + path_lock[stop:]


def patch_manifest(original: str) -> str:
    doc = tomllib.loads(original)
    patches = doc.get("patch", {}).get("crates-io", {})
    if doc.get("package", {}).get("name") != "spotifast":
        raise ValueError("candidate root must have a Spotifast Cargo.toml")
    if any(k == "wgpu-hal" or isinstance(v, dict) and v.get("package") == "wgpu-hal"
           for k, v in patches.items()):
        raise ValueError("candidate already patches wgpu-hal")
    anchor = "\n[patch.crates-io]\n"
    path = f'wgpu-hal = {{ path = "{PATCH_DIR}/{CRATE}" }}\n'
    return replace_once(original, anchor, anchor + path)


def cached_crate(cargo_home: Path) -> bytes:
    for file in sorted((cargo_home / "registry/cache").glob(f"*/{CRATE}.crate")):
        data = file.read_bytes()
        if sha(data) == SHA256:
            return data
    raise ValueError(
        f"no cached {CRATE}.crate with the expected SHA-256; run "
        "cargo fetch --locked --target aarch64-apple-darwin on the original archive"
    )


def extract_verified_crate(data: bytes, destination: Path) -> None:
    if sha(data) != SHA256:
        raise ValueError("wgpu-hal archive checksum mismatch")
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as tar:
        for member in tar:
            parts = PurePosixPath(member.name).parts
            if not parts or parts[0] != CRATE or ".." in parts:
                raise ValueError(f"unexpected crate member path: {member.name!r}")
            target = destination.joinpath(*parts[1:])
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
            elif member.isfile() and len(parts) > 1:
                target.parent.mkdir(parents=True, exist_ok=True)
                extracted = tar.extractfile(member)
                if extracted is None:
                    raise ValueError(f"invalid crate file: {member.name!r}")
                with target.open("xb") as output:
                    output.write(extracted.read())
            else:
                raise ValueError(f"unexpected crate member type: {member.name!r}")


def add_feature(text: str, crate: str, feature: str) -> str:
    start = text.index(f"""[target.'cfg(target_vendor = "apple")'.dependencies.{crate}]""")
    a = text.index("features = [\n", start) + len("features = [\n")
    b = text.index("]\n", a)
    if f'"{feature}"' not in text[a:b]:
        return text[:a] + f'    "{feature}",\n' + text[a:]
    return text


def patch_crate(crate: Path) -> dict[str, str]:
    vcs = json.loads((crate / ".cargo_vcs_info.json").read_text(encoding="utf-8"))
    if vcs["git"]["sha1"] != UPSTREAM_REV:
        raise ValueError("cached archive was not built from the expected wgpu commit")

    module = crate / "src/metal/mod.rs"
    surface = crate / "src/metal/surface.rs"
    manifest = crate / "Cargo.toml"
    prefix = '    #[cfg(target_os = "macos")]\n'
    src = replace_once(
        module.read_text(encoding="utf-8"),
        "mod surface;\n",
        '#[cfg(target_os = "macos")]\nmod motion_metal_trace;\nmod surface;\n',
    )
    src = replace_once(
        src,
        "pub struct Surface {\n    render_layer:",
        "pub struct Surface {\n" + prefix + "    motion_trace_id: u64,\n    render_layer:",
    )
    src = replace_once(
        src,
        "        _surface: &Surface,\n        texture: SurfaceTexture,\n",
        "        surface: &Surface,\n        texture: SurfaceTexture,\n",
    )
    anchor = '            command_buffer.setLabel(Some(ns_string!("(wgpu internal) Present")));\n'
    src = replace_once(
        src,
        anchor,
        anchor
        + '            #[cfg(target_os = "macos")]\n'
        + '            motion_metal_trace::before_present(\n'
        + '                surface.motion_trace_id, &texture.drawable, texture.present_with_transaction,\n'
        + '            );\n'
        + '            #[cfg(not(target_os = "macos"))]\n'
        + '            let _ = surface;\n',
    )
    module.write_text(src, encoding="utf-8")
    anchor = "            render_layer: Mutex::new(layer),\n"
    surface.write_text(
        replace_once(
            surface.read_text(encoding="utf-8"),
            anchor,
            '            #[cfg(target_os = "macos")]\n'
            '            motion_trace_id: super::motion_metal_trace::next_surface_id(),\n'
            + anchor,
        ),
        encoding="utf-8",
    )
    manifest.write_text(
        add_feature(
            add_feature(manifest.read_text(encoding="utf-8"),
                        "objc2-metal", "objc2-core-foundation"),
            "objc2-quartz-core",
            "CABase",
        ),
        encoding="utf-8",
    )

    probe = crate / "src/metal/motion_metal_trace"
    probe.mkdir()
    for source, dest in [("probe.rs", "mod.rs"), ("recorder.rs", "recorder.rs")]:
        (probe / dest).write_bytes((HERE / source).read_bytes())
    paths = [manifest, module, surface, probe / "mod.rs", probe / "recorder.rs"]
    return {str(path.relative_to(crate)): sha(path.read_bytes()) for path in paths}


def prepare(candidate: Path, cargo_home: Path) -> dict[str, object]:
    root = candidate.resolve(strict=True)
    if not root.is_dir():
        raise ValueError("candidate must be a source archive extracted into a directory")
    git = root / ".git"
    if git.exists() or git.is_symlink():
        raise ValueError("refusing a Git checkout; extract git archive into a new scratch directory")
    manifest = root / "Cargo.toml"
    lock = root / "Cargo.lock"
    destination = root / PATCH_DIR
    if destination.exists() or destination.is_symlink():
        raise ValueError(f"{PATCH_DIR} already exists; use a fresh source archive")
    if manifest.is_symlink() or lock.is_symlink():
        raise ValueError("candidate Cargo files may not be symlinks")
    old_manifest = manifest.read_bytes()
    old_lock = lock.read_bytes()
    new_manifest = patch_manifest(old_manifest.decode())
    new_lock = patch_lock(old_lock.decode())
    data = cached_crate(cargo_home)

    with tempfile.TemporaryDirectory(prefix=".prepare-metal-", dir=root) as stage_name:
        stage = Path(stage_name)
        overlay = stage / PATCH_DIR
        crate = overlay / CRATE
        extract_verified_crate(data, crate)
        hashes = patch_crate(crate)
        result = {
            "format": "motion-metal-presented-v1",
            "upstream": f"https://github.com/gfx-rs/wgpu/tree/{UPSTREAM_REV}/wgpu-hal",
            "wgpu_hal_version": VERSION,
            "crate_sha256": sha(data),
            "modified_files_sha256": hashes,
            "candidate_original_lock_sha256": sha(old_lock),
            "candidate_probe_lock_sha256": sha(new_lock.encode()),
        }
        (overlay / "provenance.json").write_text(
            json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
        (stage / "Cargo.toml").write_text(new_manifest, encoding="utf-8")
        (stage / "Cargo.lock").write_text(new_lock, encoding="utf-8")

        # Invariant checks are all done before changing candidate files.
        overlay.rename(destination)
        try:
            (stage / "Cargo.toml").replace(manifest)
            (stage / "Cargo.lock").replace(lock)
        except OSError:
            # Keep a partial failure from leaving an apparently prepared tree.
            manifest.write_bytes(old_manifest)
            lock.write_bytes(old_lock)
            destination.rename(overlay)
            raise

    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path, help="fresh detached git archive; not a checkout")
    parser.add_argument(
        "--cargo-home", type=Path,
        default=Path(os.environ.get("CARGO_HOME", str(Path.home() / ".cargo"))),
        help="Cargo cache with the pinned online fetch already completed",
    )
    args = parser.parse_args()
    try:
        print(json.dumps(prepare(args.candidate, args.cargo_home), indent=2, sort_keys=True))
    except (OSError, KeyError, ValueError, tarfile.TarError) as error:
        parser.exit(2, f"Metal probe preparation failed: {error}\n")


if __name__ == "__main__":
    main()
