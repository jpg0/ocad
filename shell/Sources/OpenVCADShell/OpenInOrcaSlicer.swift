import AppKit
import OpenVCADKit

enum OrcaSlicerError: LocalizedError {
    case applicationNotFound

    var errorDescription: String? {
        switch self {
        case .applicationNotFound:
            return "OrcaSlicer.app was not found. Install OrcaSlicer in /Applications to open designs in it."
        }
    }
}

enum OrcaSlicerCommand {
    static let title = "Open in OrcaSlicer"
    static let bundleIdentifier = "com.orcaslicer.OrcaSlicer"

    static func menuItem(target: AnyObject, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: "")
        item.target = target
        return item
    }

    static func isEnabled(mesh: Mesh?) -> Bool {
        mesh.map { !$0.triangles.isEmpty } ?? false
    }

    static func findApplicationURL() -> URL? {
        if let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleIdentifier) {
            return url
        }
        let fm = FileManager.default
        let candidates = [
            URL(fileURLWithPath: "/Applications/OrcaSlicer.app"),
            fm.homeDirectoryForCurrentUser.appendingPathComponent("Applications/OrcaSlicer.app"),
        ]
        return candidates.first { fm.fileExists(atPath: $0.path) }
    }

    static func temporarySTLURL(
        documentName: String,
        root: URL = FileManager.default.temporaryDirectory
    ) -> URL {
        let base = (documentName as NSString).deletingPathExtension
        let safeBase = base.replacingOccurrences(of: "/", with: "-")
        let stem = safeBase.isEmpty ? "model" : safeBase
        let fileName = (stem as NSString).appendingPathExtension("stl") ?? "model.stl"
        return root
            .appendingPathComponent("openvcad-orcaslicer", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
            .appendingPathComponent(fileName)
    }

    static func run(
        documentName: String,
        source: String,
        language: DocumentLanguage,
        heldMesh: Mesh?,
        pipeline: Pipeline,
        queue: DispatchQueue,
        status: @escaping (String, NSColor) -> Void,
        failure: @escaping (Error) -> Void
    ) {
        guard let appURL = findApplicationURL() else {
            failure(OrcaSlicerError.applicationNotFound)
            return
        }
        let stlURL = temporarySTLURL(documentName: documentName)
        status("exporting STL for OrcaSlicer…", .secondaryLabelColor)
        queue.async {
            do {
                try FileManager.default.createDirectory(
                    at: stlURL.deletingLastPathComponent(),
                    withIntermediateDirectories: true)
                if let heldMesh {
                    try pipeline.exportSTL(mesh: heldMesh, to: stlURL)
                } else {
                    try pipeline.exportSTL(source: source, language: language, to: stlURL)
                }
                DispatchQueue.main.async {
                    NSWorkspace.shared.open(
                        [stlURL],
                        withApplicationAt: appURL,
                        configuration: NSWorkspace.OpenConfiguration()
                    ) { _, error in
                        DispatchQueue.main.async {
                            if let error {
                                failure(error)
                            } else {
                                status("opened \(stlURL.lastPathComponent) in OrcaSlicer", .secondaryLabelColor)
                            }
                        }
                    }
                }
            } catch {
                DispatchQueue.main.async { failure(error) }
            }
        }
    }
}
