import XCTest
@testable import OpenVCADKit

final class ScadLexerTests: XCTestCase {
    private func kinds(_ text: String) -> [(String, TokenKind)] {
        let ns = text as NSString
        return ScadLexer.tokens(in: text).map { (ns.substring(with: $0.range), $0.kind) }
    }

    func testClassifiesKeywordsModulesAndNumbers() {
        let tokens = kinds("difference() { cube(20); }")
        let first = { (word: String) in tokens.first { $0.0 == word }?.1 }
        XCTAssertEqual(first("difference"), .dsl)
        XCTAssertEqual(first("cube"), .dsl)
        XCTAssertEqual(first("20"), .number)
        XCTAssertEqual(first("20"), .number)
        XCTAssertEqual(kinds("module peg() {}").first { $0.0 == "module" }?.1, .keyword)
        XCTAssertEqual(kinds("if (x) cylinder();").first { $0.0 == "if" }?.1, .keyword)
    }

    func testBothCommentStylesShadowTheirContents() {
        let line = kinds("cube(20); // cube 123")
        XCTAssertEqual(line.first { $0.0.contains("//") }?.1, .comment)
        XCTAssertFalse(line.contains { $0.0 == "123" }, "nothing inside a line comment is separately classified")

        let block = kinds("/* cube 123 */ sphere(2);")
        XCTAssertEqual(block.first { $0.0.hasPrefix("/*") }?.1, .comment)
        XCTAssertFalse(block.contains { $0.0 == "123" })
    }

    func testStringsAreOneToken() {
        let tokens = kinds(#"text("cube 123");"#)
        XCTAssertEqual(tokens.first { $0.1 == .string }?.0, "\"cube 123\"")
        XCTAssertFalse(tokens.contains { $0.0 == "cube" })
    }

    func testOperators() {
        let tokens = kinds("x = a >= b ? c : d;")
        XCTAssertTrue(tokens.contains { $0.0 == "=" && $0.1 == .operator })
        XCTAssertTrue(tokens.contains { $0.0 == ">=" && $0.1 == .operator })
        XCTAssertTrue(tokens.contains { $0.0 == "?" && $0.1 == .operator })
    }

    func testFloats() {
        XCTAssertTrue(kinds("cylinder(r = 5.5);").contains { $0.0 == "5.5" && $0.1 == .number })
        XCTAssertTrue(kinds("x = .5;").contains { $0.0 == ".5" && $0.1 == .number })
    }
}
