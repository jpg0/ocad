import XCTest
@testable import OpenVCADKit

/// Headless end-to-end tests of the Shell's client: they drive the real warm
/// Engine pool and the real Kernel, so they prove the Shell's side of the
/// pipeline, not just its types. Skipped if those binaries are not built.
final class PipelineTests: XCTestCase {
    private func repoRoot() -> URL {
        // .../shell/Tests/OpenVCADKitTests/PipelineTests.swift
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
        try XCTSkipUnless(
            FileManager.default.fileExists(atPath: engine.path)
                && FileManager.default.fileExists(atPath: kernel.path),
            "Engine/Kernel not built; run `dune build` and `cargo build` first")
        return try Pipeline(engineBinary: engine, libDirectory: lib, kernelBinary: kernel)
    }

    /// Cube minus cylinder: the same fixture as the DSL and Kernel tests.
    /// Primitives are centred (ADR-0006), so no placement is needed.
    private let model = """
    cube ~size:(v 20. 20. 20.) ()
    -- cylinder ~radius:5. ~height:40. ()
    """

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

    /// The Mesh the Shell previews must export to STL unchanged: the writer is
    /// what the toolbar button hands to the filesystem, and a slicer reads it
    /// directly. Round-tripping through the reader proves both halves agree.
    func testPreviewMeshExportsToSTL() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let render = try pipeline.render(model: model)
        let exported = try Mesh(binarySTL: render.mesh.binarySTL())

        XCTAssertEqual(exported.triangles.count, render.mesh.triangles.count)
        XCTAssertEqual(exported.volume, render.mesh.volume, accuracy: 1e-6)
    }

    /// `Pipeline.exportSTL` — the Shell's one export entry point — writes a
    /// valid binary STL at *export* quality: finer than the preview, and closer
    /// to the exact volume. This drives the real Engine, Kernel and filesystem.
    func testExportSTLWritesAFinerMeshThanThePreview() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let sphere = "sphere ~radius:10. ()"
        let preview = try pipeline.render(model: sphere)

        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-export-\(UUID().uuidString).stl")
        defer { try? FileManager.default.removeItem(at: url) }

        let written = try pipeline.exportSTL(model: sphere, to: url)
        let readBack = try Mesh(binarySTL: Data(contentsOf: url))
        XCTAssertEqual(readBack.triangles.count, written.triangles.count)
        XCTAssertEqual(readBack.volume, written.volume, accuracy: 1e-6)

        // Export really is the finer tolerance, not the preview.
        XCTAssertGreaterThan(written.triangles.count, preview.mesh.triangles.count)
        let analytic = 4.0 / 3.0 * Double.pi * 1000.0  // (4/3)·π·r³, r = 10
        XCTAssertLessThanOrEqual(
            abs(written.volume - analytic), abs(preview.mesh.volume - analytic) + 1)
        XCTAssertEqual(written.volume, analytic, accuracy: analytic * 0.01)
    }

    func testWarmEngineReusesAcrossEdits() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        // Several edits on one warm pool, each a fresh Model.
        for _ in 0..<5 {
            let render = try pipeline.render(model: "sphere ~radius:3. ()")
            XCTAssertFalse(render.mesh.triangles.isEmpty)
        }
    }

    func testInvalidModelSurfacesADiagnostic() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        XCTAssertThrowsError(try pipeline.render(model: "cube ~size:(v 0. 1. 1.) ()")) { error in
            guard case OpenVCADError.model(let phase, _) = error else {
                return XCTFail("expected a model diagnostic, got \(error)")
            }
            XCTAssertEqual(phase, "eval")
        }
    }

    func testSyntaxErrorIsAParseDiagnostic() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        XCTAssertThrowsError(try pipeline.render(model: "let x =")) { error in
            guard case OpenVCADError.model(let phase, _) = error else {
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
            guard case OpenVCADError.model(let phase, _) = error else {
                return XCTFail("expected a timeout diagnostic, got \(error)")
            }
            XCTAssertEqual(phase, "timeout")
        }
    }
}
