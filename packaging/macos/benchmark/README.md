# Paired macOS timing lab

This branch is for measurement only. The [workflow](../../../.github/workflows/motion-benchmark.yml)
does not publish releases. The app built and signed by the separate packaging
workflow does **not** contain the workload or observers.

## Reproduce on a hosted Apple Silicon VM

The dedicated benchmark branch runs two read-only jobs. The native job checks out
this harness, stock Spotifast **v0.18.0** at
`fbda30df6d7420b8bb07d1541c69455cc2005bdd`, and the pinned Motion
candidate. See [trials.py](trials.py) for the exact commit IDs,
[build.py](build.py) for tree IDs, and [instrument.py](instrument.py) for the
required Cargo lockfile hashes. Do not substitute moving branches or tags.

The job verifies both source trees before extracting disposable archives.
Both builds use Rust 1.98.0, the arm64 macOS target, deployment target 11.0,
default features plus `demo`, release optimization and panic unwinding.
This normalizes the profile for comparison, including OpenGL fallback.
Both also link the same active Clang compiler runtime: the original v0.18.0
build script otherwise fails the macOS 11 target link at Soloist's
`@available` guard on this Xcode version. Only the temporary stock archive's
`build.rs` is replaced by its hash-pinned counterpart containing that link
fix. The two source hashes and compiled hashes are recorded in `build.json`.
No audio logic, availability check or minimum OS is changed.
These are instrumented source builds, **not** shipping binaries. The only
dependency patch is an optional [Metal observer](metal/README.md) on a
local, checksum-verified HAL copy. A build without it can still give valid
UI timings. Nothing modifies the Cargo registry. The build record includes
the actual binary and lockfile hashes. The app processes have independent,
disposable demo data, generated artwork and no account or credentials.

On a fresh hosted runner, the workflow sets the environment and runs:

```sh
LAB=lab/packaging/macos/benchmark
python3 -B -m unittest discover -s "$LAB" -p 'test_*.py'
python3 -B "$LAB/build.py" stock motion "$RUNNER_TEMP/motion-pair" results
python3 -B "$LAB/trials.py" "$RUNNER_TEMP/motion-pair" results
python3 -B "$LAB/report.py" results --strict --expect-pairs 4 --expect-caps 30 60 120
python3 -B "$LAB/report.py" results/controls --strict --expect-pairs 1
```

Python 3.11+ is required. The final two lines can be repeated offline on
downloaded traces. Try them on a copy: they regenerate `summary.md` and
`summary.json`. A successful report means all expected workloads were
observed, **not** that every probe worked or every frame was on time.
Missing display or Metal evidence is called out rather than synthesized.

## Workload

Each trial starts a new process in a 960 × 600 point playlist window, in
dark mode with paused playback. The trace records actual viewport size,
pixel density, focus, power state, backend and adapter. Stock A and
Motion B run in **AB BA BA AB** order on one guest. Separate Motion
30/60/120 ceiling trials are never pooled with the uncapped runs. A final
B/A pair turns off both optional observers, keeping the same UI timer.
This single control pair cannot establish a precise observer overhead.

| Time since first input | Action |
|---|---|
| 0–3 s | Warm visible textures and layout. |
| 3–5 s | No input. Count idle callbacks from 3.35 to 4.9 s. |
| 5–17 s | Three smooth 1,000 pt down-and-back scrolls, driven by elapsed time. |
| 17–26.6 s | 32 Listening activity, Queue and Lyrics actions, 300 ms apart. |
| 26.6–31.4 s | 16 alternating hide/show actions on the Library, 300 ms apart. |
| 31.4–32.3 s | Let pending callbacks drain, write results, then quit. |

The driver deliberately requests continuous redraws in **both** apps
during active phases to compare load and pacing even when a stock
transition is instantaneous. The report is not a claim about natural
idle CPU between individual clicks. Invalid focus, occlusion, incomplete
scroll travel, power throttling or lost panel actions fail the trials.
Peak resident memory and CPU seconds are per app process, startup through
exit. Peak RSS is not GPU memory or the macOS memory-pressure reading.

## Interpret a trace

* **UI work** times layout and paint-command generation. A repeated layout
  pass contributes to its own frame, not a second frame. **App cadence**
  and gaps are measured from the start of successive UI callbacks.
* **Display timing** comes from an optional [guest screen observer](display/README.md).
  It measures screen opportunities, never app presentation. It reads no
  pixels, window titles, audio or user input.
* **Metal presentation** uses positive drawable `presentedTime` values per
  surface. Zero, missing and unsupported responses are reported separately.
  Long gaps are not automatically dropped frames. Do not convert callbacks,
  OpenGL flushes, or virtual refresh into a presented FPS comparison.
* Comparisons between stock OpenGL and Motion Metal are **product defaults**
  including the renderer change. They cannot isolate the effect of a code
  optimization. Do not combine software Linux pilot data with Mac results.
  A virtual display cannot establish physical ProMotion timing.


## Independent Linux regression check

The parallel Ubuntu job checks out the same pinned Motion revision. It
prefetches the locked dependencies, then runs the full Linux test suite
offline with a fresh home and private runtime directory. The job checks all
seven private D-Bus and single-instance cases by name, and runs the normally
ignored unmapped-window test against Xvfb. It does not run manual tests that
need external services, real devices, accounts or secrets. This job tests
functionality, not Mac frame performance.
