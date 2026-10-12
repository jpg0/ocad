import XCTest
@testable import OpenVCADKit

final class OCamlLexerTests: XCTestCase {
    private func kinds(_ text: String) -> [(String, OCamlTokenKind)] {
        let ns = text as NSString
        return OCamlLexer.tokens(in: text).map { (ns.substring(with: $0.range), $0.kind) }
    }

    func testClassifiesKeywordsDslAndNumbers() {
        let tokens = kinds("let x = cube ~size:(v 20. 20. 20.) ()")
        let first = { (word: String) in tokens.first { $0.0 == word }?.1 }
        XCTAssertEqual(first("let"), .keyword)
        XCTAssertEqual(first("cube"), .dsl)
        XCTAssertEqual(first("v"), .dsl)
        XCTAssertEqual(first("20"), .number)
    }

    func testCommentAndStringAreSingleTokensAndShadowTheirContents() {
        let text = #"(* cube 123 *) let s = "cube 123""#
        let tokens = kinds(text)
        XCTAssertEqual(tokens.first?.0, "(* cube 123 *)")
        XCTAssertEqual(tokens.first?.1, .comment)
        XCTAssertEqual(tokens.first { $0.1 == .string }?.0, "\"cube 123\"")

        // Nothing inside the comment/string is separately classified.
        let strayWords = tokens.filter { $0.0 == "cube" || $0.0 == "123" }
        XCTAssertTrue(strayWords.isEmpty)
    }

    func testOperatorsAndAnnotations() {
        XCTAssertTrue(kinds("a -- b").contains { $0.0 == "--" && $0.1 == .operator })
        XCTAssertTrue(kinds("a ++ b").contains { $0.0 == "++" && $0.1 == .operator })
        XCTAssertTrue(kinds("attach ~at:top").contains { $0.0 == "~at" && $0.1 == .operator })
    }

    func testTypesAndFloats() {
        XCTAssertTrue(kinds("Openvcad.shape").contains { $0.0 == "Openvcad" && $0.1 == .type })
        XCTAssertTrue(kinds("v 20.5 3.").contains { $0.0 == "20.5" && $0.1 == .number })
        XCTAssertTrue(kinds("v 20.5 3.").contains { $0.0 == "3" && $0.1 == .number })
    }
}
