#!/usr/bin/env bash
# Only for the hosted workflow. No user profile or Spotify credentials.
set -euo pipefail
[[ "${RUNNER_ENVIRONMENT:-}" == github-hosted && "${RUNNER_OS:-}" == Linux ]]
[[ "${GITHUB_REPOSITORY:-}" == K0g1/spotifast ]]
lab="$(cd "$(dirname "$0")" && pwd)"
expected="$(cd "$lab" && python3 -B -c 'from trials import MOTION; print(MOTION)')"
[[ "$(git rev-parse HEAD)" == "$expected" ]]
for command_name in dbus-daemon dbus-run-session xvfb-run xauth; do
    command -v "$command_name"
done
cargo fetch --locked --target x86_64-unknown-linux-gnu

# A short runtime path also leaves room for private AF_UNIX socket names.
scratch="$(mktemp -d /tmp/motion-ci.XXXXXXXX)"
mkdir -m 700 "$scratch/home" "$scratch/run"
isolated() {
    env -i \
        PATH="$PATH" HOME="$scratch/home" LANG=C.UTF-8 \
        XDG_RUNTIME_DIR="$scratch/run" \
        CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
        CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0 CARGO_TERM_COLOR=never \
        CARGO_PROFILE_TEST_DEBUG=0 CARGO_PROFILE_DEV_DEBUG=0 RUST_TEST_THREADS=2 \
        HTTP_PROXY=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9 ALL_PROXY=http://127.0.0.1:9 \
        NO_PROXY=127.0.0.1,localhost,::1 \
        "$@"
}

status=0
isolated cargo test --locked --offline --no-fail-fast --all-targets --features demo \
    2>&1 | tee "$scratch/suite.log" || status=1

# Explicitly require all the IPC cases, even on a cold machine. Some tests
# return early on systems without dbus-daemon, checked above.
echo '## Private-bus and single-instance regression checks' >> "$GITHUB_STEP_SUMMARY"
for check in \
    app::tests::mpris_search_links_open_search_on_a_private_bus \
    credentials::tests::portal_secret_arrives_through_the_descriptor_on_a_private_bus \
    single_instance::tests::a_client_reaches_the_command_queue_and_the_snapshot \
    single_instance::tests::a_hidden_second_launch_leaves_the_first_where_it_is \
    single_instance::tests::a_second_launch_hands_its_link_to_the_first \
    the_command_forwards_links_to_the_existing_instance_on_a_private_bus \
    flatpak_tray_registers_without_owning_a_name
do
    if grep -Fq "test $check ... ok" "$scratch/suite.log"; then
        echo "- PASS: $check" >> "$GITHUB_STEP_SUMMARY"
    else
        echo "- Missing or failed: $check" >> "$GITHUB_STEP_SUMMARY"
        status=1
    fi
done

isolated cargo test --locked --offline --doc || status=1
x11=window::tests::an_unmapped_x11_window_keeps_its_states_and_skips_the_taskbar
isolated xvfb-run -a cargo test --locked --offline --features demo --lib "$x11" \
    -- --exact --ignored 2>&1 | tee "$scratch/x11.log" || status=1
grep -Fq "test $x11 ... ok" "$scratch/x11.log" || status=1
exit "$status"
