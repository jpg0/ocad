import AppKit
import OpenVCADKit

/// Applies the Kit's lexical tokens to an NSTextStorage as colours. Kept in the
/// app (not the Kit) so the Kit stays free of AppKit.
enum SyntaxHighlighting {
    static let font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)

    static func baseAttributes() -> [NSAttributedString.Key: Any] {
        [.font: font, .foregroundColor: NSColor.labelColor]
    }

    private static func color(for kind: OCamlTokenKind) -> NSColor {
        switch kind {
        case .comment: return .systemGreen
        case .string: return .systemRed
        case .keyword: return .systemPurple
        case .dsl: return .systemBlue
        case .type: return .systemTeal
        case .number: return .systemOrange
        case .operator: return .systemPink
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
