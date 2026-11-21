import Foundation

public struct ChatSpan: Equatable {
    public struct Style: OptionSet, Hashable {
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
        public static let bold = Style(rawValue: 1)
        public static let italic = Style(rawValue: 2)
        public static let code = Style(rawValue: 4)
        public static let strikethrough = Style(rawValue: 8)
        public static let codeBlock = Style(rawValue: 16)
    }

    public let text: String
    public let style: Style
    public let link: URL?

    public init(_ text: String, style: Style = [], link: URL? = nil) {
        self.text = text
        self.style = style
        self.link = link
    }
}

public enum ChatMarkdown {
    public static func spans(_ markdown: String) -> [ChatSpan] {
        var spans: [ChatSpan] = []
        var prose: [Substring] = []
        var fence: [Substring]?
        func flushProse() {
            if !prose.isEmpty { spans += inline(prose.joined(separator: "\n") + "\n") }
            prose = []
        }
        for line in markdown.split(separator: "\n", omittingEmptySubsequences: false) {
            let isFence = line.trimmingCharacters(in: .whitespaces).hasPrefix("```")
            if var open = fence {
                if isFence {
                    spans.append(ChatSpan(open.joined(separator: "\n") + "\n", style: .codeBlock))
                    fence = nil
                } else {
                    open.append(line)
                    fence = open
                }
            } else if isFence {
                flushProse()
                fence = []
            } else {
                prose.append(line)
            }
        }
        if let open = fence { spans.append(ChatSpan(open.joined(separator: "\n"), style: .codeBlock)) }
        if !prose.isEmpty { spans += inline(prose.joined(separator: "\n")) }
        return spans
    }

    private static func inline(_ markdown: String) -> [ChatSpan] {
        let options = AttributedString.MarkdownParsingOptions(
            interpretedSyntax: .inlineOnlyPreservingWhitespace, failurePolicy: .returnPartiallyParsedIfPossible)
        guard let parsed = try? AttributedString(markdown: markdown, options: options) else {
            return [ChatSpan(markdown)]
        }
        return parsed.runs.map { run in
            let intent = run.inlinePresentationIntent ?? []
            var style: ChatSpan.Style = []
            if intent.contains(.stronglyEmphasized) { style.insert(.bold) }
            if intent.contains(.emphasized) { style.insert(.italic) }
            if intent.contains(.code) { style.insert(.code) }
            if intent.contains(.strikethrough) { style.insert(.strikethrough) }
            return ChatSpan(String(parsed[run.range].characters), style: style, link: run.link)
        }
    }
}
