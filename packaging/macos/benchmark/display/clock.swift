// Hosted benchmark only. Never capture pixels, events, audio, or window titles.
import AppKit
import CoreGraphics
import Darwin
import Foundation
import QuartzCore

let null = NSNull()
let maximumRecordingSeconds: Double = 180
let maximumSamples = 45_000
let sampleColumns = [
    "callback_mach_absolute_ticks",
    "callback_host_seconds",
    "current_timestamp_host_seconds",
    "target_timestamp_host_seconds",
]

func nullIfMissing<T>(_ value: T?) -> Any {
    if let value { return value }
    return null
}

func positive(_ value: Double) -> Double? {
    value.isFinite && value > 0 ? value : nil
}

func sysctlString(_ key: String) -> String? {
    var size = 0
    guard sysctlbyname(key, nil, &size, nil, 0) == 0, size > 1, size < 1024 else {
        return nil
    }
    var bytes = [CChar](repeating: 0, count: size)
    let result = bytes.withUnsafeMutableBytes { buffer in
        sysctlbyname(key, buffer.baseAddress, &size, nil, 0)
    }
    guard result == 0, bytes.last == 0 else { return nil }
    return bytes.withUnsafeBufferPointer { buffer in
        buffer.baseAddress.flatMap { String(validatingUTF8: $0) }
    }
}

func environmentValue(_ key: String) -> String? {
    guard let value = getenv(key) else { return nil }
    return String(validatingUTF8: value)
}

func hostMetadata() -> [String: Any] {
    let model = sysctlString("hw.model")
    var evidence = ["GitHub reports a hosted macOS runner (virtual machine)"]
    if model?.hasPrefix("VirtualMac") == true { evidence.append("hw.model starts with VirtualMac") }
    return [
        "runner_environment": nullIfMissing(environmentValue("RUNNER_ENVIRONMENT")),
        "runner_os": nullIfMissing(environmentValue("RUNNER_OS")),
        "runner_arch": nullIfMissing(environmentValue("RUNNER_ARCH")),
        "image_os": nullIfMissing(environmentValue("ImageOS")),
        "image_version": nullIfMissing(environmentValue("ImageVersion")),
        "os_version": ProcessInfo.processInfo.operatingSystemVersionString,
        "os_build": nullIfMissing(sysctlString("kern.osversion")),
        "hardware_model": nullIfMissing(model),
        "virtualized": true,
        "virtualization_evidence": evidence,
    ]
}

struct AppWindow {
    let id: UInt32
    let bounds: CGRect
    let frontmost: Bool?
    let observedAtMachTicks: UInt64

    @MainActor
    static func find(pid: Int32) -> AppWindow? {
        let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
        guard let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID)
                as? [[String: Any]] else { return nil }
        // Discard everything except the benchmark child's normal on-screen windows.
        // No titles or owner names are accessed; no third-party details are retained.
        let matched: [(id: UInt32, bounds: CGRect)] = windows.compactMap { info in
            guard info[kCGWindowOwnerPID as String] as? Int == Int(pid),
                  info[kCGWindowLayer as String] as? Int == 0,
                  let id = (info[kCGWindowNumber as String] as? NSNumber)?.uint32Value,
                  let dictionary = info[kCGWindowBounds as String] as? [String: Any],
                  let bounds = CGRect(dictionaryRepresentation: dictionary as CFDictionary),
                  bounds.width >= 320, bounds.height >= 200 else { return nil }
            return (id, bounds)
        }
        guard let match = matched.max(by: { lhs, rhs in
            let a = lhs.bounds.width * lhs.bounds.height
            let b = rhs.bounds.width * rhs.bounds.height
            return a == b ? lhs.id > rhs.id : a < b
        }) else { return nil }
        let frontmost = NSWorkspace.shared.frontmostApplication.map { $0.processIdentifier == pid }
        return AppWindow(id: match.id, bounds: match.bounds, frontmost: frontmost,
                         observedAtMachTicks: mach_absolute_time())
    }
}

@MainActor
struct AppDisplay {
    let screen: NSScreen
    let id: CGDirectDisplayID
    let intersectionFraction: Double

    static func match(_ window: AppWindow) -> AppDisplay? {
        let area = window.bounds.width * window.bounds.height
        return NSScreen.screens.compactMap { screen -> AppDisplay? in
            guard let id = (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")]
                            as? NSNumber)?.uint32Value else { return nil }
            // Window Services and Display Services share global, top-left Quartz coordinates.
            // NSScreen.frame uses AppKit's bottom-left coordinates and is intentionally not used.
            let intersection = CGDisplayBounds(id).intersection(window.bounds)
            guard !intersection.isNull, !intersection.isEmpty else { return nil }
            return AppDisplay(screen: screen, id: id,
                              intersectionFraction: Double(intersection.width * intersection.height / area))
        }.max(by: { a, b in
            a.intersectionFraction == b.intersectionFraction
                ? a.id > b.id
                : a.intersectionFraction < b.intersectionFraction
        })
    }

    var metadata: [String: Any] {
        let mode = CGDisplayCopyDisplayMode(id)
        var values: [String: Any] = [
            "id": id,
            "backing_scale": screen.backingScaleFactor,
            "mode_width_points": nullIfMissing(mode?.width),
            "mode_height_points": nullIfMissing(mode?.height),
            "mode_pixel_width": nullIfMissing(mode?.pixelWidth),
            "mode_pixel_height": nullIfMissing(mode?.pixelHeight),
            "mode_refresh_hz": nullIfMissing(mode.flatMap { positive($0.refreshRate) }),
            "is_builtin_reported": CGDisplayIsBuiltin(id) != 0,
            "is_main_display": CGMainDisplayID() == id,
            "kind": "virtual_screen_on_hosted_vm",
            "physical_scanout_verified": false,
            "maximum_fps": null,
            "minimum_refresh_interval_seconds": null,
            "maximum_refresh_interval_seconds": null,
            "refresh_granularity_seconds": null,
        ]
        if #available(macOS 12.0, *) {
            let maximum = screen.maximumFramesPerSecond
            values["maximum_fps"] = nullIfMissing(maximum > 0 ? maximum : nil)
            values["minimum_refresh_interval_seconds"] = nullIfMissing(positive(screen.minimumRefreshInterval))
            values["maximum_refresh_interval_seconds"] = nullIfMissing(positive(screen.maximumRefreshInterval))
            let granularity = screen.displayUpdateGranularity
            values["refresh_granularity_seconds"] =
                nullIfMissing(granularity.isFinite && granularity >= 0 ? granularity : nil)
        }
        return values
    }
}

@available(macOS 14.0, *)
@MainActor
final class DisplayClock: NSObject {
    struct Sample {
        let ticks: UInt64
        let hostSeconds: Double
        let currentSeconds: Double
        let targetSeconds: Double
    }

    private(set) var samples: [Sample] = []
    private(set) var discardedSamples = 0
    private var displayLink: CADisplayLink?

    func start(_ screen: NSScreen) {
        samples.reserveCapacity(maximumSamples)
        // Do not request a different rate. Observe the default display-link cadence.
        let link = screen.displayLink(target: self, selector: #selector(tick(_:)))
        displayLink = link
        link.add(to: .main, forMode: .default)
    }

    func stop() {
        displayLink?.invalidate()
        displayLink = nil
    }

    @objc private func tick(_ link: CADisplayLink) {
        let ticks = mach_absolute_time()
        let host = CACurrentMediaTime()
        guard samples.count < maximumSamples, host.isFinite, link.timestamp.isFinite,
              link.targetTimestamp.isFinite, link.targetTimestamp > link.timestamp else {
            discardedSamples += 1
            return
        }
        samples.append(Sample(ticks: ticks, hostSeconds: host,
                              currentSeconds: link.timestamp, targetSeconds: link.targetTimestamp))
    }
}

@MainActor
func run(pid: Int32, output: URL, metadataOnly: Bool) throws {
    let startedAt = CACurrentMediaTime()
    var window: AppWindow?
    var display: AppDisplay?
    var displayMetadata: [String: Any]?
    var windowSnapshotFinalized = false
    // Use an availability-scoped object on newer systems only.
    var clockObject: AnyObject?
    var stopReason = "app_exited"
    let deadline = startedAt + maximumRecordingSeconds
    while Darwin.kill(pid, 0) == 0 {
        let now = CACurrentMediaTime()
        guard now < deadline else {
            stopReason = "probe_timeout"
            break
        }
        if !windowSnapshotFinalized {
            if let currentWindow = AppWindow.find(pid: pid) {
                window = currentWindow
                display = AppDisplay.match(currentWindow)
            }
            // Wait for a foreground window when possible; retain a background-window
            // snapshot if the runner never brings it forward. Stop polling Quartz
            // before the timed workload to minimize interference.
            if ((window?.frontmost ?? false) && display != nil)
                || (window != nil && now - startedAt > 2.0) {
                windowSnapshotFinalized = true
                displayMetadata = display?.metadata
                if !metadataOnly, let display, #available(macOS 14.0, *) {
                    let clock = DisplayClock()
                    clock.start(display.screen)
                    clockObject = clock
                }
            }
        }
        let next = Date(timeIntervalSinceNow: windowSnapshotFinalized ? 0.25 : 0.10)
        // Service the observer link without polling process liveness at each refresh.
        // If AppKit supplies no run-loop sources, wait out the remaining poll interval.
        RunLoop.main.run(until: next)
        let remaining = next.timeIntervalSinceNow
        if remaining > 0 { Thread.sleep(forTimeInterval: remaining) }
    }
    let endedAt = CACurrentMediaTime()

    var clockStatus = metadataOnly ? "disabled" : "display_unavailable"
    var samples: [[NSNumber]] = []
    var discardedSamples = 0
    if #available(macOS 14.0, *), let clock = clockObject as? DisplayClock {
        clock.stop()
        discardedSamples = clock.discardedSamples
        samples = clock.samples.map { s in
            [NSNumber(value: s.ticks), NSNumber(value: s.hostSeconds),
             NSNumber(value: s.currentSeconds), NSNumber(value: s.targetSeconds)]
        }
        clockStatus = !samples.isEmpty ? "available" : "no_callbacks"
    } else if !metadataOnly && display != nil {
        if #available(macOS 14.0, *) { clockStatus = "not_started_before_app_exit" }
        else { clockStatus = "unsupported_macos_version" }
    }
    let windowMetadata: [String: Any]? = window.map { w in
        [
            "id": w.id,
            "frontmost": nullIfMissing(w.frontmost),
            "observed_at_mach_absolute_ticks": w.observedAtMachTicks,
            "bounds_points": [
                "x": w.bounds.origin.x, "y": w.bounds.origin.y,
                "width": w.bounds.width, "height": w.bounds.height,
            ],
            "display_id": nullIfMissing(display?.id),
            "display_intersection_fraction": nullIfMissing(display?.intersectionFraction),
        ]
    }
    var timebase = mach_timebase_info_data_t()
    let hasTimebase = mach_timebase_info(&timebase) == KERN_SUCCESS && timebase.denom > 0
    let data: [String: Any] = [
        "schema_version": 1,
        "app_pid": pid,
        "status": window == nil ? "no_onscreen_app_window" : (display == nil ? "display_unavailable" : "ok"),
        "stop_reason": stopReason,
        "elapsed_seconds": endedAt - startedAt,
        "host": hostMetadata(),
        "window": nullIfMissing(windowMetadata),
        "display": nullIfMissing(displayMetadata ?? display?.metadata),
        "clock": [
            "status": clockStatus,
            "source": "NSScreen.displayLink",
            "timebase": "CACurrentMediaTime",
            "mach_timebase_numer": nullIfMissing(hasTimebase ? timebase.numer : nil),
            "mach_timebase_denom": nullIfMissing(hasTimebase ? timebase.denom : nil),
            "sample_columns": sampleColumns,
            "samples": samples,
            "discarded_samples": discardedSamples,
            "measures_app_presentations": false,
        ],
    ]
    try JSONSerialization.data(withJSONObject: data, options: [.sortedKeys])
        .write(to: output, options: .atomic)
}

let arguments = CommandLine.arguments
guard arguments.count == 3 || (arguments.count == 4 && arguments[3] == "--metadata-only"),
      let pid = Int32(arguments[1]), pid > 1, pid != getpid(),
      arguments[2].hasPrefix("/") else {
    fputs("usage: clock <app-pid> <absolute-output-path> [--metadata-only]\n", stderr)
    exit(2)
}
guard environmentValue("GITHUB_ACTIONS") == "true", environmentValue("RUNNER_ENVIRONMENT") == "github-hosted",
      environmentValue("RUNNER_OS") == "macOS" else {
    fputs("clock requires a disposable GitHub-hosted macOS runner\n", stderr)
    exit(2)
}

do {
    // Command-line entry runs on the main thread, as AppKit requires.
    try MainActor.assumeIsolated {
        try run(pid: pid, output: URL(fileURLWithPath: arguments[2]),
                metadataOnly: arguments.count == 4)
    }
} catch {
    // No local path or user information in diagnostic output.
    fputs("could not write benchmark display provenance\n", stderr)
    exit(1)
}
