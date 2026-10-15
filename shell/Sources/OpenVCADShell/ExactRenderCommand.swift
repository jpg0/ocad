import AppKit
import OpenVCADKit

enum ExactRenderCommand {
    static let title = "Exact Render"
    static let keyEquivalent = "r"
    static let modifierMask: NSEvent.ModifierFlags = [.command, .shift]

    static func menuItem(target: AnyObject, action: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: keyEquivalent)
        item.keyEquivalentModifierMask = modifierMask
        item.target = target
        return item
    }

    static func isEnabled(mesh: Mesh?, held: HeldRender?) -> Bool {
        HeldRender.isAvailable(mesh: mesh, held: held)
    }

    static func run(
        _ pipeline: Pipeline, source: String, language: DocumentLanguage, on queue: DispatchQueue,
        completion: @escaping (Render, Double) -> Void, failure: @escaping (Error) -> Void
    ) {
        queue.async {
            let started = DispatchTime.now()
            do {
                let render = try pipeline.render(
                    source: source, language: language,
                    tessellationDeg: RenderQuality.exact.tessellationDeg)
                let ms =
                    Double(DispatchTime.now().uptimeNanoseconds - started.uptimeNanoseconds) / 1e6
                DispatchQueue.main.async { completion(render, ms) }
            } catch {
                DispatchQueue.main.async { failure(error) }
            }
        }
    }
}

extension RenderStatus {
    var textColor: NSColor { isDegraded ? .systemOrange : .secondaryLabelColor }
}
