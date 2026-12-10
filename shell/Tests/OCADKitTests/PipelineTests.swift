import XCTest
@testable import OCADKit

final class PipelineTests: XCTestCase {
    private func repoRoot() -> URL {
        URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .deletingLastPathComponent()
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

    func testSelectsEachAvailableBackendAtRuntime() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let available = try XCTUnwrap(pipeline.kernelBackends())
        XCTAssertTrue(available.backends.contains(available.defaultBackend))
        if available.backends.contains("occt") {
            XCTAssertEqual(available.defaultBackend, "occt")
        } else {
            XCTAssertEqual(available.defaultBackend, "vcad")
        }

        for backend in available.backends {
            pipeline.kernelBackend = backend
            let render = try pipeline.render(model: model)
            XCTAssertEqual(render.backend, backend)
            XCTAssertEqual(render.fidelity, "analytic", "unexpected degradation: \(render.degradations)")
            XCTAssertFalse(render.mesh.triangles.isEmpty)
            let expected = 8000.0 - Double.pi * 25.0 * 20.0
            XCTAssertEqual(render.mesh.volume, expected, accuracy: expected * 0.02)
        }
    }

    func testRendersCubeMinusCylinderAnalytically() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let render = try pipeline.render(model: model)

        XCTAssertFalse(render.mesh.triangles.isEmpty)
        XCTAssertEqual(render.fidelity, "analytic", "unexpected degradation: \(render.degradations)")
        XCTAssertTrue(render.degradations.isEmpty)

        let expected = 8000.0 - Double.pi * 25.0 * 20.0
        XCTAssertEqual(render.mesh.volume, expected, accuracy: expected * 0.01)

        let bounds = try XCTUnwrap(render.mesh.bounds)
        XCTAssertEqual(Double(bounds.min.z), -10, accuracy: 1e-3)
        XCTAssertEqual(Double(bounds.max.z), 10, accuracy: 1e-3)
    }

    func testPreviewMeshExportsToSTL() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let render = try pipeline.render(model: model)
        let exported = try Mesh(binarySTL: render.mesh.binarySTL())

        XCTAssertEqual(exported.triangles.count, render.mesh.triangles.count)
        XCTAssertEqual(exported.volume, render.mesh.volume, accuracy: 1e-6)
    }

    func testExportSTLWritesAFinerMeshThanThePreview() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let sphere = "sphere ~radius:10. ()"
        let preview = try pipeline.render(model: sphere)

        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("ocad-export-\(UUID().uuidString).stl")
        defer { try? FileManager.default.removeItem(at: url) }

        let written = try pipeline.exportSTL(model: sphere, to: url)
        let readBack = try Mesh(binarySTL: Data(contentsOf: url))
        XCTAssertEqual(readBack.triangles.count, written.triangles.count)
        XCTAssertEqual(readBack.volume, written.volume, accuracy: 1e-6)

        XCTAssertGreaterThan(written.triangles.count, preview.mesh.triangles.count)
        let analytic = 4.0 / 3.0 * Double.pi * 1000.0
        XCTAssertLessThanOrEqual(
            abs(written.volume - analytic), abs(preview.mesh.volume - analytic) + 1)
        XCTAssertEqual(written.volume, analytic, accuracy: analytic * 0.01)
    }

    func testExportSTEPWritesAValidSTEPFile() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("ocad-export-\(UUID().uuidString).step")
        defer { try? FileManager.default.removeItem(at: url) }

        let summary = try pipeline.exportSTEP(model: model, to: url)
        XCTAssertEqual(summary.fidelity, "analytic")
        let contents = try String(contentsOf: url, encoding: .utf8)
        XCTAssertTrue(contents.contains("ISO-10303-21"))
    }

    func testWarmEngineReusesAcrossEdits() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        for _ in 0..<5 {
            let render = try pipeline.render(model: "sphere ~radius:3. ()")
            XCTAssertFalse(render.mesh.triangles.isEmpty)
        }
    }

    func testInvalidModelSurfacesADiagnostic() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        XCTAssertThrowsError(try pipeline.render(model: "cube ~size:(v 0. 1. 1.) ()")) { error in
            guard case OCADError.model(let phase, _) = error else {
                return XCTFail("expected a model diagnostic, got \(error)")
            }
            XCTAssertEqual(phase, "eval")
        }
    }

    func testSyntaxErrorIsAParseDiagnostic() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        XCTAssertThrowsError(try pipeline.render(model: "let x =")) { error in
            guard case OCADError.model(let phase, _) = error else {
                return XCTFail("expected a model diagnostic, got \(error)")
            }
            XCTAssertEqual(phase, "parse")
        }
    }

    func testRunawayModelTimesOut() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let runaway = "let rec g (u:unit) : shape = g u in g ()"
        XCTAssertThrowsError(try pipeline.render(model: runaway, deadlineMS: 600)) { error in
            guard case OCADError.model(let phase, _) = error else {
                return XCTFail("expected a timeout diagnostic, got \(error)")
            }
            XCTAssertEqual(phase, "timeout")
        }
    }

    func testRenderCarriesDiagnosticsDirectly() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let render = try pipeline.render(
            source: "echo(\"hello\"); cube(1);", language: .openscad)
        XCTAssertFalse(render.diagnostics.isEmpty)
        XCTAssertEqual(render.diagnostics.first?.event?.message, "hello")
    }
}
