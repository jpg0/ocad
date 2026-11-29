import XCTest
@testable import OpenVCADKit

final class RenderStatusTests: XCTestCase {
    private func mesh(triangles: Int) -> Mesh {
        var vertices: [Mesh.Vertex] = []
        var tris: [Mesh.Triangle] = []
        vertices.reserveCapacity(triangles * 3)
        tris.reserveCapacity(triangles)
        for i in 0..<triangles {
            let base = UInt32(vertices.count)
            vertices.append(.init(x: Float(i), y: 0, z: 0))
            vertices.append(.init(x: Float(i) + 1, y: 0, z: 0))
            vertices.append(.init(x: Float(i), y: 1, z: 0))
            tris.append(.init(a: base, b: base + 1, c: base + 2))
        }
        return Mesh(vertices: vertices, triangles: tris)
    }

    private func render(
        triangles: Int = 1, fidelity: String = "analytic", degradations: [String] = [],
        backend: String? = "vcad"
    ) -> Render {
        Render(
            mesh: mesh(triangles: triangles), fidelity: fidelity, degradations: degradations,
            backend: backend)
    }

    func testQualityCarriesThePipelineConstants() {
        XCTAssertEqual(RenderQuality.preview.tessellationDeg, Pipeline.previewTessellationDeg)
        XCTAssertEqual(RenderQuality.exact.tessellationDeg, Pipeline.exportTessellationDeg)
        XCTAssertEqual(RenderQuality.preview.tessellationDeg, 15.0)
        XCTAssertEqual(RenderQuality.exact.tessellationDeg, 2.0)
        XCTAssertEqual(RenderQuality.allCases.map(\.rawValue), ["preview", "exact"])
    }

    func testTessellationPresetsCoverCoarseMediumAndFine() {
        XCTAssertEqual(TessellationPreset.allCases, [.coarse, .medium, .fine])
        XCTAssertEqual(TessellationPreset.allCases.map(\.label), ["20°", "7°", "2°"])
        XCTAssertEqual(TessellationPreset.allCases.map(\.deg), [20.0, 7.0, 2.0])
    }

    func testTheLineNamesTheQualityThatProducedTheMesh() {
        let preview = RenderStatus(render(triangles: 3402), quality: .preview, milliseconds: 12)
        let exact = RenderStatus(render(triangles: 84118), quality: .exact, milliseconds: 61)

        XCTAssertEqual(preview.text, "preview · 12 ms · 3402 triangles · analytic · vcad")
        XCTAssertEqual(exact.text, "exact · 61 ms · 84118 triangles · analytic · vcad")
        XCTAssertEqual(preview.quality, .preview)
        XCTAssertEqual(exact.quality, .exact)
        XCTAssertFalse(preview.isDegraded)
        XCTAssertFalse(exact.isDegraded)
    }

    func testPreviewAndExactLinesDifferOnlyInTheFirstField() {
        let source = render(triangles: 3402)
        let preview = RenderStatus(source, quality: .preview, milliseconds: 12)
        let exact = RenderStatus(source, quality: .exact, milliseconds: 12)

        XCTAssertEqual(preview.text, "preview · 12 ms · 3402 triangles · analytic · vcad")
        XCTAssertEqual(exact.text, "exact · 12 ms · 3402 triangles · analytic · vcad")

        let previewFields = preview.text.components(separatedBy: " · ")
        let exactFields = exact.text.components(separatedBy: " · ")
        XCTAssertEqual(previewFields.count, exactFields.count)
        XCTAssertEqual(Array(previewFields.dropFirst()), Array(exactFields.dropFirst()))
        XCTAssertEqual(previewFields.first, "preview")
        XCTAssertEqual(exactFields.first, "exact")
    }

    func testDegradedRenderNamesItsDegradations() {
        let status = RenderStatus(
            render(fidelity: "triangle_soup", degradations: ["the cut was dropped", "coarse sphere"]),
            quality: .exact, milliseconds: 61)

        XCTAssertEqual(
            status.text,
            "exact · 61 ms · 1 triangles · fidelity triangle_soup · vcad"
                + " · degraded: the cut was dropped; coarse sphere")
        XCTAssertTrue(status.isDegraded)
    }

    func testNotAnalyticWithNoDegradationIsDegraded() {
        let status = RenderStatus(
            render(triangles: 4, fidelity: "mesh_only"), quality: .preview, milliseconds: 9)

        XCTAssertTrue(status.isDegraded)
        XCTAssertEqual(status.text, "preview · 9 ms · 4 triangles · fidelity mesh_only · vcad")
        XCTAssertFalse(status.text.contains("degraded:"))
    }

    func testTheBackendAppearsOnlyWhenTheRenderReportsOne() {
        let bare = RenderStatus(render(backend: nil), quality: .preview, milliseconds: 3)
        XCTAssertEqual(bare.text, "preview · 3 ms · 1 triangles · analytic")

        let occt = RenderStatus(render(backend: "occt"), quality: .exact, milliseconds: 3)
        XCTAssertEqual(occt.text, "exact · 3 ms · 1 triangles · analytic · OpenCascade")
    }

    func testHeldRenderIsAlwaysAnExactStatus() {
        let held = HeldRender(render(triangles: 3402), milliseconds: 61)

        XCTAssertEqual(held.status.quality, .exact)
        XCTAssertEqual(held.status.text, "exact · 61 ms · 3402 triangles · analytic · vcad")
    }

    func testHeldRenderKeepsTheLatencyItOriginallyTook() {
        let held = HeldRender(render(triangles: 3402), milliseconds: 61)

        XCTAssertTrue(held.status.text.hasPrefix("exact · 61 ms · "))
    }

    func testAvailabilityNeedsAMeshAndNoHeldRender() {
        let source = render(triangles: 4)
        let held = HeldRender(source, milliseconds: 61)

        XCTAssertTrue(HeldRender.isAvailable(mesh: source.mesh, held: nil))
        XCTAssertFalse(HeldRender.isAvailable(mesh: nil, held: nil))
        XCTAssertFalse(HeldRender.isAvailable(mesh: source.mesh, held: held))
        XCTAssertFalse(HeldRender.isAvailable(mesh: nil, held: held))
        XCTAssertFalse(
            HeldRender.isAvailable(mesh: Mesh(vertices: [], triangles: []), held: nil))
    }

    func testExportReusesTheHeldMeshOnlyWhenThereIsOne() {
        XCTAssertFalse(HeldRender.reusesHeldMesh(nil))
        XCTAssertTrue(HeldRender.reusesHeldMesh(HeldRender(render(), milliseconds: 1)))
    }

    func testOnlyAnEditAReloadABackendChangeOrACloseClearsTheHeldRender() {
        let clearing = HeldRenderEvent.allCases.filter(\.clearsHeldRender)

        XCTAssertEqual(Set(clearing), [.edit, .reload, .backendChange, .tabClose])
        for event in HeldRenderEvent.allCases where !clearing.contains(event) {
            XCTAssertFalse(event.clearsHeldRender, "\(event) must not clear a held render")
        }
    }
}
