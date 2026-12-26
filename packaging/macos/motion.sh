#!/bin/bash
# Build, package and read back the Apple Silicon fork. Never publishes anything.
# Run from a clean checkout: bash packaging/macos/motion.sh [new-output-folder]
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/../.."
if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
    echo "Build on an Apple Silicon Mac with Xcode Command Line Tools." >&2
    exit 1
fi
destination="${1:-dist/motion}"
if [[ -e "$destination" || -L "$destination" ]]; then
    echo "Choose an unused output path: $destination" >&2
    exit 1
fi
target="${CARGO_TARGET_DIR:-target}"
version="$(sed -nE 's/^version = "([0-9]+[.][0-9]+[.][0-9]+)"$/\1/p' Cargo.toml | head -1)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
if [[ "${GITHUB_REF_TYPE:-}" = tag && "${GITHUB_REF_NAME:-}" != "v$version" ]]; then
    echo "Cargo.toml and the release tag disagree" >&2
    exit 1
fi
name="spotifast-motion-v$version-macos-arm64.dmg"
work="$(mktemp -d)"
mounted=no
# Spotlight or Launch Services can briefly hold a freshly mounted image. A
# graceful detach then fails with EBUSY (exit 16), so give those holders time
# to let go before forcing the temporary image off.
release_mount() {
    local attempt
    for attempt in 1 2 3 4 5; do
        if hdiutil detach "$work/mount" -quiet; then
            mounted=no
            return 0
        fi
        if (( attempt < 5 )); then
            sleep 1
        fi
    done
    echo "DMG mount stayed busy; forcing detach" >&2
    hdiutil detach "$work/mount" -force -quiet
    mounted=no
}
cleanup() {
    if [[ "$mounted" = yes ]]; then
        release_mount || true
    fi
    if [[ "$mounted" = no ]]; then
        rm -rf "$work"
    fi
}
trap cleanup EXIT
mkdir "$work/image" "$work/mount"
export MACOSX_DEPLOYMENT_TARGET=11.0
# Fastframe can catch an early Metal setup panic and retry in OpenGL only
# if panic unwinding is enabled. Keep this scoped to Motion distribution.
export CARGO_PROFILE_RELEASE_PANIC=unwind
cargo fetch --locked --target aarch64-apple-darwin
cargo build --locked --target aarch64-apple-darwin --release --bin spotifast
cargo metadata --locked --offline --filter-platform aarch64-apple-darwin --format-version 1 > "$work/metadata.json"
python3 "$here/notices.py" "$work/metadata.json" "$work/image/Legal"
export MOTION_NOTICES="$work/image/Legal/Third Party Notices.txt"
bash "$here/bundle.sh" "$target/aarch64-apple-darwin/release/spotifast" "$work/image/Spotifast Motion.app" "$version"
ln -s /Applications "$work/image/Applications"
hdiutil create -quiet -volname "Spotifast Motion" -srcfolder "$work/image" \
    -fs HFS+ -format UDZO -imagekey zlib-level=9 "$work/$name"
hdiutil verify "$work/$name"
hdiutil attach "$work/$name" -readonly -nobrowse -noautoopen -mountpoint "$work/mount"
mounted=yes
app="$work/mount/Spotifast Motion.app"
plist="$app/Contents/Info.plist"
bin="$app/Contents/MacOS/Spotifast"
id=io.github.K0g1.SpotifastMotion
codesign --verify --deep --strict --verbose=2 "$app"
plutil -lint "$plist" "$app/Contents/Library/LaunchAgents/$id.autostart.plist"
[[ "$(plutil -extract CFBundleIdentifier raw "$plist")" = "$id" ]]
[[ "$(plutil -extract CFBundleShortVersionString raw "$plist")" = "$version" ]]
[[ "$(plutil -extract CFBundleExecutable raw "$plist")" = Spotifast ]]
[[ "$(lipo -archs "$bin")" = arm64 ]]
[[ "$(readlink "$work/mount/Applications")" = /Applications ]]
[[ -s "$app/Contents/Resources/LICENSE" && -s "$app/Contents/Resources/Third Party Notices.txt" ]]
[[ -s "$work/mount/Legal/Third Party Source.tar.gz" ]]
[[ "$("$bin" --version)" = "spotifast-motion $version" ]]
usage="$("$bin" --help)"
if grep -q -- '--demo' <<< "$usage"; then
    echo "A demo build cannot be released" >&2
    exit 1
fi
# A new Xcode SDK must not silently raise the oldest supported macOS.
# Apple Silicon Mach-O uses LC_BUILD_VERSION; there is just one arm64 slice.
minimum="$(otool -l "$bin" | awk '$1 == "minos" {print $2}')"
declared="$(plutil -extract LSMinimumSystemVersion raw "$plist")"
[[ "$minimum" = "$declared" || "$minimum" = "$declared.0" ]] || {
    echo "Deployment target $minimum does not match bundle minimum $declared" >&2
    exit 1
}
imports="$(otool -L "$bin")"
[[ "$imports" == *"/usr/lib/"* || "$imports" == *"/System/Library/"* ]]
if tail -n +2 <<< "$imports" | grep -vE '^[[:space:]]+(/System/Library/|/usr/lib/)'; then
    echo "The binary links a non-system library" >&2
    exit 1
fi
# The runtime OS check must not introduce a deployment-target-only builtin.
# (Stripped release binaries hide ObjC class bindings from nm; the debug-bundle
# CI job checks their weak imports separately.)
xcrun --sdk macosx clang++ -std=c++17 -fobjc-arc -mmacosx-version-min=11.0 \
    -c src/soloist/native/macos.mm -o "$work/audio.o"
nm -u "$work/audio.o" > "$work/audio-undefined.txt"
if grep -E '__is(Platform|OS)VersionAtLeast' "$work/audio-undefined.txt"; then
    echo "The Soloist audio check calls a deployment-target-only builtin" >&2
    exit 1
fi
# A missing update job must reach the error handler, not fail during launch.
set +e
"$bin" --apply-update "$work/missing-job.json" 2> "$work/update-helper-check.log"
status=$?
set -e
[[ $status -eq 1 && -s "$work/update-helper-check.log" ]]
if [[ "${GITHUB_ACTIONS:-false}" = true && "${RUNNER_ENVIRONMENT:-}" = github-hosted ]]; then
    swiftc "$here/probe/window.swift" -o "$work/check-window"
    python3 -B "$here/probe/launch.py" "$bin" "$work/check-window"
fi
release_mount
mkdir -p "$destination"
mv "$work/$name" "$destination/"
(
    cd "$destination"
    shasum -a 256 "$name" > checksums.txt
    shasum -a 256 --check checksums.txt
)
echo "Verified $destination/$name. Sign checksums.txt offline before publishing."
