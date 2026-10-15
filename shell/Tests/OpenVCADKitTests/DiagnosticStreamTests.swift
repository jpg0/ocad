import XCTest
@testable import OpenVCADKit

final class DiagnosticStreamTests: XCTestCase {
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

    private func echo(_ message: String, line: Int = 1, col: Int = 1) -> String {
        #"{"kind":"echo","phase":null,"line":\#(line),"col":\#(col),"message":"\#(message)"}"#
    }

    func testDecodesOneObjectPerLine() {
        let stream = DiagnosticStream()
        stream.consume(Data("\(echo("one"))\n\(echo("two"))\n".utf8))
        stream.finish()
        XCTAssertEqual(
            stream.items,
            [
                .event(
                    DiagnosticEvent(
                        kind: .echo, position: SourcePosition(line: 1, col: 1), message: "one")),
                .event(
                    DiagnosticEvent(
                        kind: .echo, position: SourcePosition(line: 1, col: 1), message: "two")),
            ])
    }

    func testSplitsAnObjectDeliveredInPieces() {
        let stream = DiagnosticStream()
        let line = Data("\(echo("split"))\n".utf8)
        stream.consume(line.prefix(7))
        stream.consume(line.dropFirst(7))
        stream.finish()
        XCTAssertEqual(
            stream.items,
            [
                .event(
                    DiagnosticEvent(
                        kind: .echo, position: SourcePosition(line: 1, col: 1), message: "split"))
            ])
    }

    func testDropsATruncatedFinalLine() {
        let stream = DiagnosticStream()
        stream.consume(Data("\(echo("complete"))\n{\"kind\":\"ech".utf8))
        stream.finish()
        XCTAssertEqual(
            stream.items,
            [
                .event(
                    DiagnosticEvent(
                        kind: .echo, position: SourcePosition(line: 1, col: 1), message: "complete")
                )
            ])
    }

    func testATruncatedFinalLineIsDroppedWithoutAFinalNewline() {
        let stream = DiagnosticStream()
        stream.consume(Data(#"{"kind":"echo","phase":null,"line":1,"col":1,"message":"half"#.utf8))
        stream.finish()
        XCTAssertTrue(stream.items.isEmpty)
    }

    func testAMalformedLineBecomesAnInfoEntryCarryingTheRawText() {
        let stream = DiagnosticStream()
        stream.consume(Data("not json at all\n".utf8))
        stream.finish()
        XCTAssertEqual(stream.items, [.unreadable("not json at all")])
        let entries = Console.entries(diagnostics: stream.items, documentName: "part.scad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .info)
        XCTAssertEqual(entries[0].source, .frontEnd)
        XCTAssertNil(entries[0].position)
        XCTAssertEqual(entries[0].message, "not json at all")
    }

    func testAJsonObjectWithAnUnknownKindIsUnreadable() {
        let stream = DiagnosticStream()
        stream.consume(Data(#"{"kind":"trace","message":"hello"}"#.utf8 + Data("\n".utf8)))
        stream.finish()
        XCTAssertEqual(
            stream.items, [.unreadable(#"{"kind":"trace","message":"hello"}"#)])
    }

    func testAnAbsentPositionDecodesAsNoPosition() {
        let stream = DiagnosticStream()
        stream.consume(
            Data(#"{"kind":"error","phase":"eval","line":null,"col":null,"message":"boom"}"#.utf8)
                + Data("\n".utf8))
        stream.consume(
            Data(#"{"kind":"error","phase":"eval","line":0,"col":0,"message":"boom"}"#.utf8)
                + Data("\n".utf8))
        stream.finish()
        XCTAssertEqual(
            stream.items,
            [
                .event(DiagnosticEvent(kind: .error, phase: "eval", message: "boom")),
                .event(DiagnosticEvent(kind: .error, phase: "eval", message: "boom")),
            ])
    }

    func testABlankLineIsNotAnEntry() {
        let stream = DiagnosticStream()
        stream.consume(Data("\n\n\(echo("after"))\n".utf8))
        stream.finish()
        XCTAssertEqual(
            stream.items,
            [
                .event(
                    DiagnosticEvent(
                        kind: .echo, position: SourcePosition(line: 1, col: 1), message: "after"))
            ])
    }

    func testAColumnWithoutALineIsNoPosition() {
        let stream = DiagnosticStream()
        stream.consume(
            Data(#"{"kind":"warning","line":4,"message":"half a position"}"#.utf8)
                + Data("\n".utf8))
        stream.finish()
        XCTAssertEqual(
            stream.items,
            [.event(DiagnosticEvent(kind: .warning, message: "half a position"))])
    }

    func testACapOnTheEntryCountEndsWithTheTruncationEntry() {
        let stream = DiagnosticStream()
        var burst = Data()
        for index in 0..<(Console.entriesPerRenderCap + 500) {
            burst.append(Data("\(echo("line \(index)"))\n".utf8))
        }
        stream.consume(burst)
        stream.finish()
        let items = stream.items
        XCTAssertEqual(items.count, Console.entriesPerRenderCap + 1)
        XCTAssertEqual(items.last, .truncated)
        XCTAssertEqual(
            items.first,
            .event(
                DiagnosticEvent(
                    kind: .echo, position: SourcePosition(line: 1, col: 1), message: "line 0")))

        let entries = Console.entries(diagnostics: items, documentName: "part.scad")
        XCTAssertEqual(entries.count, Console.entriesPerRenderCap + 1)
        XCTAssertEqual(entries.last?.message, Console.truncationMessage)
        XCTAssertEqual(entries.last?.severity, .info)
    }

    func testACapOnTheMessageBytesAlsoTruncates() {
        let stream = DiagnosticStream()
        let long = String(repeating: "x", count: 1024)
        var burst = Data()
        for _ in 0..<400 {
            burst.append(Data("\(echo(long))\n".utf8))
        }
        stream.consume(burst)
        stream.finish()
        let items = stream.items
        XCTAssertEqual(items.last, .truncated)
        let bytes = items.compactMap(\.event).reduce(0) { $0 + $1.message.utf8.count }
        XCTAssertLessThanOrEqual(bytes, Console.messageBytesPerRenderCap)
        XCTAssertGreaterThan(bytes, Console.messageBytesPerRenderCap - 2048)
    }

    func testTheConsoleCapAppliesToABatchItIsGiven() {
        let console = Console()
        let entries = (0..<(Console.entriesPerRenderCap + 3)).map { index in
            ConsoleEntry(
                severity: .info, source: .frontEnd, position: nil, message: "line \(index)",
                documentName: "part.scad", sequence: 0)
        }
        console.append(contentsOf: entries)
        XCTAssertEqual(console.entries.count, Console.entriesPerRenderCap + 1)
        XCTAssertEqual(console.entries.last?.message, Console.truncationMessage)
        XCTAssertEqual(console.entries.last?.source, .frontEnd)
    }

    func testARenderSurvivesMoreThanSixtyFourKilobytesOnStderr() throws {
        let importer = try makeImporter()
        let filler = String(repeating: "x", count: 200)
        var source = ""
        for index in 0..<600 {
            source += "echo(\"\(index)-\(filler)\");\n"
        }
        source += "cube(1);\n"

        let output = try importer.request(source: source)
        XCTAssertTrue(output.text.contains("\"Cube\""), "expected a Geometry tree")
        XCTAssertEqual(output.diagnostics.count, 600)
        XCTAssertEqual(
            output.diagnostics.last?.event?.message, "599-\(filler)",
            "the reader must keep draining after 64 KiB")
        XCTAssertFalse(output.diagnostics.contains(.truncated))
    }

    func testABurstOverTheCapStillRendersAndSaysSo() throws {
        let importer = try makeImporter()
        var source = ""
        for index in 0..<(Console.entriesPerRenderCap + 200) {
            source += "echo(\"line \(index)\");\n"
        }
        source += "cube(1);\n"

        let output = try importer.request(source: source)
        XCTAssertTrue(output.text.contains("\"Cube\""))
        XCTAssertEqual(output.diagnostics.last, .truncated)
        let entries = Console.entries(diagnostics: output.diagnostics, documentName: "part.scad")
        XCTAssertEqual(entries.last?.message, Console.truncationMessage)
    }
}
