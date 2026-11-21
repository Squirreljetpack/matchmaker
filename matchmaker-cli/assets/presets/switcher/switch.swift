// switch.swift
//
// COMPILE:
//   swiftc switch.swift -o switch \
//     -F /System/Library/PrivateFrameworks \
//     -framework SkyLight \
//     -Xlinker -rpath -Xlinker /System/Library/PrivateFrameworks
//
//   ./switch --pid <pid> [--title <title>] [--bounds <x,y,w,h>]

import AppKit
import ApplicationServices
import CoreGraphics

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - Private API declarations
// ─────────────────────────────────────────────────────────────────────────────

@_silgen_name("SLSMainConnectionID")
func SLSMainConnectionID() -> Int32

@_silgen_name("SLSCopySpacesForWindows")
func SLSCopySpacesForWindows(_ cid: Int32, _ mask: Int32, _ wids: CFArray) -> CFArray?

@_silgen_name("SLSCopyManagedDisplaySpaces")
func SLSCopyManagedDisplaySpaces(_ cid: Int32) -> CFArray?

@_silgen_name("SLSCopyManagedDisplayForSpace")
func SLSCopyManagedDisplayForSpace(_ cid: Int32, _ sid: UInt64) -> Unmanaged<CFString>?

@_silgen_name("SLSManagedDisplayGetCurrentSpace")
func SLSManagedDisplayGetCurrentSpace(_ cid: Int32, _ display: CFString) -> UInt64

@_silgen_name("CGSGetSymbolicHotKeyValue")
func CGSGetSymbolicHotKeyValue(_ hotKey: UInt32, _ keyEquivalent: UnsafeMutablePointer<UInt16>, _ virtualKeyCode: UnsafeMutablePointer<UInt16>, _ modifiers: UnsafeMutablePointer<UInt32>) -> CGError

@_silgen_name("CGSIsSymbolicHotKeyEnabled")
func CGSIsSymbolicHotKeyEnabled(_ hotKey: UInt32) -> Bool

@_silgen_name("CGSSetSymbolicHotKeyEnabled")
@discardableResult
func CGSSetSymbolicHotKeyEnabled(_ hotKey: UInt32, _ isEnabled: Bool) -> CGError

@_silgen_name("CGSMainConnectionID")
func CGSMainConnectionID() -> UInt32

@_silgen_name("CGSGetWindowOwner")
@discardableResult
func CGSGetWindowOwner(_ cid: UInt32, _ wid: CGWindowID, _ owner: inout UInt32) -> CGError

@_silgen_name("CGSGetConnectionPSN")
@discardableResult
func CGSGetConnectionPSN(_ cid: UInt32, _ psn: inout ProcessSerialNumber) -> CGError

@_silgen_name("_SLPSSetFrontProcessWithOptions")
@discardableResult
func _SLPSSetFrontProcessWithOptions(_ psn: inout ProcessSerialNumber, _ wid: CGWindowID, _ mode: UInt32) -> CGError

@_silgen_name("SLPSPostEventRecordTo")
@discardableResult
func SLPSPostEventRecordTo(_ psn: inout ProcessSerialNumber, _ bytes: UnsafeMutableRawPointer) -> CGError

@_silgen_name("_AXUIElementGetWindow")
func _AXUIElementGetWindow(_ element: AXUIElement, _ wid: inout CGWindowID) -> AXError

@_silgen_name("GetProcessPID")
func GetProcessPID(_ psn: UnsafePointer<ProcessSerialNumber>, _ pid: inout pid_t) -> OSStatus

@_silgen_name("GetProcessForPID")
func GetProcessForPID(_ pid: pid_t, _ psn: inout ProcessSerialNumber) -> OSStatus

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - SkyLight / WindowServer Nudge
// ─────────────────────────────────────────────────────────────────────────────

func makeKeyWindow(psn: inout ProcessSerialNumber, wid: CGWindowID) {
    var widCopy = wid
    var bytes = [UInt8](repeating: 0, count: 0xf8)
    bytes[0x04] = 0xF8
    bytes[0x3a] = 0x10
    withUnsafeBytes(of: &widCopy) { w in
        bytes.replaceSubrange(0x3c..<0x3c + w.count, with: w)
    }
    for i in 0x20..<0x30 {
        bytes[i] = 0xFF
    }
    bytes[0x08] = 0x01
    _ = bytes.withUnsafeMutableBytes { SLPSPostEventRecordTo(&psn, $0.baseAddress!) }
    bytes[0x08] = 0x02
    _ = bytes.withUnsafeMutableBytes { SLPSPostEventRecordTo(&psn, $0.baseAddress!) }
}

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - Accessibility Trust Check
// ─────────────────────────────────────────────────────────────────────────────

@discardableResult
func checkAccessibilityTrust() -> Bool {
    let trusted = AXIsProcessTrusted()
    if !trusted {
        let selfPath = Bundle.main.executablePath ?? CommandLine.arguments[0]
        fputs("Binary path : \(selfPath)\n", stderr)
        fputs("""
        WARNING: Process is not trusted for Accessibility (AX calls will return -25211).
                 If your terminal (e.g. Alacritty) already appears enabled in
                 System Settings → Privacy & Security → Accessibility, its ad-hoc
                 signature hash is likely stale in TCC. Fix with:
                   tccutil reset Accessibility org.alacritty
                 then remove (-) and re-add Alacritty in Accessibility.
        """, stderr)
        fputs("\n", stderr)
    }
    return trusted
}

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - AX helpers
// ─────────────────────────────────────────────────────────────────────────────

extension AXUIElement {
    func axValue<T>(for attribute: String) -> T? {
        var ref: CFTypeRef?
        guard AXUIElementCopyAttributeValue(self, attribute as CFString, &ref) == .success else { return nil }
        return ref as? T
    }
    var cgWindowId: CGWindowID? {
        var wid = CGWindowID(0)
        guard _AXUIElementGetWindow(self, &wid) == .success, wid != 0 else { return nil }
        return wid
    }
}

func wakeElectronAXTree(pid: pid_t) {
    var observer: AXObserver?
    guard AXObserverCreate(pid, { _, _, _, _ in }, &observer) == .success,
          let obs = observer else {
        fputs("  [AXWake] Failed to create observer\n", stderr)
        return
    }
    let app = AXUIElementCreateApplication(pid)
    // Public API - may not be enough for Electron, but try first
    let err = AXObserverAddNotification(obs, app, kAXWindowCreatedNotification as CFString, nil)
    fputs("  [AXWake] AXObserverAddNotification result: \(err.rawValue)\n", stderr)
    CFRunLoopAddSource(CFRunLoopGetCurrent(), AXObserverGetRunLoopSource(obs), .defaultMode)
    // Spin the runloop once so the observer registration actually fires
    CFRunLoopRunInMode(.defaultMode, 0.0, true)
}

// Menu Bar hack: Programmatically click the window title in the app's native Menu Bar
@discardableResult
func axSelectWindowViaMenu(pid: pid_t, targetTitle: String) -> Bool {
    guard !targetTitle.isEmpty else { return false }
    let app = AXUIElementCreateApplication(pid)

    var menuBarRef: CFTypeRef?

    let mbErr = AXUIElementCopyAttributeValue(app, kAXMenuBarAttribute as CFString, &menuBarRef)
    fputs("  [Menu] kAXMenuBarAttribute result: \(mbErr.rawValue)\n", stderr)
    guard mbErr == .success else { return false }
    let menuBar = menuBarRef as! AXUIElement

    var menusRef: CFTypeRef?
    guard AXUIElementCopyAttributeValue(menuBar, kAXChildrenAttribute as CFString, &menusRef) == .success,
          let menus = menusRef as? [AXUIElement] else { return false }

    // Prioritize the Window menu first so we don't accidentally click matching names in File/Bookmarks/History
    let orderedMenus = menus.sorted { lhs, rhs in
        let lTitle = (lhs.axValue(for: kAXTitleAttribute) as String?) == "Window"
        let rTitle = (rhs.axValue(for: kAXTitleAttribute) as String?) == "Window"
        return lTitle && !rTitle
    }

    for menu in orderedMenus {
        var menuItemsRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(menu, kAXChildrenAttribute as CFString, &menuItemsRef) == .success,
              let submenus = menuItemsRef as? [AXUIElement],
              let dropDown = submenus.first else { continue }

        var itemsRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(dropDown, kAXChildrenAttribute as CFString, &itemsRef) == .success,
              let items = itemsRef as? [AXUIElement] else { continue }

        for item in items {
            var itemTitleRef: CFTypeRef?
            if AXUIElementCopyAttributeValue(item, kAXTitleAttribute as CFString, &itemTitleRef) == .success,
               let itemTitle = itemTitleRef as? String {

                // Account for apps truncating long titles in the menu (e.g. "Braess's parado…")
                var cleanItem = itemTitle
                if cleanItem.hasSuffix("…") { cleanItem.removeLast() }

                if itemTitle == targetTitle || (targetTitle.hasPrefix(cleanItem) && cleanItem.count > 5) {
                    fputs("  [Menu] Found item '\(itemTitle)' — pressing...\n", stderr)
                    let result = AXUIElementPerformAction(item, kAXPressAction as CFString)
                    fputs("  [Menu] AXPerformAction result: \(result.rawValue)\n", stderr)
                    if result == .success {
                        return true
                    }
                }
            }
        }
    }
    return false
}

enum SpaceSwitchResult {
    case switched
    case alreadyCurrent
    case unavailable
}

func triggerSymbolicHotKey(_ hotKey: UInt32) -> Bool {
    var eq: UInt16 = 0
    var vk: UInt16 = 0
    var mod: UInt32 = 0
    let err = CGSGetSymbolicHotKeyValue(hotKey, &eq, &vk, &mod)
    guard err == .success, vk != 0xFFFF, vk < 128 else {
        fputs("  [Space] CGSGetSymbolicHotKeyValue(\(hotKey)) failed: err=\(err.rawValue) vk=\(vk)\n", stderr)
        return false
    }

    let wasEnabled = CGSIsSymbolicHotKeyEnabled(hotKey)
    if !wasEnabled {
        let enErr = CGSSetSymbolicHotKeyEnabled(hotKey, true)
        if enErr != .success {
            fputs("  [Space] CGSSetSymbolicHotKeyEnabled(\(hotKey), true) failed: \(enErr.rawValue)\n", stderr)
            return false
        }
    }

    defer {
        if !wasEnabled {
            Thread.sleep(forTimeInterval: 0.05)
            _ = CGSSetSymbolicHotKeyEnabled(hotKey, false)
        }
    }

    guard let down = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(vk), keyDown: true),
          let up   = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(vk), keyDown: false) else {
        return false
    }
    let flags = CGEventFlags(rawValue: UInt64(mod))
    down.flags = flags
    up.flags = flags
    down.post(tap: .cgSessionEventTap)
    up.post(tap: .cgSessionEventTap)
    return true
}

func postDockSwipeStep(right: Bool) {
    let sign: Double = right ? 1.0 : -1.0
    func makeEvent(phase: Int64) -> CGEvent? {
        guard let ev = CGEvent(source: nil) else { return nil }
        ev.setIntegerValueField(CGEventField(rawValue: 55)!, value: 30)   // kCGSEventDockControl
        ev.setIntegerValueField(CGEventField(rawValue: 110)!, value: 23)  // kIOHIDEventTypeDockSwipe
        ev.setIntegerValueField(CGEventField(rawValue: 132)!, value: phase)
        ev.setIntegerValueField(CGEventField(rawValue: 113)!, value: right ? 1 : 0)
        ev.setIntegerValueField(CGEventField(rawValue: 123)!, value: 1)   // horizontal
        ev.setDoubleValueField(CGEventField(rawValue: 116)!, value: 0)
        ev.setDoubleValueField(CGEventField(rawValue: 121)!, value: Double(Float.leastNonzeroMagnitude))
        ev.setDoubleValueField(CGEventField(rawValue: 124)!, value: sign)
        ev.setDoubleValueField(CGEventField(rawValue: 129)!, value: sign * 9999.0)
        return ev
    }
    guard let began = makeEvent(phase: 1), let ended = makeEvent(phase: 4) else { return }
    began.post(tap: .cghidEventTap)
    ended.post(tap: .cghidEventTap)
}

func waitForSpace(_ cid: Int32, display: CFString, targetSpace: UInt64, timeoutMs: Int) -> Bool {
    let steps = max(1, timeoutMs / 20)
    for _ in 0..<steps {
        if SLSManagedDisplayGetCurrentSpace(cid, display) == targetSpace {
            return true
        }
        Thread.sleep(forTimeInterval: 0.02)
    }
    return SLSManagedDisplayGetCurrentSpace(cid, display) == targetSpace
}

// Switch Spaces cleanly through Dock (WhichSpace method: instant DockSwipe + SymbolicHotKey 118+N / 79 / 81)
// instead of mutating SLSManagedDisplaySetCurrentSpace directly (which desyncs MenuBarAgent).
func switchToWindowSpaceIfNeeded(wid: CGWindowID) -> SpaceSwitchResult {
    let cid = SLSMainConnectionID()
    let winArr = [NSNumber(value: wid)] as CFArray
    var spaces = (SLSCopySpacesForWindows(cid, 0x7, winArr) as? [NSNumber])?.map(\.uint64Value) ?? []
    if spaces.isEmpty {
        spaces = (SLSCopySpacesForWindows(cid, -1, winArr) as? [NSNumber])?.map(\.uint64Value) ?? []
    }
    let validSpaces = spaces.filter { $0 != 0 }
    guard let targetSpace = validSpaces.first,
          let dispRef = SLSCopyManagedDisplayForSpace(cid, targetSpace) else {
        fputs("  [Space] SLSCopySpacesForWindows returned no space for WID \(wid).\n", stderr)
        return .unavailable
    }
    let displayUUID = dispRef.takeRetainedValue()
    let displayStr = displayUUID as String
    let currentSpace = SLSManagedDisplayGetCurrentSpace(cid, displayUUID)
    if validSpaces.contains(currentSpace) {
        fputs("  [Space] Window is already on current Space (\(currentSpace)).\n", stderr)
        return .alreadyCurrent
    }

    guard let dispSpaces = SLSCopyManagedDisplaySpaces(cid) as? [[String: Any]],
          let dispEntry = dispSpaces.first(where: { ($0["Display Identifier"] as? String) == displayStr }),
          let spaceList = dispEntry["Spaces"] as? [[String: Any]] else {
        fputs("  [Space] Could not read display Spaces list.\n", stderr)
        return .unavailable
    }

    let ordered: [(id: UInt64, type: Int)] = spaceList.compactMap { s in
        guard let sid = s["ManagedSpaceID"] as? UInt64,
              let uuid = s["uuid"] as? String, !uuid.isEmpty else { return nil }
        let type = s["type"] as? Int ?? 0
        guard type == 0 || type == 4 else { return nil }
        return (sid, type)
    }
    guard let curIdx = ordered.firstIndex(where: { $0.id == currentSpace }),
          let tgtIdx = ordered.firstIndex(where: { $0.id == targetSpace }) else {
        fputs("  [Space] Could not locate current (\(currentSpace)) or target (\(targetSpace)) in display list.\n", stderr)
        return .unavailable
    }

    let delta = tgtIdx - curIdx
    fputs("  [Space] Switching Space \(currentSpace) -> \(targetSpace) (delta=\(delta), type=\(ordered[tgtIdx].type))...\n", stderr)

    // 1. Instant DockSwipe for adjacent Space (1 step left or right)
    if abs(delta) == 1 {
        postDockSwipeStep(right: delta > 0)
        if waitForSpace(cid, display: displayUUID, targetSpace: targetSpace, timeoutMs: 160) {
            Thread.sleep(forTimeInterval: 0.05)
            fputs("  [Space] Switched via instant DockSwipe.\n", stderr)
            return .switched
        }
    }

    // 2. Direct SymbolicHotKey jump for Desktop Spaces 1..16 (118 + zero-based desktop index)
    if ordered[tgtIdx].type == 0 {
        let desktopIds = ordered.filter { $0.type == 0 }.map(\.id)
        if let desktopIdx = desktopIds.firstIndex(of: targetSpace), desktopIdx < 16 {
            let hk = UInt32(118 + desktopIdx)
            if triggerSymbolicHotKey(hk),
               waitForSpace(cid, display: displayUUID, targetSpace: targetSpace, timeoutMs: 700) {
                Thread.sleep(forTimeInterval: 0.08)
                fputs("  [Space] Switched via SymbolicHotKey(\(hk)).\n", stderr)
                return .switched
            }
        }
    }

    // 3. Stepwise fallback for Full-Screen (type 4) or Desktop > 16 using Left (79) / Right (81)
    let stepHotKey: UInt32 = delta > 0 ? 81 : 79
    for step in 0..<abs(delta) {
        let nextExpected = ordered[curIdx + (delta > 0 ? step + 1 : -(step + 1))].id
        postDockSwipeStep(right: delta > 0)
        if !waitForSpace(cid, display: displayUUID, targetSpace: nextExpected, timeoutMs: 160) {
            guard triggerSymbolicHotKey(stepHotKey) else { break }
            _ = waitForSpace(cid, display: displayUUID, targetSpace: nextExpected, timeoutMs: 500)
        }
    }

    if SLSManagedDisplayGetCurrentSpace(cid, displayUUID) == targetSpace {
        Thread.sleep(forTimeInterval: 0.08)
        fputs("  [Space] Switched to Space \(targetSpace).\n", stderr)
        return .switched
    }

    fputs("  [Space] Space switch did not reach \(targetSpace) (current=\(SLSManagedDisplayGetCurrentSpace(cid, displayUUID))).\n", stderr)
    return .unavailable
}

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - Focus Routines (AltTab-style: Window menu + 0x200 + makeKeyWindow + AXRaise)
// ─────────────────────────────────────────────────────────────────────────────

@discardableResult
func skyLightFrontWindow(pid: pid_t, targetWid: CGWindowID) -> Bool {
    let cid = CGSMainConnectionID()
    var psn = ProcessSerialNumber()
    let psnErr = GetProcessForPID(pid, &psn)

    if psnErr == noErr {
        let frontErr = _SLPSSetFrontProcessWithOptions(&psn, targetWid, 0x200)
        fputs("  [Focus] _SLPSSetFrontProcessWithOptions(0x200) result: \(frontErr.rawValue)\n", stderr)
        makeKeyWindow(psn: &psn, wid: targetWid)
    }

    var ownerCid = UInt32(0)
    CGSGetWindowOwner(cid, targetWid, &ownerCid)

    var psnFromCGS = ProcessSerialNumber()
    if ownerCid != 0 {
        CGSGetConnectionPSN(ownerCid, &psnFromCGS)
        let psnsDiffer = (psnFromCGS.highLongOfPSN != psn.highLongOfPSN ||
                          psnFromCGS.lowLongOfPSN  != psn.lowLongOfPSN)

        if psnsDiffer {
            fputs("  [Focus] CGS Owner differs from App. Firing fallback PSN.\n", stderr)
            _SLPSSetFrontProcessWithOptions(&psnFromCGS, targetWid, 0x200)
            makeKeyWindow(psn: &psnFromCGS, wid: targetWid)
        }
    }

    return psnErr == noErr || ownerCid != 0
}

@discardableResult
func raiseAXWindow(pid: pid_t, targetWid: CGWindowID, targetTitle: String) -> Bool {
    let axApp = AXUIElementCreateApplication(pid)
    let axWindows: [AXUIElement] = axApp.axValue(for: kAXWindowsAttribute) ?? []

    var match = axWindows.first(where: { $0.cgWindowId == targetWid })
    if match == nil {
        match = axWindows.first(where: {
            let title: String? = $0.axValue(for: kAXTitleAttribute)
            return title == targetTitle && !targetTitle.isEmpty
        })
    }

    guard let axWin = match else {
        return false
    }

    AXUIElementSetAttributeValue(axWin, kAXMainAttribute as CFString, true as CFTypeRef)
    AXUIElementSetAttributeValue(axWin, kAXFocusedAttribute as CFString, true as CFTypeRef)
    let raiseErr = AXUIElementPerformAction(axWin, kAXRaiseAction as CFString)
    fputs("  [Focus] AX raise result: \(raiseErr.rawValue)\n", stderr)
    return raiseErr == .success
}

func focusOnActiveSpace(pid: pid_t, targetWid: CGWindowID, targetTitle: String, axTrusted: Bool, afterSpaceSwitch: Bool) {
    _ = skyLightFrontWindow(pid: pid, targetWid: targetWid)

    if axTrusted {
        if raiseAXWindow(pid: pid, targetWid: targetWid, targetTitle: targetTitle) {
            return
        }
        if afterSpaceSwitch {
            for delay in [0.08, 0.15] {
                Thread.sleep(forTimeInterval: delay)
                if raiseAXWindow(pid: pid, targetWid: targetWid, targetTitle: targetTitle) {
                    return
                }
            }
        }
        fputs("  [Focus] AX raise failed (Window hidden from AX tree).\n", stderr)

        if !targetTitle.isEmpty && axSelectWindowViaMenu(pid: pid, targetTitle: targetTitle) {
            fputs("  [Focus] AX Menu Item click succeeded! Native routing triggered.\n", stderr)
            return
        }
    }
    fputs("  [Focus] Relied on SkyLight CGS events.\n", stderr)
}

func focusOtherSpace(pid: pid_t, runningApp: NSRunningApplication, targetWid: CGWindowID, targetTitle: String, axTrusted: Bool) {
    // 1. Cleanest path: click the window in the app's Window menu so macOS + the app
    //    orchestrate the Space transition natively with zero menu-bar desync.
    if axTrusted && !targetTitle.isEmpty && axSelectWindowViaMenu(pid: pid, targetTitle: targetTitle) {
        fputs("  [Focus] Native Space switch via Window menu.\n", stderr)
        Thread.sleep(forTimeInterval: 0.3)
        _ = skyLightFrontWindow(pid: pid, targetWid: targetWid)
        _ = raiseAXWindow(pid: pid, targetWid: targetWid, targetTitle: targetTitle)
        return
    }

    // 2. AltTab pattern: _SLPSSetFrontProcessWithOptions(0x200) + makeKeyWindow triggers
    //    macOS's native Space swoosh for `targetWid`, then retry AXRaise as it enters the AX tree.
    let skyLightOk = skyLightFrontWindow(pid: pid, targetWid: targetWid)
    if skyLightOk && axTrusted {
        for delay in [0.1, 0.2, 0.3] {
            Thread.sleep(forTimeInterval: delay)
            if raiseAXWindow(pid: pid, targetWid: targetWid, targetTitle: targetTitle) {
                return
            }
        }
        fputs("  [Focus] AX raise retries exhausted after SkyLight front.\n", stderr)
        return
    }

    if skyLightOk {
        fputs("  [Focus] Relied on SkyLight CGS events.\n", stderr)
        return
    }

    // 3. Last resort when PSN lookup failed
    if let bundleURL = runningApp.bundleURL {
        fputs("  [Focus] Falling back to NSWorkspace.openApplication...\n", stderr)
        let config = NSWorkspace.OpenConfiguration()
        config.activates = true
        let sema = DispatchSemaphore(value: 0)
        NSWorkspace.shared.openApplication(at: bundleURL, configuration: config) { _, error in
            if let error = error {
                fputs("openApplication error: \(error)\n", stderr)
                sema.signal()
                return
            }
            Thread.sleep(forTimeInterval: 0.3)
            _ = raiseAXWindow(pid: pid, targetWid: targetWid, targetTitle: targetTitle)
            sema.signal()
        }
        sema.wait()
    } else {
        runningApp.activate()
        Thread.sleep(forTimeInterval: 0.4)
        _ = raiseAXWindow(pid: pid, targetWid: targetWid, targetTitle: targetTitle)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - CGWindowList
// ─────────────────────────────────────────────────────────────────────────────

struct WinInfo {
    let wid: CGWindowID
    let pid: pid_t
    let title: String
    let bounds: CGRect
    let onScreen: Bool
}

func allWindows() -> [WinInfo] {
    guard let list = CGWindowListCopyWindowInfo(
        [.optionAll, .excludeDesktopElements], kCGNullWindowID
    ) as? [[String: Any]] else { return [] }
    return list.compactMap { d in
        guard
            let wid  = d[kCGWindowNumber as String] as? CGWindowID,
            let pid  = d[kCGWindowOwnerPID as String] as? pid_t,
            (d[kCGWindowLayer as String] as? Int ?? 999) == 0,
            let bd   = d[kCGWindowBounds as String],
            let bounds = CGRect(dictionaryRepresentation: bd as! CFDictionary),
            bounds.width > 0, bounds.height > 0
        else { return nil }
        return WinInfo(
            wid: wid, pid: pid,
            title: d[kCGWindowName as String] as? String ?? "",
            bounds: bounds,
            onScreen: d[kCGWindowIsOnscreen as String] as? Bool ?? false
        )
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - Args
// ─────────────────────────────────────────────────────────────────────────────

var targetPID:    pid_t?  = nil
var targetTitle:  String? = nil
var targetBounds: CGRect? = nil

var args = CommandLine.arguments.dropFirst()
while let arg = args.popFirst() {
    switch arg {
    case "--pid":
        if let v = args.popFirst(), let p = pid_t(v) { targetPID = p }
    case "--title":
        targetTitle = args.popFirst()
    case "--bounds":
        if let v = args.popFirst() {
            let p = v.split(separator: ",").compactMap { Double($0) }
            if p.count == 4 { targetBounds = CGRect(x: p[0], y: p[1], width: p[2], height: p[3]) }
        }
    default: break
    }
}

guard let pid = targetPID else {
    fputs("Usage: switch --pid <pid> [--title <title>] [--bounds <x,y,w,h>]\n", stderr)
    exit(1)
}

let axTrusted = checkAccessibilityTrust()

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - Window selection & Diagnostics
// ─────────────────────────────────────────────────────────────────────────────

let allAppWindows = allWindows().filter { $0.pid == pid }
guard !allAppWindows.isEmpty else {
    fputs("ERROR: No layer-0 windows found for PID \(pid). Check Accessibility permission.\n", stderr)
    exit(1)
}

fputs("--- Diagnostic: All layer-0 windows for PID \(pid) ---\n", stderr)
for c in allAppWindows {
    fputs("WID: \(c.wid) | Bounds: \(Int(c.bounds.width))x\(Int(c.bounds.height)) @ \(Int(c.bounds.minX)),\(Int(c.bounds.minY)) | Title: '\(c.title)' | OnScreen: \(c.onScreen)\n", stderr)
}
fputs("------------------------------------------------------\n", stderr)

var candidates = allAppWindows
fputs("Found \(candidates.count) window(s) for PID \(pid).\n", stderr)

if candidates.count > 1, let t = targetTitle {
    let f = candidates.filter { $0.title == t }
    if !f.isEmpty {
        candidates = f
        fputs("After --title filter: \(candidates.count) window(s) remain.\n", stderr)
    } else {
        fputs("Note: --title '\(t)' matched nothing; skipping.\n", stderr)
    }
}
if candidates.count > 1, let b = targetBounds {
    let m: CGFloat = 10
    let f = candidates.filter {
        abs($0.bounds.minX-b.minX)<=m && abs($0.bounds.minY-b.minY)<=m &&
        abs($0.bounds.width-b.width)<=m && abs($0.bounds.height-b.height)<=m
    }
    if !f.isEmpty {
        candidates = f
        fputs("After --bounds filter: \(candidates.count) window(s) remain.\n", stderr)
    }
}
if candidates.count > 1 {
    let on = candidates.filter { $0.onScreen }
    candidates = [on.first ?? candidates[0]]
    fputs("Still ambiguous — picked \(on.isEmpty ? "first" : "on-screen"): '\(candidates[0].title)'\n", stderr)
}

let target = candidates[0]
fputs("Focusing CGWindowID=\(target.wid) '\(target.title)' " +
      "@ \(Int(target.bounds.minX)),\(Int(target.bounds.minY)) " +
      "\(Int(target.bounds.width))×\(Int(target.bounds.height)) " +
      "(onScreen=\(target.onScreen))\n", stderr)

// ─────────────────────────────────────────────────────────────────────────────
// MARK: - Focus Execution
// ─────────────────────────────────────────────────────────────────────────────

guard let runningApp = NSRunningApplication(processIdentifier: pid) else {
    fputs("ERROR: No NSRunningApplication for PID \(pid)\n", stderr)
    exit(1)
}

if axTrusted {
    wakeElectronAXTree(pid: pid)
}

switch switchToWindowSpaceIfNeeded(wid: target.wid) {
case .switched:
    focusOnActiveSpace(pid: pid, targetWid: target.wid, targetTitle: target.title, axTrusted: axTrusted, afterSpaceSwitch: true)

case .alreadyCurrent:
    focusOnActiveSpace(pid: pid, targetWid: target.wid, targetTitle: target.title, axTrusted: axTrusted, afterSpaceSwitch: false)

case .unavailable:
    if target.onScreen {
        focusOnActiveSpace(pid: pid, targetWid: target.wid, targetTitle: target.title, axTrusted: axTrusted, afterSpaceSwitch: false)
    } else {
        focusOtherSpace(
            pid: pid,
            runningApp: runningApp,
            targetWid: target.wid,
            targetTitle: target.title,
            axTrusted: axTrusted
        )
    }
}