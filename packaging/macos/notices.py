#!/usr/bin/env python3
"""Collect the notices and redistributable library sources for an arm64 DMG.

Run against the same clean Cargo checkout, lockfile and feature set as the build.
There are no publisher secrets or network requests in this script.
"""
import argparse
import hashlib
import json
import re
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = ROOT / "packaging/macos"
LEGAL = re.compile(r"(^|[-_.])(licen[sc]e|copying|notice|copyright|ofl|ufl)([-_.]|$)", re.I)
LIBRARY = re.compile(r"(^|[^A-Za-z])(LGPL|MPL)-")


def notices(package):
    directory = Path(package["manifest_path"]).parent
    places = [directory]
    if (package.get("source") or "").startswith("git+"):
        # Workspace members usually share one root license. Stop at the
        # checkout boundary; never walk a home folder looking for notices.
        for parent in [directory, *directory.parents]:
            if (parent / ".git").exists():
                places.append(parent)
                break
    for place in set(places):
        for path in sorted(place.iterdir()):
            if path.is_file() and not path.is_symlink() and LEGAL.search(path.name):
                yield path
    for relative in ["fonts", "assets/fonts", "assets/icons", "licenses", "license"]:
        subdir = directory / relative
        if subdir.is_dir() and not subdir.is_symlink():
            for path in sorted(subdir.glob("*")):
                if (path.is_file() and not path.is_symlink()
                        and (LEGAL.search(path.name) or path.suffix == ".txt")):
                    yield path
    if package["name"] == "projectm-sys":
        for path in sorted((directory / "libprojectM").rglob("*")):
            if (".git" not in path.parts and path.is_file() and not path.is_symlink()
                    and LEGAL.search(path.name)):
                yield path


def source_filter(info):
    # Exclude web-gallery screenshots and website artwork, not build inputs.
    relative = Path(*Path(info.name).parts[1:]).as_posix()
    if relative in {"libprojectM/docs/web", "libprojectM/background.png"}:
        return None
    if (not info.isfile() and not info.isdir()) or any(
        part in {".git", ".cargo-ok", "target", ".DS_Store"} for part in Path(info.name).parts
    ):
        return None
    info.uid = info.gid = 0
    info.uname = info.gname = ""
    info.mtime = 0
    return info


def release(metadata, output):
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    pending = [metadata["resolve"]["root"]]
    included = set()
    while pending:
        item = pending.pop()
        if item in included:
            continue
        included.add(item)
        for dep in nodes[item]["deps"]:
            if any(kind["kind"] != "dev" for kind in dep["dep_kinds"]):
                pending.append(dep["pkg"])
    if not any(packages[i]["name"] == "projectm-sys" for i in included):
        raise RuntimeError("Expected the default features, including projectM")
    output.mkdir(parents=True, exist_ok=True)
    (output / "LICENSE").write_bytes((ROOT / "LICENSE").read_bytes())
    version = packages[metadata["resolve"]["root"]]["version"]
    header = f"""Spotifast Motion {version} | Third-party software

Spotifast is copyright (c) 2026 Carmine Paolino. See LICENSE.
This is an independent fork and is not affiliated with Spotify AB.
Fork source, build scripts and dependency pins for this build:
https://github.com/K0g1/spotifast/tree/v{version}

The list below includes build dependencies and applicable third-party
license and notice files. Each component remains under its own license.
If a crate omits a license file, see its declared license, authors and
repository in the inventory. The MIT terms in LICENSE apply to MIT
components with their respective authors as copyright holders.

The app includes projectM for MilkDrop. projectm-sys declares
LGPL-3.0-or-later; projectM also supplies its LGPL-2.1-or-later notice.
Third Party Source.tar.gz contains those libraries and MPL components,
including their build files. The source tree above supplies the application
code and Cargo.lock. You may modify and relink these libraries, and debug
such modifications. To do so, check out v{version}, replace the relevant
[patch.crates-io] entry with a local path to the extracted crate or add
one there, regenerate the lockfile for that crate, and run cargo build
--release. Use packaging/macos/bundle.sh to ad-hoc sign your own build.
Do not use this fork's publisher identity to redistribute a custom build.
The software is provided without warranty, subject to its license terms.
"""
    texts = {}
    inventory = []
    with tarfile.open(output / "Third Party Source.tar.gz", "w:gz", compresslevel=6) as archive:
        for package in sorted((packages[i] for i in included), key=lambda p: (p["name"], p["version"])):
            tag = f"{package['name']} {package['version']}"
            license_name = package.get("license") or "See package license"
            repository = package.get("repository") or "https://crates.io/crates/" + package["name"]
            authors = ", ".join(package["authors"]) or f"{package['name']} contributors"
            legal_ids = []
            for path in sorted(set(notices(package))):
                body = path.read_text(encoding="utf-8", errors="replace").strip()
                if not body:
                    continue
                digest = hashlib.sha256(body.encode()).hexdigest()[:16]
                texts.setdefault(digest, body)
                legal_ids.append(digest)
            inventory.append(f"{tag} | {license_name}\n{authors}\n{repository}\n" +
                             " ".join(sorted(set(legal_ids))))
            if LIBRARY.search(license_name):
                archive.add(Path(package["manifest_path"]).parent,
                            f"{package['name']}-{package['version']}", filter=source_filter)
    paragraphs = [header, *inventory]
    for path in sorted((HERE / "licenses").glob("*.txt")):
        paragraphs.append(f"==== {path.stem} ====\n" + path.read_text())
    paragraphs.extend(f"==== {key} ====\n{body}" for key, body in sorted(texts.items()))
    (output / "Third Party Notices.txt").write_text("\n\n".join(paragraphs) + "\n", encoding="utf-8")
    print(f"Included {len(inventory)} components and {len(texts)} distinct notices")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("metadata", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    release(json.loads(args.metadata.read_text()), args.output)
