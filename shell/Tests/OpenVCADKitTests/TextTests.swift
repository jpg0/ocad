import XCTest

@testable import OpenVCADKit

final class TextTests: XCTestCase {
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
        let pipeline = try Pipeline(
            engineBinary: engine, libDirectory: lib, kernelBinary: kernel, scadBinary: scad)
        let available = try XCTUnwrap(pipeline.kernelBackends())
        guard available.backends.contains("occt") else {
            pipeline.close()
            throw XCTSkip("kernel-host is not built with the occt backend")
        }
        pipeline.kernelBackend = "occt"
        return pipeline
    }

    private func ink(
        _ model: String, _ pipeline: Pipeline
    ) throws -> (min: Mesh.Vertex, max: Mesh.Vertex) {
        let render = try pipeline.render(model: model)
        XCTAssertEqual(render.backend, "occt")
        let box = try XCTUnwrap(render.mesh.bounds)
        return (box.min, box.max)
    }

    func testCentredTextSitsOnTheOrigin() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let (lo, hi) = try ink("text ~text:\"A\" ~size:10. ()", pipeline)
        XCTAssertEqual(Double(lo.x + hi.x) / 2, 0, accuracy: 0.02)
        XCTAssertEqual(Double(lo.y + hi.y) / 2, 0, accuracy: 0.02)
        XCTAssertEqual(Double(hi.x - lo.x), 6.38, accuracy: 0.05)
        XCTAssertEqual(Double(hi.y - lo.y), 7.17, accuracy: 0.05)
        XCTAssertEqual(Double(lo.z), 0, accuracy: 0.001)
        XCTAssertEqual(Double(hi.z), 0, accuracy: 0.001)
    }

    func testAnchoredTextPutsTheInkCornerOnTheOrigin() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let (lo, hi) = try ink(
            "text ~text:\"A\" ~size:10. ~anchor:(v (-1.) (-1.) 0.) ()", pipeline)
        XCTAssertEqual(Double(lo.x), 0, accuracy: 0.02)
        XCTAssertEqual(Double(lo.y), 0, accuracy: 0.02)
        XCTAssertEqual(Double(hi.x), 6.38, accuracy: 0.05)
        XCTAssertEqual(Double(hi.y), 7.17, accuracy: 0.05)
    }

    func testTwoGlyphsAndASpaceLandAnAdvanceApart() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let (one_lo, one_hi) = try ink("text ~text:\"A\" ~size:10. ()", pipeline)
        let (two_lo, two_hi) = try ink("text ~text:\"A A\" ~size:10. ()", pipeline)
        let further = Double(two_hi.x - two_lo.x) - Double(one_hi.x - one_lo.x)
        XCTAssertEqual(further, 8.99, accuracy: 0.05)
        XCTAssertEqual(Double(two_lo.x + two_hi.x) / 2, 0, accuracy: 0.02)
    }

    func testExtrudedTextStandsItsHeightOnTheOrigin() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let (lo, hi) = try ink("text3d ~text:\"A\" ~size:10. ~height:3. ()", pipeline)
        XCTAssertEqual(Double(lo.z), 0, accuracy: 0.001)
        XCTAssertEqual(Double(hi.z), 3, accuracy: 0.001)
        XCTAssertEqual(Double(hi.x - lo.x), 6.38, accuracy: 0.05)
        XCTAssertEqual(Double(lo.x + hi.x) / 2, 0, accuracy: 0.02)
    }

    func testAKernedPairStaysThisCloseToTheUnkernedTable() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        for pair in ["AV", "To", "Ty", "WA", "Ta", "F.", "V.", "LT", "ry"] {
            let (lo, hi) = try ink("text ~text:\"\(pair)\" ~size:10. ()", pipeline)
            let off = Double(lo.x + hi.x) / 2
            XCTAssertEqual(off, 0, accuracy: 0.0001, "\(pair) is off centre by \(off)")
        }
    }
}
