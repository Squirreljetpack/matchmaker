import AppKit
import Foundation
import UniformTypeIdentifiers

// Swift helper to render canonical macOS System Settings icons as 256x256 PNGs.
// Accepts a Settings target ID (e.g. "com.apple.wifi-settings-extension",
// "com.apple.Siri-Settings.extension*siri-sae",
// "com.apple.systempreferences.AppleIDSettings:icloud"), a UTI, or a file path.
// Usage:
//   ./render_symbol <target_or_uti_or_path> <output_path>
//   ./render_symbol --inspect <target>

let args = CommandLine.arguments
let inspectMode = args.count >= 3 && args[1] == "--inspect"
guard inspectMode || args.count >= 3 else {
    fputs("Usage: render_symbol <target_or_uti_or_path> <output_path>\n", stderr)
    fputs("       render_symbol --inspect <target>\n", stderr)
    exit(1)
}

let rawInput = inspectMode ? args[2] : args[1]
let outputPath = inspectMode ? "" : args[2]

let canvasPx = 256

func renderToPNGData(_ image: NSImage, pixels: Int = canvasPx) -> Data? {
    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pixels,
        pixelsHigh: pixels,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    ) else { return nil }

    rep.size = NSSize(width: pixels, height: pixels)

    NSGraphicsContext.saveGraphicsState()
    guard let ctx = NSGraphicsContext(bitmapImageRep: rep) else {
        NSGraphicsContext.restoreGraphicsState()
        return nil
    }
    NSGraphicsContext.current = ctx
    ctx.imageInterpolation = .high

    NSColor.clear.set()
    NSRect(x: 0, y: 0, width: pixels, height: pixels).fill()

    let imageSize = image.size
    let canvasSize = CGFloat(pixels)
    let ratio = min(canvasSize / max(imageSize.width, 1), canvasSize / max(imageSize.height, 1))
    let newSize = CGSize(width: imageSize.width * ratio, height: imageSize.height * ratio)
    let origin = CGPoint(x: (canvasSize - newSize.width) / 2, y: (canvasSize - newSize.height) / 2)
    image.draw(
        in: NSRect(origin: origin, size: newSize),
        from: .zero,
        operation: .sourceOver,
        fraction: 1.0
    )

    NSGraphicsContext.restoreGraphicsState()
    return rep.representation(using: .png, properties: [:])
}

func saveImage(_ image: NSImage, to path: String) -> Bool {
    guard let pngData = renderToPNGData(image) else { return false }
    do {
        try pngData.write(to: URL(fileURLWithPath: path))
        return true
    } catch {
        return false
    }
}

func bundleIdentifier(at url: URL) -> String? {
    let plistURL = url.appendingPathComponent("Contents/Info.plist")
    guard let dict = NSDictionary(contentsOf: plistURL) else { return nil }
    return dict["CFBundleIdentifier"] as? String
}

func findBundle(for bundleId: String) -> URL? {
    let fm = FileManager.default
    let home = fm.homeDirectoryForCurrentUser.path
    let searchDirs = [
        "/System/Library/ExtensionKit/Extensions",
        "/System/Applications/System Settings.app/Contents/PlugIns",
        "/System/Cryptexes/App/System/Library/CoreServices",
        "/Library/ExtensionKit/Extensions",
        "\(home)/Library/ExtensionKit/Extensions",
    ]

    for dir in searchDirs {
        let dirURL = URL(fileURLWithPath: dir)
        guard let items = try? fm.contentsOfDirectory(
            at: dirURL,
            includingPropertiesForKeys: nil,
            options: [.skipsHiddenFiles]
        ) else { continue }

        for item in items {
            let ext = item.pathExtension
            if ext == "appex" {
                if bundleIdentifier(at: item) == bundleId {
                    return item
                }
            } else if ext == "appexlist" {
                if let dict = NSDictionary(contentsOf: item),
                   let exts = dict["AppExtensions"] as? [String: Any] {
                    for extPath in exts.keys {
                        let extURL = URL(fileURLWithPath: extPath)
                        if bundleIdentifier(at: extURL) == bundleId {
                            return extURL
                        }
                    }
                }
            }
        }
    }

    if let appURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleId) {
        return appURL
    }
    return nil
}

func resolveUTI(_ identifier: String) -> NSImage? {
    guard let utType = UTType(identifier), utType.identifier != "public.data" else {
        return nil
    }
    return NSWorkspace.shared.icon(for: utType)
}

func isGenericExtensionIcon(_ image: NSImage) -> Bool {
    guard let genericType = UTType("com.apple.app-extension") else { return false }
    let genericIcon = NSWorkspace.shared.icon(for: genericType)
    guard let a = renderToPNGData(image, pixels: 64),
          let b = renderToPNGData(genericIcon, pixels: 64) else {
        return false
    }
    return a == b
}

struct Resolution {
    var bundleURL: URL?
    var uti: String?
    var symbol: String?
    var source: String
    var image: NSImage?
}

func resolveTarget(_ raw: String) -> Resolution {
    let targetId = raw.split(separator: "?", maxSplits: 1).first.map(String.init) ?? raw

    // Direct file path (e.g. .prefPane or .appex)
    if targetId.hasPrefix("/"), FileManager.default.fileExists(atPath: targetId) {
        let icon = NSWorkspace.shared.icon(forFile: targetId)
        return Resolution(
            bundleURL: URL(fileURLWithPath: targetId),
            uti: nil,
            symbol: nil,
            source: "file",
            image: icon
        )
    }

    // Parse bundleId[*personality][:scene]
    var bundleId = targetId
    var personality: String?
    var scene: String?
    if let star = bundleId.firstIndex(of: "*") {
        personality = String(bundleId[bundleId.index(after: star)...])
        bundleId = String(bundleId[..<star])
    }
    if let colon = bundleId.firstIndex(of: ":") {
        scene = String(bundleId[bundleId.index(after: colon)...])
        bundleId = String(bundleId[..<colon])
    }

    if let bundleURL = findBundle(for: bundleId) {
        let plistURL = bundleURL.appendingPathComponent("Contents/Info.plist")
        let info = (NSDictionary(contentsOf: plistURL) as? [String: Any]) ?? [:]
        let ex = info["EXAppExtensionAttributes"] as? [String: Any]
        let sea = ex?["SettingsExtensionAttributes"] as? [String: Any]
        let cfIcons = info["CFBundleIcons"] as? [String: Any]
        let graphicCfg = cfIcons?["ISGraphicIconConfiguration"] as? [String: Any]
        let symbolName = graphicCfg?["ISSymbolName"] as? String

        // 1. Scene-specific UTI (e.g. AppleIDSettings:icloud)
        if let sc = scene,
           let scenes = sea?["scenes"] as? [String: Any],
           let scDict = scenes[sc] as? [String: Any],
           let uti = scDict["iconUTTypeIdentifier"] as? String,
           let img = resolveUTI(uti) {
            return Resolution(bundleURL: bundleURL, uti: uti, symbol: symbolName, source: "scene-uti", image: img)
        }

        // 2. Personality / representation UTI (prefer positive `== YES` predicate when multiple share a UUID)
        if let pers = personality,
           let reps = sea?["representations"] as? [[String: Any]] {
            let matching = reps.filter { rep in
                if let uuid = rep["sidebar-uuid"] as? String, uuid == pers { return true }
                return "\(rep)".contains(pers)
            }
            let preferred = matching.first(where: { rep in
                guard let pred = rep["predicate"] as? String else { return true }
                return pred.contains("== YES") || !pred.contains("!=")
            }) ?? matching.first
            if let uti = preferred?["sidebar-iconUTTypeIdentifier"] as? String,
               let img = resolveUTI(uti) {
                return Resolution(bundleURL: bundleURL, uti: uti, symbol: symbolName, source: "representation-uti", image: img)
            }
        }

        // 3. Root sidebar / alternate / IconServices UTI
        let rootUTIs = [
            sea?["sidebar-iconUTTypeIdentifier"] as? String,
            sea?["alt_icon_uttype"] as? String,
            cfIcons?["ISTypeIdentifier"] as? String,
        ].compactMap { $0 }

        for uti in rootUTIs {
            if let img = resolveUTI(uti) {
                return Resolution(bundleURL: bundleURL, uti: uti, symbol: symbolName, source: "root-uti", image: img)
            }
        }

        // 4. Native bundle icon via IconServices (renders CFBundleIcons.ISGraphicIconConfiguration and Assets.car CFBundleIconName)
        let hasDeclaredIcon = cfIcons != nil
            || info["CFBundleIconName"] != nil
            || info["CFBundleIconFile"] != nil
        if hasDeclaredIcon {
            let icon = NSWorkspace.shared.icon(forFile: bundleURL.path)
            if !isGenericExtensionIcon(icon) {
                return Resolution(bundleURL: bundleURL, uti: nil, symbol: symbolName, source: "bundle-icon", image: icon)
            }
        }

        return Resolution(bundleURL: bundleURL, uti: nil, symbol: symbolName, source: "none", image: nil)
    }

    // Direct UTI fallback (e.g. "com.apple.graphic-icon.accessibility")
    if let img = resolveUTI(targetId) {
        return Resolution(bundleURL: nil, uti: targetId, symbol: nil, source: "direct-uti", image: img)
    }

    return Resolution(bundleURL: nil, uti: nil, symbol: nil, source: "none", image: nil)
}

let res = resolveTarget(rawInput)

if inspectMode {
    print("Target: \(rawInput)")
    print("Bundle: \(res.bundleURL?.path ?? "none")")
    print("Source: \(res.source)")
    print("UTI:    \(res.uti ?? "none")")
    print("Symbol: \(res.symbol ?? "none")")
    exit(res.image != nil ? 0 : 1)
}

if let img = res.image, saveImage(img, to: outputPath) {
    exit(0)
}

exit(1)
