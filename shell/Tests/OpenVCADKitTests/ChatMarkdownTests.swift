import XCTest
@testable import OpenVCADKit

final class ChatMarkdownTests: XCTestCase {
    func testInlineMarkupBecomesStylesAndTheMarkersGo() {
        XCTAssertEqual(ChatMarkdown.spans("a **bold** *it* `code` ~~gone~~"), [
            ChatSpan("a "),
            ChatSpan("bold", style: .bold),
            ChatSpan(" "),
            ChatSpan("it", style: .italic),
            ChatSpan(" "),
            ChatSpan("code", style: .code),
            ChatSpan(" "),
            ChatSpan("gone", style: .strikethrough),
        ])
    }

    func testLinksKeepTheirTextAndURL() {
        XCTAssertEqual(ChatMarkdown.spans("see [docs](https://example.com/x)"), [
            ChatSpan("see "),
            ChatSpan("docs", link: URL(string: "https://example.com/x")),
        ])
    }

    func testLineBreaksListsAndHeadingsAreKeptAsWritten() {
        let text = "# Title\n- one\n- **two**\n\nend"
        XCTAssertEqual(ChatMarkdown.spans(text).map(\.text).joined(), "# Title\n- one\n- two\n\nend")
    }

    func testFencedCodeIsKeptVerbatimWithoutItsFences() {
        XCTAssertEqual(ChatMarkdown.spans("Here:\n```ocaml\nlet x = 1 *. 2.\nlet y = **z**\n```\ndone"), [
            ChatSpan("Here:\n"),
            ChatSpan("let x = 1 *. 2.\nlet y = **z**\n", style: .codeBlock),
            ChatSpan("done"),
        ])
    }

    func testAnUnclosedFenceStillShowsItsCode() {
        XCTAssertEqual(ChatMarkdown.spans("```\ncube ()"), [ChatSpan("cube ()", style: .codeBlock)])
    }
}
