import Foundation

public enum TokenKind: Equatable {
    case comment
    case string
    case keyword
    case dsl
    case type
    case number
    case `operator`
}

public struct Token: Equatable {
    public let range: NSRange
    public let kind: TokenKind

    public init(range: NSRange, kind: TokenKind) {
        self.range = range
        self.kind = kind
    }
}

public typealias OCamlTokenKind = TokenKind
public typealias OCamlToken = Token

public enum OCamlLexer {
    private static let dslWords = [
        "cube", "sphere", "cylinder", "cone", "torus",
        "union", "difference", "intersection", "intersect",
        "translate", "rotate", "scale", "mirror", "attach",
        "v", "dir", "vadd", "vscale", "dot", "cross", "norm",
        "top", "bottom", "left", "right", "front", "back", "center",
        "to_request",
    ]

    private static let keywords = [
        "let", "in", "rec", "and", "fun", "if", "then", "else",
        "match", "with", "type", "module", "open", "when", "of",
        "begin", "end", "for", "to", "do", "done", "while", "mutable",
        "true", "false",
    ]

    private static let regex: NSRegularExpression = {
        let pattern = #"(?<comment>\(\*(?s:.)*?\*\))|(?<string>"(?:[^"\\]|\\.)*")|(?<keyword>\b(?:let|in|rec|and|fun|if|then|else|match|with|type|module|open|when|of|begin|end|for|to|do|done|while|mutable|true|false)\b)|(?<dsl>\b(?:cube|sphere|cylinder|cone|torus|union|difference|intersection|intersect|translate|rotate|scale|mirror|attach|v|dir|vadd|vscale|dot|cross|norm|top|bottom|left|right|front|back|center|to_request)\b)|(?<type>\b[A-Z][A-Za-z0-9_]*\b)|(?<number>\b\d+(?:\.\d+)?\b)|(?<operator>~[a-z_]+|->|\|>|--|\+\+)"#
        return try! NSRegularExpression(pattern: pattern)
    }()

    private static let groupOrder: [(name: String, kind: TokenKind)] = [
        ("comment", .comment),
        ("string", .string),
        ("keyword", .keyword),
        ("dsl", .dsl),
        ("type", .type),
        ("number", .number),
        ("operator", .operator),
    ]

    public static func tokens(in text: String) -> [Token] {
        let full = NSRange(location: 0, length: (text as NSString).length)
        return regex.matches(in: text, options: [], range: full).compactMap { match in
            for (name, kind) in groupOrder {
                let range = match.range(withName: name)
                if range.location != NSNotFound {
                    return Token(range: range, kind: kind)
                }
            }
            return nil
        }
    }
}
