import AppKit
import OpenVCADKit
import UniformTypeIdentifiers

enum ThreeMFExportCommand {
    static let title = "Export 3MF…"
    static let keyEquivalent = "e"
    static let modifierMask: NSEvent.ModifierFlags = [.command, .shift, .option]

    static func menuItem(target: AnyObject, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: keyEquivalent)
        item.keyEquivalentModifierMask = modifierMask
        item.target = target
        return item
    }

    static func isEnabled(mesh: Mesh?) -> Bool {
        mesh.map { !$0.triangles.isEmpty } ?? false
    }

    static func contentType() -> UTType {
        UTType(filenameExtension: "3mf") ?? .data
    }

    static func present(
        on window: NSWindow, documentName: String, source: String, language: DocumentLanguage,
        pipeline: Pipeline, queue: DispatchQueue, status: @escaping (String, NSColor) -> Void,
        failure: @escaping (Error) -> Void, console: ((String) -> Void)? = nil
    ) {
        let panel = NSSavePanel()
        panel.title = "Export 3MF"
        panel.nameFieldStringValue = ((documentName as NSString).deletingPathExtension as NSString).appendingPathExtension("3mf") ?? "model.3mf"
        panel.allowedContentTypes = [contentType()]
        panel.canCreateDirectories = true
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return }
            export(
                to: url, documentName: documentName, source: source, language: language,
                pipeline: pipeline, queue: queue, status: status, failure: failure, console: console)
        }
    }

    private static func export(
        to url: URL, documentName: String, source: String, language: DocumentLanguage,
        pipeline: Pipeline, queue: DispatchQueue, status: @escaping (String, NSColor) -> Void,
        failure: @escaping (Error) -> Void, console: ((String) -> Void)?
    ) {
        status("exporting 3MF…", .secondaryLabelColor)
        queue.async {
            do {
                let export = try pipeline.export3MF(
                    source: source, language: language, title: documentName, to: url)
                DispatchQueue.main.async {
                    let line = "exported \(export.triangles) triangles to \(url.lastPathComponent)"
                    guard !export.degradations.isEmpty else {
                        status(line, .secondaryLabelColor)
                        return
                    }
                    let degraded = line + " — degraded: "
                        + export.degradations.joined(separator: "; ")
                    status(degraded, .systemOrange)
                    console?(degraded)
                }
            } catch {
                DispatchQueue.main.async { failure(error) }
            }
        }
    }
}
