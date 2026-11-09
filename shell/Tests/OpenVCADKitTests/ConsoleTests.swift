import XCTest
@testable import OpenVCADKit

final class ConsoleTests: XCTestCase {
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

    private func makePipeline() throws -> Pipeline {
        let root = repoRoot()
        let engine = root.appendingPathComponent("engine/_build/default/bin/serve.bc")
        let lib = root.appendingPathComponent("engine/_build/default/lib")
        let kernel = root.appendingPathComponent("target/debug/kernel-host")
        let scad = root.appendingPathComponent("target/debug/scad-import")
        try XCTSkipUnless(
            FileManager.default.fileExists(atPath: engine.path)
                && FileManager.default.fileExists(atPath: kernel.path),
            "Engine/Kernel not built; run `dune build` and `cargo build` first")
        return try Pipeline(
            engineBinary: engine, libDirectory: lib, kernelBinary: kernel, scadBinary: scad)
    }

    private let model = """
    cube ~size:(v 20. 20. 20.) ()
    -- cylinder ~radius:5. ~height:40. ()
    """

    func testAnEchoBecomesAnInfoEntryWithItsPosition() throws {
        let importer = try makeImporter()
        let output = try importer.request(source: "cube(1);\necho(\"hi\");\n")
        let entries = Console.entries(diagnostics: output.diagnostics, documentName: "part.scad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .info)
        XCTAssertEqual(entries[0].source, .frontEnd)
        XCTAssertEqual(entries[0].message, "hi")
        XCTAssertEqual(entries[0].position, SourcePosition(line: 2, col: 1))
        XCTAssertEqual(entries[0].documentName, "part.scad")
    }

    func testAnImporterWarningBecomesAWarningEntryWithItsPosition() throws {
        let importer = try makeImporter()
        let output = try importer.request(source: "cube(1);\ncylinder(r=10, h=1, $fn=6);\n")
        let entries = Console.entries(diagnostics: output.diagnostics, documentName: "part.scad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .warning)
        XCTAssertEqual(entries[0].source, .frontEnd)
        XCTAssertEqual(entries[0].position, SourcePosition(line: 2, col: 1))
        XCTAssertTrue(entries[0].message.hasPrefix("cylinder()"), entries[0].message)
        XCTAssertFalse(entries[0].message.contains("line 2, column 1"), entries[0].message)
        XCTAssertFalse(entries[0].message.contains("warning:"), entries[0].message)
    }

    func testAFailedImportYieldsExactlyOneErrorEntryWithAPosition() throws {
        let importer = try makeImporter()
        var diagnostics: [DiagnosticItem] = []
        var thrown: Error?
        do {
            _ = try importer.request(source: "cube(1);\nminkowski() { cube(1); cube(1); }\n")
        } catch {
            thrown = error
        }
        let error = try XCTUnwrap(thrown)
        let scad = try XCTUnwrap(error as? ScadImportError)
        diagnostics = scad.diagnostics
        XCTAssertEqual(scad.position, SourcePosition(line: 2, col: 1))
        XCTAssertTrue(scad.message.contains("minkowski"), scad.message)
        XCTAssertTrue("\(error)".contains("minkowski"), "\(error)")

        let entries = Console.entries(
            failure: error, diagnostics: diagnostics, documentName: "part.scad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .error)
        XCTAssertEqual(entries[0].source, .frontEnd)
        XCTAssertEqual(entries[0].position, SourcePosition(line: 2, col: 1))
        XCTAssertTrue(entries[0].message.contains("minkowski"), entries[0].message)
        XCTAssertFalse(entries[0].message.contains("scad-import:"), entries[0].message)
    }

    func testTheErrorTextIsUnchangedByTheDiagnosticsFlag() throws {
        let importer = try makeImporter()
        var thrown: Error?
        do {
            _ = try importer.request(source: "cube(1);\nminkowski() { cube(1); cube(1); }\n")
        } catch {
            thrown = error
        }
        let error = try XCTUnwrap(thrown)

        let process = Process()
        process.executableURL = repoRoot().appendingPathComponent("target/debug/scad-import")
        process.arguments = ["-", "--to", "json"]
        let out = Pipe(), err = Pipe(), input = Pipe()
        process.standardOutput = out
        process.standardError = err
        process.standardInput = input
        try process.run()
        input.fileHandleForWriting.write(Data("cube(1);\nminkowski() { cube(1); cube(1); }\n".utf8))
        try? input.fileHandleForWriting.close()
        let text = String(decoding: err.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        _ = out.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()

        XCTAssertEqual(
            "\(error)", text.trimmingCharacters(in: .whitespacesAndNewlines),
            "the status line must read what the CLI writes without the flag")
    }

    func testEchoesBeforeAFailedImportAreKept() throws {
        let importer = try makeImporter()
        var thrown: Error?
        do {
            _ = try importer.request(source: "echo(\"first\");\nminkowski() { cube(1); cube(1); }\n")
        } catch {
            thrown = error
        }
        let error = try XCTUnwrap(thrown)
        let scad = try XCTUnwrap(error as? ScadImportError)
        let entries = Console.entries(
            failure: error, diagnostics: scad.diagnostics, documentName: "part.scad")
        XCTAssertEqual(entries.count, 2)
        XCTAssertEqual(entries[0].severity, .info)
        XCTAssertEqual(entries[0].message, "first")
        XCTAssertEqual(entries[1].severity, .error)
    }

    func testAnAnalyticModelRenderAppendsNothing() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }
        let render = try pipeline.render(model: model)
        XCTAssertEqual(render.fidelity, "analytic")
        XCTAssertTrue(render.degradations.isEmpty)
        let entries = Console.entries(
            fidelity: render.fidelity, degradations: [], diagnostics: [], documentName: "model.ocad")
        XCTAssertTrue(entries.isEmpty)
    }

    func testADegradedRenderAppendsOneEntryPerDegradation() {
        let degradations = [
            Degradation(kind: "boolean-fallback", message: "the cut was dropped", wrongGeometry: false),
            Degradation(kind: "coarse-sphere", message: "the sphere is coarse", wrongGeometry: false),
        ]
        let entries = Console.entries(
            fidelity: "triangle-soup", degradations: degradations, diagnostics: [],
            documentName: "model.ocad")
        XCTAssertEqual(entries.count, 2)
        XCTAssertEqual(entries.map(\.severity), [.warning, .warning])
        XCTAssertEqual(entries.map(\.source), [.kernel, .kernel])
        XCTAssertEqual(entries.map(\.message), ["the cut was dropped", "the sphere is coarse"])
        XCTAssertTrue(entries.allSatisfy { $0.position == nil })
    }

    func testAWrongGeometryDegradationEscalatesToError() {
        let degradations = [
            Degradation(kind: "boolean-fallback", message: "the cut was dropped", wrongGeometry: false),
            Degradation(kind: "skipped-cut", message: "the cut is wrong", wrongGeometry: true),
        ]
        let entries = Console.entries(
            fidelity: "triangle-soup", degradations: degradations, diagnostics: [],
            documentName: "model.ocad")
        XCTAssertEqual(entries.map(\.severity), [.warning, .error])
    }

    func testANonAnalyticRenderWithNoDegradationNamesTheFidelity() {
        let entries = Console.entries(
            fidelity: "mesh-only", degradations: [], diagnostics: [], documentName: "model.ocad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .warning)
        XCTAssertEqual(entries[0].source, .kernel)
        XCTAssertTrue(entries[0].message.contains("mesh-only"), entries[0].message)
    }

    func testTwoRendersAccumulateAndClearEmpties() throws {
        let importer = try makeImporter()
        let console = Console()
        let first = try importer.request(source: "echo(\"one\");\ncube(1);\n")
        console.append(
            contentsOf: Console.entries(diagnostics: first.diagnostics, documentName: "a.scad"))
        let second = try importer.request(source: "echo(\"two\");\ncube(1);\n")
        console.append(
            contentsOf: Console.entries(diagnostics: second.diagnostics, documentName: "b.scad"))
        XCTAssertEqual(console.entries.map(\.message), ["one", "two"])
        XCTAssertEqual(console.entries.map(\.documentName), ["a.scad", "b.scad"])
        XCTAssertEqual(console.entries.map(\.sequence), [1, 2])
        console.clear()
        XCTAssertTrue(console.isEmpty)
        XCTAssertTrue(console.entries.isEmpty)
    }

    func testTheErrorEntryComesFromTheStreamRatherThanTheWrappedError() throws {
        let importer = try makeImporter()
        var thrown: Error?
        do {
            _ = try importer.request(source: "sphere(2;\n")
        } catch {
            thrown = error
        }
        let error = try XCTUnwrap(thrown)
        let scad = try XCTUnwrap(error as? ScadImportError)
        let wrapped = OpenVCADError.openSCAD(message: scad.description, diagnostics: scad.diagnostics)
        let entries = Console.entries(
            failure: wrapped, diagnostics: wrapped.diagnostics, documentName: "part.scad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .error)
        XCTAssertEqual(entries[0].position, SourcePosition(line: 1, col: 9))
        XCTAssertFalse(entries[0].message.contains("scad-import:"), entries[0].message)
        XCTAssertFalse(entries[0].message.contains("line 1, column 9"), entries[0].message)
    }

    func testAnEngineDiagnosticBecomesAnEngineErrorWithNoPosition() {
        let error = OpenVCADError.model(phase: "eval", message: "invalid argument")
        let entries = Console.entries(failure: error, diagnostics: [], documentName: "model.ocad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .error)
        XCTAssertEqual(entries[0].source, .engine)
        XCTAssertEqual(entries[0].message, "invalid argument")
        XCTAssertNil(entries[0].position)
    }

    func testAKernelFailureIsAnErrorFromTheKernel() {
        let error = KernelError.failed("the mesher refused the solid")
        let entries = Console.entries(failure: error, diagnostics: [], documentName: "model.ocad")
        XCTAssertEqual(entries.count, 1)
        XCTAssertEqual(entries[0].severity, .error)
        XCTAssertEqual(entries[0].source, .kernel)
    }

    func testStartupAndBackendEntries() {
        let startup = Console.entry(startupFailure: "Engine not built at /tmp/serve.bc")
        XCTAssertEqual(startup.severity, .error)
        XCTAssertEqual(startup.source, .shell)
        XCTAssertEqual(startup.message, "Engine not built at /tmp/serve.bc")

        let backend = Console.entry(backendChange: "occt")
        XCTAssertEqual(backend.severity, .info)
        XCTAssertEqual(backend.source, .shell)
        XCTAssertEqual(backend.message, "Kernel backend: OpenCascade")

        let none = Console.entry(backendChange: nil)
        XCTAssertEqual(none.message, "Kernel backend: default")
    }

    func testARowReadsAsTheDocumentTheLocationAndTheMessage() {
        let entry = ConsoleEntry(
            severity: .error, source: .frontEnd, position: SourcePosition(line: 2, col: 1),
            message: "expected `)`", documentName: "part.scad", sequence: 7)
        XCTAssertEqual(entry.location, "line 2, column 1")
        XCTAssertEqual(entry.displayText, "part.scad · line 2, column 1 · expected `)`")

        let session = ConsoleEntry(
            severity: .info, source: .shell, position: nil, message: "Kernel backend: vcad",
            documentName: "", sequence: 8)
        XCTAssertNil(session.location)
        XCTAssertEqual(session.displayText, "Kernel backend: vcad")
    }

    func testADocumentCanHoldSeveralEntriesFromDifferentProducers() throws {
        let importer = try makeImporter()
        let output = try importer.request(source: "echo(\"hi\");\ncube(1);\n")
        let entries = Console.entries(
            fidelity: "triangle-soup",
            degradations: [
                Degradation(kind: "boolean-fallback", message: "dropped", wrongGeometry: true)
            ],
            diagnostics: output.diagnostics, documentName: "part.scad")
        XCTAssertEqual(entries.map(\.severity), [.info, .error])
        XCTAssertEqual(entries.map(\.source), [.frontEnd, .kernel])
    }
}
