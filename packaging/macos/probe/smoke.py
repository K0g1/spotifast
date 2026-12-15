#!/usr/bin/env python3
"""Exercise the real demo entry point with matched local artwork and no account."""
import argparse
import hashlib
import os
import struct
import subprocess
import tempfile
import zlib
from pathlib import Path


def png(size, seed):
    """Small deterministic cover-art fixtures, including the full decode sizes."""
    def chunk(tag, payload):
        return (struct.pack(">I", len(payload)) + tag + payload
                + struct.pack(">I", zlib.crc32(tag + payload)))

    colors = bytes((seed * 19 + i * 83) % 220 + 14 for i in range(9))
    rows = []
    for y in range(size):
        split = min(size, int((y * .51 + seed * 29) % size))
        patch = min(size - split, size // 4)
        rows.append(b"\0" + colors[0:3] * split + colors[3:6] * patch
                    + colors[6:9] * (size - split - patch))
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"".join(rows), 2)) + chunk(b"IEND", b""))


def seed_art(profile):
    directory = profile / "cache/art"
    directory.mkdir(parents=True, exist_ok=True)
    for size in (64, 300, 640):
        images = [png(size, index) for index in range(12)]
        for index in range(751):
            url = f"https://picsum.photos/seed/spotifast{index}/{size}/{size}"
            key = hashlib.sha1(url.encode()).hexdigest()
            (directory / key).write_bytes(images[index % len(images)])


def offline_env():
    env = dict(os.environ)
    for key in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"):
        env[key] = env[key.lower()] = "http://127.0.0.1:9"
    env["NO_PROXY"] = env["no_proxy"] = "localhost,127.0.0.1,::1"
    env["MOTION_LOCAL_ART"] = "1"
    return env


def smoke(binary, output, quick):
    output.mkdir(parents=True, exist_ok=True)
    cases = [
        ("activity-dark", "playlist:pl1", "friends,dark", "1200x800"),
        ("activity-light", "playlist:pl1", "friends,light", "900x660"),
        ("closed-dark", "playlist:pl1", "dark", "1200x800"),
        ("closed-light", "playlist:pl1", "light", "900x660"),
        ("queue", "playlist:pl1", "queue,dark", "1200x800"),
        ("lyrics", "playlist:pl1", "lyrics,light", "1200x800"),
        ("settings", "settings", "dark", "1200x800"),
    ]
    with tempfile.TemporaryDirectory(prefix="motion-smoke-") as scratch:
        profile = Path(scratch)
        seed_art(profile)
        for name, page, flags, size in (cases[:2] if quick else cases):
            if quick:
                size = "960x600"
            path = (output / (name + ".png")).resolve()
            if path.exists():
                raise RuntimeError(f"Won't reuse an old capture: {path}")
            command = [str(binary.resolve()), "--demo", "--demo-data", str(profile),
                       "--demo-page", page, "--demo-show", flags, "--demo-size", size,
                       "--demo-shot-delay", "1350", "--demo-shot", str(path)]
            subprocess.run(command, env=offline_env(), check=True, timeout=45)
            image = path.read_bytes()
            if len(image) < 10000 or not image.startswith(b"\x89PNG\r\n\x1a\n"):
                raise RuntimeError(f"Missing or empty app image: {name}")
            width, height = struct.unpack(">II", image[16:24])
            w, h = map(int, size.split("x"))
            if width < w or height < h:
                raise RuntimeError(f"Unexpected viewport: {width}x{height}, wanted at least {size}")
            print(f"{name}: {width}x{height} {hashlib.sha256(image).hexdigest()}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--quick", action="store_true")
    args = parser.parse_args()
    smoke(args.binary, args.output, args.quick)
