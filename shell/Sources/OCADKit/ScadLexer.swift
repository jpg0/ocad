import Foundation

public enum ScadLexer {
    private static let regex: NSRegularExpression = {
        let pattern = #"(?<comment>//[^\n]*|/\*(?s:.)*?\*/)|(?<string>"(?:[^"\\]|\\.)*")|(?<keyword>\b(?:module|function|if|else|for|let|include|use|each|true|false|undef)\b)|(?<dsl>\b(?:cube|sphere|cylinder|cone|polyhedron|translate|rotate|scale|mirror|multmatrix|resize|union|difference|intersection|intersection_for|hull|minkowski|linear_extrude|rotate_extrude|square|circle|polygon|text|children|echo|assert|import|surface|offset|projection)\b)|(?<number>\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b|\.\d+(?:[eE][+-]?\d+)?)|(?<operator>[-+*/%=<>!?:&|]+)"#
        return try! NSRegularExpression(pattern: pattern)
    }()

    private static let groupOrder: [(name: String, kind: TokenKind)] = [
        ("comment", .comment),
        ("string", .string),
        ("keyword", .keyword),
        ("dsl", .dsl),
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
