import XCTest
@testable import OpenVCADKit

final class MarkerTests: XCTestCase {
    private func repoRoot() -> URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
    }

    private func makeImporter() throws -> ScadImporter {
        let binary = repoRoot().appendingPathComponent("target/debug/scad-import")
        try XCTSkipUnless(
            FileManager.default.isExecutableFile(atPath: binary.path),
            "scad-import not built; run `cargo build -p scad-import` first")
        return ScadImporter(binary: binary)
    }

    private func character(_ text: String, _ range: NSRange) -> String {
        (text as NSString).substring(with: range)
    }

    func testTheFirstCharacterOfTheBufferIsLineOneColumnOne() {
        let text = "cube(1);\n"
        let range = SourcePosition(line: 1, col: 1).range(in: text)
        XCTAssertEqual(range, NSRange(location: 0, length: 1))
        XCTAssertEqual(character(text, range!), "c")
    }

    func testATabBeforeThePositionDoesNotShiftIt() {
        let text = "\tcube(1);\n"
        let range = SourcePosition(line: 1, col: 2).range(in: text)
        XCTAssertEqual(character(text, range!), "c")
    }

    func testAMultiByteScalarBeforeThePositionDoesNotShiftIt() {
        let text = "// é\nsphere(2;\n"
        XCTAssertEqual(SourcePosition(line: 2, col: 1).range(in: text), NSRange(location: 5, length: 1))
        XCTAssertEqual(SourcePosition(line: 1, col: 4).range(in: text), NSRange(location: 3, length: 1))

        let astral = "// 🚀\ncube(1);\n"
        let emoji = SourcePosition(line: 1, col: 4).range(in: astral)
        XCTAssertEqual(character(astral, emoji!), "🚀")
        XCTAssertEqual(SourcePosition(line: 2, col: 1).range(in: astral), NSRange(location: 6, length: 1))
    }

    func testAColumnPastTheEndOfTheLineClampsToItsLastCharacter() {
        let text = "cube(1);\nsphere(2;\n"
        let range = SourcePosition(line: 1, col: 99).range(in: text)
        XCTAssertEqual(range, NSRange(location: 7, length: 1))
        XCTAssertEqual(character(text, range!), ";")

        let short = SourcePosition(line: 2, col: 40).range(in: text)
        XCTAssertEqual(character(text, short!), ";")
    }

    func testAColumnPastTheEndOfALineWithNoNewlineClampsToItsLastCharacter() {
        let text = "cube(1);"
        let range = SourcePosition(line: 1, col: 12).range(in: text)
        XCTAssertEqual(character(text, range!), ";")
    }

    func testALineThatDoesNotExistYieldsNoRange() {
        let text = "cube(1);\n"
        XCTAssertNil(SourcePosition(line: 2, col: 1).range(in: text))
        XCTAssertNil(SourcePosition(line: 9, col: 1).range(in: text))
        XCTAssertNil(SourcePosition(line: 9, col: 1).lineRange(in: text))
    }

    func testAnEmptyLineHasNothingToMark() {
        let text = "cube(1);\n\nsphere(2);\n"
        XCTAssertNil(SourcePosition(line: 2, col: 1).range(in: text))
        XCTAssertNil(SourcePosition(line: 2, col: 4).range(in: text))
    }

    func testASentinelPositionYieldsNoRange() {
        let text = "cube(1);\n"
        XCTAssertNil(SourcePosition(line: 0, col: 0).range(in: text))
        XCTAssertNil(SourcePosition(line: 0, col: 5).range(in: text))
        XCTAssertNil(SourcePosition(line: 1, col: 0).range(in: text))
        XCTAssertNil(SourcePosition(line: -3, col: 1).range(in: text))
    }

    func testAnEmptyBufferYieldsNoRange() {
        XCTAssertNil(SourcePosition(line: 1, col: 1).range(in: ""))
        XCTAssertNil(SourcePosition(line: 1, col: 1).lineRange(in: ""))
    }

    func testTheLineRangeCoversTheWholeLineWithoutItsNewline() {
        let text = "cube(1);\nsphere(2;\n"
        let first = SourcePosition(line: 1, col: 3).lineRange(in: text)
        XCTAssertEqual(character(text, first!), "cube(1);")
        let second = SourcePosition(line: 2, col: 3).lineRange(in: text)
        XCTAssertEqual(character(text, second!), "sphere(2;")
    }

    func testTheLineRangeOfTheLastLineWithoutANewlineIsTheWholeLine() {
        let text = "cube(1);\nsphere(2);"
        XCTAssertEqual(character(text, SourcePosition(line: 2, col: 1).lineRange(in: text)!), "sphere(2);")
    }

    func testAFailedRenderMarksThePositionTheFrontEndReported() throws {
        let importer = try makeImporter()
        let markers = ErrorMarkers()
        let console = Console()
        do {
            _ = try importer.request(source: "cube(1);\nminkowski() { cube(1); cube(1); }\n")
            XCTFail("expected the import to fail")
        } catch let error as ScadImportError {
            let entries = Console.entries(
                failure: error, diagnostics: error.diagnostics, documentName: "part.scad")
            console.append(contentsOf: entries)
            markers.record(failure: console.entries)
        }
        let marker = try XCTUnwrap(markers.marker(for: "part.scad"))
        XCTAssertEqual(marker.position, SourcePosition(line: 2, col: 1))
        XCTAssertEqual(marker.severity, .error)
        XCTAssertTrue(marker.message.contains("minkowski"), marker.message)
        XCTAssertNil(markers.marker(for: "other.scad"))
    }

    func testASuccessfulRenderRetiresTheMarkerAndALaterFailureReplacesIt() throws {
        let importer = try makeImporter()
        let markers = ErrorMarkers()

        func render(_ source: String) throws {
            let console = Console()
            do {
                let output = try importer.request(source: source)
                let entries = Console.entries(
                    diagnostics: output.diagnostics, documentName: "part.scad")
                console.append(contentsOf: entries)
                markers.record(success: "part.scad")
            } catch let error as ScadImportError {
                let entries = Console.entries(
                    failure: error, diagnostics: error.diagnostics, documentName: "part.scad")
                console.append(contentsOf: entries)
                markers.record(failure: console.entries)
            }
        }

        try render("cube(1);\nminkowski() { cube(1); cube(1); }\n")
        XCTAssertEqual(markers.marker(for: "part.scad")?.position, SourcePosition(line: 2, col: 1))

        try render("cube(1);\n")
        XCTAssertNil(markers.marker(for: "part.scad"))

        try render("cube(1);\nsphere(2;\n")
        XCTAssertEqual(markers.marker(for: "part.scad")?.position, SourcePosition(line: 2, col: 9))
    }

    func testAFailureWithNoPositionLeavesNoMarker() {
        let markers = ErrorMarkers()
        markers.record(failure: [
            ConsoleEntry(
                severity: .error, source: .engine, position: nil, message: "no position",
                documentName: "model.ocad", sequence: 1)
        ])
        XCTAssertNil(markers.marker(for: "model.ocad"))
        XCTAssertTrue(markers.markers(for: "model.ocad").isEmpty)
    }

    func testWarningsDoNotMarkTheBuffer() {
        let markers = ErrorMarkers()
        markers.record(failure: [
            ConsoleEntry(
                severity: .warning, source: .frontEnd, position: SourcePosition(line: 4, col: 9),
                message: "a deviation", documentName: "part.scad", sequence: 1)
        ])
        XCTAssertTrue(markers.markers(for: "part.scad").isEmpty)
    }

    func testMarkersAreOrderedInSourceOrderAndTheJumpWraps() {
        let markers = ErrorMarkers()
        markers.record(failure: [
            ConsoleEntry(
                severity: .error, source: .frontEnd, position: SourcePosition(line: 9, col: 2),
                message: "later", documentName: "part.scad", sequence: 1),
            ConsoleEntry(
                severity: .error, source: .frontEnd, position: SourcePosition(line: 2, col: 7),
                message: "earlier", documentName: "part.scad", sequence: 2),
            ConsoleEntry(
                severity: .error, source: .frontEnd, position: SourcePosition(line: 2, col: 3),
                message: "first", documentName: "part.scad", sequence: 3),
        ])
        let ordered = markers.markers(for: "part.scad")
        XCTAssertEqual(ordered.map(\.message), ["first", "earlier", "later"])
        XCTAssertEqual(markers.next(after: nil, for: "part.scad")?.message, "first")
        XCTAssertEqual(markers.next(after: ordered[0], for: "part.scad")?.message, "earlier")
        XCTAssertEqual(markers.next(after: ordered[2], for: "part.scad")?.message, "first")
    }

    func testASecondFailedRenderReplacesTheMarkerRatherThanAdding() {
        let markers = ErrorMarkers()
        markers.record(failure: [
            ConsoleEntry(
                severity: .error, source: .frontEnd, position: SourcePosition(line: 3, col: 1),
                message: "first failure", documentName: "part.scad", sequence: 1)
        ])
        markers.record(failure: [
            ConsoleEntry(
                severity: .error, source: .frontEnd, position: SourcePosition(line: 5, col: 1),
                message: "second failure", documentName: "part.scad", sequence: 2)
        ])
        XCTAssertEqual(markers.markers(for: "part.scad").count, 1)
        XCTAssertEqual(markers.marker(for: "part.scad")?.message, "second failure")
    }

    func testClearForgetsEveryDocument() {
        let markers = ErrorMarkers()
        markers.record(failure: [
            ConsoleEntry(
                severity: .error, source: .frontEnd, position: SourcePosition(line: 1, col: 1),
                message: "broken", documentName: "part.scad", sequence: 1)
        ])
        markers.clear()
        XCTAssertNil(markers.marker(for: "part.scad"))
        XCTAssertTrue(markers.documentNames.isEmpty)
    }
}
