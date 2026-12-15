// CI only. Observe the test child's window, not its pixels or other apps' titles.
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2, let child = Int(CommandLine.arguments[1]) else {
    exit(2)
}
let options: CGWindowListOption = [.optionOnScreenOnly, .excludeDesktopElements]
let deadline = ProcessInfo.processInfo.systemUptime + 30.0
while ProcessInfo.processInfo.systemUptime < deadline {
    guard let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID)
        as? [[String: Any]] else {
        print("No WindowServer session available")
        exit(2)
    }
    for window in windows {
        guard let pid = window[kCGWindowOwnerPID as String] as? Int, pid == child,
              let bounds = window[kCGWindowBounds as String] as? [String: NSNumber],
              let width = bounds["Width"]?.intValue,
              let height = bounds["Height"]?.intValue,
              width >= 360, height >= 240 else { continue }
        print("Release window is on screen (\(width) x \(height) points)")
        exit(0)
    }
    Thread.sleep(forTimeInterval: 0.25)
}
print("No visible app window after 30 seconds")
exit(1)
