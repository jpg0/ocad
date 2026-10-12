import AppKit
import OpenVCADKit

/// A Darcula-style (JetBrains dark) palette.
enum Darcula {
    static let background = NSColor(hex: 0x2B2B2B)
    static let foreground = NSColor(hex: 0xA9B7C6)
    static let caret = NSColor(hex: 0xBBBBBB)
    static let selection = NSColor(hex: 0x214283)
    static let comment = NSColor(hex: 0x808080)
    static let string = NSColor(hex: 0x6A8759)
    static let keyword = NSColor(hex: 0xCC7832)
    static let function = NSColor(hex: 0xFFC66D)
    static let number = NSColor(hex: 0x6897BB)
    static let type = NSColor(hex: 0xA9B7C6)
    static let operation = NSColor(hex: 0xA9B7C6)
}

extension NSColor {
    convenience init(hex: UInt32) {
        self.init(
            srgbRed: CGFloat((hex >> 16) & 0xFF) / 255,
            green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255,
            alpha: 1)
    }
}

/// Applies the Kit's lexical tokens to an NSTextStorage as Darcula colours.
/// Kept in the app (not the Kit) so the Kit stays free of AppKit.
enum SyntaxHighlighting {
    static let font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)

    static func baseAttributes() -> [NSAttributedString.Key: Any] {
        [.font: font, .foregroundColor: Darcula.foreground]
    }

    private static func color(for kind: OCamlTokenKind) -> NSColor {
        switch kind {
        case .comment: return Darcula.comment
        case .string: return Darcula.string
        case .keyword: return Darcula.keyword
        case .dsl: return Darcula.function
        case .type: return Darcula.type
        case .number: return Darcula.number
        case .operator: return Darcula.operation
        }
    }

    /// Re-colour the whole document. Cheap enough for a Model-sized source.
    static func apply(to storage: NSTextStorage) {
        let text = storage.string
        let full = NSRange(location: 0, length: (text as NSString).length)
        storage.beginEditing()
        storage.setAttributes(baseAttributes(), range: full)
        for token in OCamlLexer.tokens(in: text) {
            storage.addAttribute(.foregroundColor, value: color(for: token.kind), range: token.range)
        }
        storage.endEditing()
    }
}
