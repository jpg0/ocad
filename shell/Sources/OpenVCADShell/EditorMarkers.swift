import AppKit
import OpenVCADKit

final class EditorMarkers: NSObject, NSViewToolTipOwner {
    static let lineColor = NSColor(srgbRed: 0.85, green: 0.32, blue: 0.28, alpha: 0.16)
    static let characterColor = NSColor(srgbRed: 0.90, green: 0.32, blue: 0.28, alpha: 0.45)

    private var message: String?

    func apply(_ marker: Marker?, to textView: NSTextView) {
        clear(textView)
        guard let marker, let layout = textView.layoutManager else { return }
        let text = textView.string
        guard let character = marker.position.range(in: text) else { return }
        if let line = marker.position.lineRange(in: text) {
            layout.addTemporaryAttributes(
                [.backgroundColor: EditorMarkers.lineColor], forCharacterRange: line)
        }
        layout.addTemporaryAttributes(
            [.backgroundColor: EditorMarkers.characterColor], forCharacterRange: character)
        message = marker.message
        textView.addToolTip(EditorMarkers.rect(of: character, in: textView), owner: self, userData: nil)
    }

    func clear(_ textView: NSTextView) {
        if let layout = textView.layoutManager {
            let whole = NSRange(location: 0, length: (textView.string as NSString).length)
            layout.removeTemporaryAttribute(.backgroundColor, forCharacterRange: whole)
        }
        textView.removeAllToolTips()
        message = nil
    }

    func view(
        _ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint,
        userData data: UnsafeMutableRawPointer?
    ) -> String {
        message ?? ""
    }

    private static func rect(of range: NSRange, in textView: NSTextView) -> NSRect {
        guard let layout = textView.layoutManager, let container = textView.textContainer else {
            return .zero
        }
        let glyphs = layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
        let box = layout.boundingRect(forGlyphRange: glyphs, in: container)
        return box.offsetBy(dx: textView.textContainerOrigin.x, dy: textView.textContainerOrigin.y)
    }
}
