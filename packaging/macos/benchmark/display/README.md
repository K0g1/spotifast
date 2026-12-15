# Hosted macOS display provenance

Build this standalone development tool on a disposable GitHub-hosted Mac. It
is not an app dependency and is not shipped.

```sh
swiftc -O packaging/macos/benchmark/display/clock.swift -o "$RUNNER_TEMP/clock"
python3 packaging/macos/benchmark/display/smoke.py "$RUNNER_TEMP/clock"
# Start the app in the isolated synthetic benchmark profile, then:
"$RUNNER_TEMP/clock" "$app_pid" "$RUNNER_TEMP/display.json" &
clock_pid=$!
# Run the workload in the app and reap the app before waiting for the observer.
wait "$app_pid"
wait "$clock_pid"
```

Use a new output path per run. The probe accepts an optional
`--metadata-only` after the output path to omit the display link (for example,
to measure probe overhead). It stops after the app PID is reaped, or after
180 seconds with a `stop_reason` of `probe_timeout`. It never activates the
app or reads pixels, audio, input events, window names, display serial numbers,
or other apps' details. It queries Quartz Window Services to find only a
normal onscreen window with the exact test PID.

## Schema 1

- `host` records the runner type, macOS build and reported hardware model.
  `virtualized` follows GitHub's hosted runner provenance; `VirtualMac` in
  `hw.model`, if present, is additional evidence. This is not a hardware
  model claim about the VM's physical monitor or proof of GPU passthrough.
- `window` gives the largest normal onscreen window matching the test PID.
  Its bounds are in global Quartz points (including window chrome), and
  `frontmost` is a snapshot, not proof of visibility/occlusion for the
  entire workload. Keep size/position fixed during measurements. Actual
  content size and framebuffer scale should come from app instrumentation.
- `display` is the screen with the largest area of intersection with that
  window. It gives the mode size in points and pixels, AppKit backing scale,
  mode nominal refresh rate (an unknown or zero rate becomes null), and
  AppKit-reported refresh limits. Report that this was a virtual display
  even if the guest reports a high maximum frame rate.
- `clock.sample_columns` defines the columns of each row in `clock.samples`.
  The clock is an unmodified-rate `NSScreen.displayLink` where supported.
  All timestamps whose names end in `_host_seconds` use the
  `CACurrentMediaTime` timebase. Integer Mach tick values convert to
  seconds by multiplying by the reported numerator, dividing by the
  denominator, and multiplying by 1e-9. Use workload host timestamps to
  exclude observer warmup/after-exit entries. Derive observer target cadence
  from consecutive target timestamps and compare it with target minus current
  timestamps; do not substitute mode refresh when actual delivery is unknown.
  Delayed, missing or duplicated observer callbacks are **not** counts of
  dropped or duplicate app frames. Treat an empty or partial trace explicitly
  as missing evidence rather than zero drops.
- With no matching window/display, the associated metadata is null and
  `status` describes the absence; failure to observe a guest clock does
  not falsify timing measurements made internally by the app.

## What the numbers can show

This is the virtual display's clock observed by a separate process during the
workload, **not** a presentation callback from OpenGL or Metal, a physical
scanout measurement, or proof of 120 Hz ProMotion. It uses approximately 1.4
MiB preallocated callback storage, runs an independent main loop, stops window
enumeration after the initial snapshot, and writes the JSON after the app is
done. Use the same observer or metadata-only mode for compared runs. An
observer can still perturb host scheduling. Never interpret a difference in
sampling behavior as an app improvement.

Comparable counts across OpenGL and Metal should be labeled by the in-app
measurement point, such as **app frames submitted**. [Apple's OpenGL
documentation](https://developer.apple.com/documentation/appkit/nsopenglcontext/parameter)
describes how `flushBuffer` enqueues work, whereas
[Metal drawable presentation](https://developer.apple.com/documentation/metal/mtldrawable/presentedtime)
can expose native presentation times for the Metal runs only. Distinguish
explicit native notifications of failed presentation from absent callbacks.
There is no established cross-renderer, unprivileged compositor-presentation
callback here. Do not infer presented FPS or dropped frames for the OpenGL
baseline from app loop rate or this helper. [ScreenCaptureKit
display times](https://developer.apple.com/documentation/screencapturekit/scstreamframeinfo/displaytime)
would be for a capture stream, require its associated privacy permission,
and add capture overhead; the benchmark does not use ScreenCaptureKit.

API and provenance references:
[Apple Quartz Window Services](https://developer.apple.com/documentation/coregraphics/quartz-window-services),
[AppKit display link](https://developer.apple.com/documentation/appkit/nsscreen/displaylink(target:selector:)),
[Core Animation timebase](https://developer.apple.com/documentation/quartzcore/cacurrentmediatime()),
[GitHub hosted runners](https://docs.github.com/actions/reference/runners/github-hosted-runners).
