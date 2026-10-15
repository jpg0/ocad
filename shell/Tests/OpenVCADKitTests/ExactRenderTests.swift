import XCTest
@testable import OpenVCADKit

final class ExactRenderTests: XCTestCase {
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

    private let sphere = "sphere ~radius:10. ()"

    func testExactRenderIsFinerAtTheSameFidelity() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let preview = try pipeline.render(model: sphere)
        let exact = try pipeline.render(
            model: sphere, tessellationDeg: RenderQuality.exact.tessellationDeg)

        XCTAssertEqual(exact.fidelity, preview.fidelity)
        XCTAssertEqual(exact.degradations, preview.degradations)
        XCTAssertGreaterThan(exact.mesh.triangles.count, preview.mesh.triangles.count)

        let analytic = 4.0 / 3.0 * Double.pi * 1000.0
        XCTAssertLessThan(
            abs(exact.mesh.volume - analytic), abs(preview.mesh.volume - analytic))
        XCTAssertEqual(exact.mesh.volume, analytic, accuracy: analytic * 0.01)
    }

    func testExactRenderKeepsTheShapeOnScreen() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let preview = try pipeline.render(model: sphere)
        let exact = try pipeline.render(
            model: sphere, tessellationDeg: RenderQuality.exact.tessellationDeg)

        let before = try XCTUnwrap(preview.mesh.bounds)
        let after = try XCTUnwrap(exact.mesh.bounds)
        XCTAssertEqual(Double(after.min.x), Double(before.min.x), accuracy: 0.5)
        XCTAssertEqual(Double(after.max.x), Double(before.max.x), accuracy: 0.5)
        XCTAssertEqual(Double(after.min.z), Double(before.min.z), accuracy: 0.5)
        XCTAssertEqual(Double(after.max.z), Double(before.max.z), accuracy: 0.5)
    }

    func testTheReusePathWritesWhatTheRenderPathWrites() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let held = try pipeline.render(
            model: sphere, tessellationDeg: RenderQuality.exact.tessellationDeg)

        let reusedURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-exact-reused-\(UUID().uuidString).stl")
        let freshURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-exact-fresh-\(UUID().uuidString).stl")
        defer {
            try? FileManager.default.removeItem(at: reusedURL)
            try? FileManager.default.removeItem(at: freshURL)
        }

        let reused = try pipeline.exportSTL(mesh: held.mesh, to: reusedURL)
        let fresh = try pipeline.exportSTL(source: sphere, language: .openvcad, to: freshURL)

        XCTAssertEqual(reused.triangles.count, fresh.triangles.count)
        XCTAssertEqual(reused.volume, fresh.volume, accuracy: 1e-6)

        let reusedBytes = try Data(contentsOf: reusedURL)
        let freshBytes = try Data(contentsOf: freshURL)
        XCTAssertEqual(reusedBytes, freshBytes)
        XCTAssertEqual(reusedBytes, held.mesh.binarySTL())
    }

    func testReuseAndRenderAgreeOnAModelWithCurvedPrimitives() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let model = """
        cube ~size:(v 20. 20. 20.) ()
        -- cylinder ~radius:5. ~height:40. ()
        """

        let held = try pipeline.render(
            model: model, tessellationDeg: RenderQuality.exact.tessellationDeg)

        let reusedURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-exact-reused-\(UUID().uuidString).stl")
        let freshURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-exact-fresh-\(UUID().uuidString).stl")
        defer {
            try? FileManager.default.removeItem(at: reusedURL)
            try? FileManager.default.removeItem(at: freshURL)
        }

        try pipeline.exportSTL(mesh: held.mesh, to: reusedURL)
        try pipeline.exportSTL(source: model, language: .openvcad, to: freshURL)

        let reusedBytes = try Data(contentsOf: reusedURL)
        let freshBytes = try Data(contentsOf: freshURL)
        XCTAssertEqual(reusedBytes, freshBytes)
    }

    func testAnOpenSCADDocumentCanBeExactRendered() throws {
        let root = repoRoot()
        let scad = root.appendingPathComponent("target/debug/scad-import")
        try XCTSkipUnless(
            FileManager.default.fileExists(atPath: scad.path),
            "scad-import not built; run `cargo build -p scad-import` first")
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let source = "sphere(r = 10);"
        let preview = try pipeline.render(source: source, language: .openscad)
        let exact = try pipeline.render(
            source: source, language: .openscad,
            tessellationDeg: RenderQuality.exact.tessellationDeg)

        XCTAssertEqual(exact.fidelity, preview.fidelity)
        XCTAssertGreaterThan(exact.mesh.triangles.count, preview.mesh.triangles.count)
    }
}
