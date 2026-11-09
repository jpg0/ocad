import XCTest
@testable import OpenVCADKit

final class ScadImportTests: XCTestCase {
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

    private func write(_ source: String, named name: String) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-scad-\(UUID().uuidString)-\(name)")
        try source.write(to: url, atomically: true, encoding: .utf8)
        return url
    }

    private let scad = """
    difference() {
        translate([-10, -10, -10]) cube(20);
        cylinder(h = 40, r = 5, center = true);
    }
    """
    private var expectedVolume: Double { 8000.0 - Double.pi * 25.0 * 20.0 }

    func testImportsScadAndRendersItAnalytically() throws {
        let importer = try makeImporter()
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let file = try write(scad, named: "cube-minus-cylinder.scad")
        defer { try? FileManager.default.removeItem(at: file) }

        let model = try importer.toModel(scadFile: file)
        XCTAssertTrue(model.contains("cube"), "expected a Model, got:\n\(model)")

        let render = try pipeline.render(model: model)
        XCTAssertEqual(render.fidelity, "analytic", "degradations: \(render.degradations)")
        XCTAssertEqual(render.mesh.volume, expectedVolume, accuracy: expectedVolume * 0.01)
    }

    func testPipelineRendersScadSourceDirectly() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let render = try pipeline.render(source: scad, language: .openscad)
        XCTAssertEqual(render.fidelity, "analytic", "degradations: \(render.degradations)")
        XCTAssertEqual(render.mesh.volume, expectedVolume, accuracy: expectedVolume * 0.01)
    }

    func testConvertsScadSourceToAModel() throws {
        let importer = try makeImporter()
        let model = try importer.toModel(source: scad)
        XCTAssertTrue(model.contains("cube"), "expected a Model, got:\n\(model)")
    }

    func testSourceRequestIsAGeometryTree() throws {
        let importer = try makeImporter()
        let json = try importer.toRequest(source: scad)
        XCTAssertTrue(json.contains("\"Cube\""), "expected a Geometry tree, got:\n\(json)")
        XCTAssertTrue(json.contains("\"tessellation\""), "expected a request, got:\n\(json)")
    }

    func testUnsupportedConstructSurfacesAnAlert() throws {
        let importer = try makeImporter()
        let file = try write("minkowski() { cube(1); cube(1); }", named: "unsupported.scad")
        defer { try? FileManager.default.removeItem(at: file) }

        XCTAssertThrowsError(try importer.toModel(scadFile: file)) { error in
            XCTAssertTrue("\(error)".contains("minkowski"), "got: \(error)")
        }
    }

    func testRendersTwoDimensionalScadWithOpenCascade() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let available = try XCTUnwrap(pipeline.kernelBackends())
        try XCTSkipUnless(
            available.backends.contains("occt"),
            "kernel-host is not built with the occt backend")

        pipeline.kernelBackend = "occt"
        let render = try pipeline.render(
            source: "linear_extrude(height = 5) square([10, 10]);", language: .openscad,
            tessellationDeg: 5)
        XCTAssertEqual(render.backend, "occt")
        XCTAssertFalse(render.mesh.triangles.isEmpty)
        XCTAssertEqual(render.mesh.volume, 500.0, accuracy: 2.0)
    }

    func testScadTextRendersThroughOpenCascadeAtTheFrameItAsksFor() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let available = try XCTUnwrap(pipeline.kernelBackends())
        try XCTSkipUnless(
            available.backends.contains("occt"),
            "kernel-host is not built with the occt backend")

        pipeline.kernelBackend = "occt"
        let render = try pipeline.render(
            source: "linear_extrude(height = 2) text(\"hi\", size = 10);",
            language: .openscad, tessellationDeg: 5)
        XCTAssertEqual(render.backend, "occt")
        XCTAssertFalse(render.mesh.triangles.isEmpty)
        let bounds = try XCTUnwrap(render.mesh.bounds)
        XCTAssertEqual(Double(bounds.min.z), 0, accuracy: 0.001)
        XCTAssertEqual(Double(bounds.max.z), 2, accuracy: 0.001)
        XCTAssertEqual(Double(bounds.min.y), 0, accuracy: 0.05)
        XCTAssertGreaterThanOrEqual(Double(bounds.min.x), 0)
        let em = 10.0 * 100.0 / 72.0
        XCTAssertLessThan(
            Double(bounds.min.x), em / 8,
            "an imported text sits at the pen origin, not centred on it: its left edge is a sidebearing, not half the advance")
        XCTAssertGreaterThan(render.mesh.volume, 0)
    }

    func testDirectRenderSurfacesAnImportDiagnostic() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        XCTAssertThrowsError(
            try pipeline.render(
                source: "minkowski() { cube(1); cube(1); }", language: .openscad)
        ) { error in
            guard case OpenVCADError.openSCAD(let message, let diagnostics) = error else {
                return XCTFail("expected an OpenSCAD diagnostic, got \(error)")
            }
            XCTAssertTrue(message.contains("minkowski"), "got: \(message)")
            XCTAssertFalse(diagnostics.isEmpty)
        }
    }

    func testMissingFileIsReported() throws {
        let importer = try makeImporter()
        let missing = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-scad-missing-\(UUID().uuidString).scad")
        XCTAssertThrowsError(try importer.toModel(scadFile: missing))
    }
}
