import Foundation
import CoreGraphics
import AppKit
import ApplicationServices

// --- Configuration ---
let filterBlankWindows = true
let includeAll = CommandLine.arguments.dropFirst().contains("--all")
// ---------------------

var hasScreenRecording = CGPreflightScreenCaptureAccess()
if !hasScreenRecording {
    hasScreenRecording = CGRequestScreenCaptureAccess()
}

if !AXIsProcessTrusted() {
    let promptKey = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
    _ = AXIsProcessTrustedWithOptions([promptKey: true] as CFDictionary)
}

let options = CGWindowListOption(arrayLiteral: .optionAll)
guard let windowListInfo = CGWindowListCopyWindowInfo(options, kCGNullWindowID) as? [[String: Any]] else {
    print("Failed to get window list.", to: &standardError)
    exit(1)
}

for window in windowListInfo {
    let layer = window[kCGWindowLayer as String] as? Int ?? 0
    guard layer == 0 else { continue }

    let alpha = window[kCGWindowAlpha as String] as? Double ?? 1.0
    guard alpha > 0.0 else { continue }

    guard let appName = window[kCGWindowOwnerName as String] as? String, !appName.isEmpty else { continue }

    guard let boundsDict = window[kCGWindowBounds as String] as? [String: Any],
          let x = boundsDict["X"] as? CGFloat,
          let y = boundsDict["Y"] as? CGFloat,
          let w = boundsDict["Width"] as? CGFloat,
          let h = boundsDict["Height"] as? CGFloat,
          w > 0, h > 0 else { continue }
    let boundsString = "\(Int(x)),\(Int(y)),\(Int(w)),\(Int(h))"

    let rawPid = window[kCGWindowOwnerPID as String] as? Int32 ?? 0
    let pid = rawPid
    let isRegularApp = NSRunningApplication(processIdentifier: rawPid)?.activationPolicy == .regular
    if !includeAll && !isRegularApp { continue }

    let windowId = window[kCGWindowNumber as String] as? Int ?? 0

    let rawTitle = window[kCGWindowName as String] as? String ?? ""
    let trimmedTitle = rawTitle.trimmingCharacters(in: .whitespacesAndNewlines)
    if trimmedTitle.isEmpty {
        if hasScreenRecording {
            if filterBlankWindows { continue }
        } else if !isRegularApp {
            // Without Screen Recording permission, CGWindowList omits titles for other apps.
            // Keep regular GUI apps visible with a placeholder so the picker isn't empty.
            continue
        }
    }
    let title = trimmedTitle.isEmpty ? "<Needs Permission Grant>" : rawTitle

    // Columns: Title \n App \n PID \n Bounds \n WindowID \0
    print("\(title)\n\(appName)\n\(pid)\n\(boundsString)\n\(windowId)", terminator: "\0")
}

// Redirect errors to stderr
struct StandardError: TextOutputStream {
    func write(_ string: String) {
        fputs(string, stderr)
    }
}
var standardError = StandardError()