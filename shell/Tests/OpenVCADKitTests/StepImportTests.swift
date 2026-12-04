import XCTest
@testable import OpenVCADKit

final class StepImportTests: XCTestCase {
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

    func testWrapperModelAndSuggestedName() {
        let url = URL(fileURLWithPath: "/tmp/parts/my \"bracket\"\\v1.step")
        XCTAssertEqual(
            StepImport.wrapperModel(for: url),
            "import_step \"/tmp/parts/my \\\"bracket\\\"\\\\v1.step\"\n")
        XCTAssertEqual(StepImport.suggestedDocumentName(for: url), "my \"bracket\"\\v1.ocad")
    }

    func testPipelineReportsMissingStepFile() throws {
        let pipeline = try makePipeline()
        let missing = URL(fileURLWithPath: "/tmp/openvcad-nonexistent-\(UUID().uuidString).step")
        let source = StepImport.wrapperModel(for: missing)
        XCTAssertThrowsError(try pipeline.render(model: source)) { error in
            XCTAssertTrue(
                "\(error)".contains("does not exist"),
                "unexpected error: \(error)")
        }
    }
}
