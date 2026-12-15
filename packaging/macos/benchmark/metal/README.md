# Metal presentation trace (benchmark builds only)

This probe records the time Metal says each drawable appeared. It is not
the frame loop rate, GPU-completion time, or a claim about a physical display.
A hosted macOS VM can expose Metal without exposing a physical display,
or can open the app through OpenGL without exposing Metal at all.

## Build a disposable copy

From the development checkout, with Python 3.11+ and Rust already installed:

```sh
scratch="$(mktemp -d)"
git archive HEAD | tar -xf - -C "$scratch"
(
  cd "$scratch"
  cargo fetch --locked --target aarch64-apple-darwin
)
python3 packaging/macos/benchmark/metal/prepare.py "$scratch"
(
  cd "$scratch"
  cargo metadata --locked --offline --filter-platform aarch64-apple-darwin --format-version 1
  cargo build --locked --offline --release --target aarch64-apple-darwin --features demo --bin spotifast
)
```

Use the same Cargo features and compiler profile for comparison builds. An
ordinary production build never imports these files. The helper refuses a Git
checkout, a second patch, or a different dependency checksum. It neither
fetches dependencies nor changes the Cargo cache. It copies only the verified
`wgpu-hal` 30.0.1 registry archive into the scratch root, with its original
license files, patches only the Metal present call (both queue and transaction
modes), and records precise source hashes in
`.motion-metal-benchmark/provenance.json`. No swizzling, external hooking,
library injection, or system setting changes are involved.

The lockfile delta keeps all versions and adds only the dependency edge from
the already locked Metal bindings to the already locked Core Foundation
bindings, to enable the typed `presentedTime` property. The HAL itself changes
from the registry entry to the checked local copy.

## Record

Set `MOTION_METAL_TRACE` on the benchmark subprocess only to an **absolute,
new** path in an existing output directory. Put the app in a visible,
focused demo window using a disposable profile. Let it warm up, run the
workload, keep it open for at least 0.75 s without new workload, then ask it to
quit normally. Do not terminate it by signal. The export uses normal C
process-exit handling, so only a clean shutdown promises a complete trace.
No disk write, lock, wait, or formatting takes place in a Metal callback.
The probe uses a fixed array of 16,384 attempts, approximately 0.75 MiB,
and one block per registered in-flight drawable. Large trials should be
split across fresh processes. No trace file is expected if the app uses
OpenGL or never presents a Metal drawable. If an otherwise healthy app
logs Metal but exits without a trace, treat the capture as unavailable, not
as a run with zero presentations.

The first TSV line is:

```text
index	surface	drawable_id	submitted_s	presented_s	callback_s	mode	status
```

- `index` is the 1-based process-wide present attempt; `surface` is a
  process-local identifier. A recreated window or surface can get a new
  identifier. `drawable_id` is Apple's per-layer serial starting at zero.
  This file contains no screen titles, content, or memory addresses.
- `submitted_s` is sampled in the HAL just before registering the handler
  and scheduling presentation. `presented_s` is Apple's host timestamp.
  `callback_s` is merely when the callback began. Both captured clocks use
  Mach absolute seconds, the same time base as `CACurrentMediaTime()`.
  Compare the UI's host-time anchors, not arbitrary relative process clocks.
- `mode` separates direct queue presentation and `CAMetalLayer` transaction
  presentation. For an individual window use its surface's timestamps,
  keeping re-created/non-main surfaces separate rather than mixing their
  frame intervals.
- `presented`: a positive timestamp; `zero`: Apple returned exactly zero,
  meaning not presented or dropped, without a more precise cause;
  `missing`: no completed callback at export; `unsupported`: the drawable
  lacked the documented APIs; `invalid`: an impossible property value.
  For every state but a confirmed presentation, do not substitute the
  callback clock or count a silent record as an explicit drop.
- A complete export ends with
  `# end<TAB>submissions=N<TAB>written=N<TAB>overflow=N`. An overflow or
  missing footer signals incomplete coverage, even if positive timestamps
  were captured. An absence of status `zero` is not proof of zero drops.

On a continuously active phase, compute gaps from the positive
`presented_s` values, grouped per surface and sorted by timestamp. Show
the sample count and unobserved outcomes. Label any statistics from UI or
GPU completion separately. Do not apply a nominal refresh-rate budget
unless the fixed refresh mode or actual display opportunities are independently
measured. With variable refresh, a long gap alone does not establish why
a frame missed a deadline. Native AppKit animations and a separate
MilkDrop OpenGL process are outside this HAL probe.

Apple references: [presentedTime](https://developer.apple.com/documentation/metal/mtldrawable/presentedtime),
[addPresentedHandler](https://developer.apple.com/documentation/metal/mtldrawable/addpresentedhandler(_:)),
[drawableID](https://developer.apple.com/documentation/metal/mtldrawable/drawableid),
[present at host time](https://developer.apple.com/documentation/metal/mtldrawable/present(at:)),
and [CACurrentMediaTime](https://developer.apple.com/documentation/quartzcore/cacurrentmediatime()).
The drawable APIs are documented for macOS 10.15.4 or later. The probe
gates the messages on the app's macOS 11 minimum and actual selector support.
