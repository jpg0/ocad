import XCTest
@testable import OpenVCADKit

final class CameraFramingTests: XCTestCase {
    private func cube(_ size: Float) -> Mesh {
        let h = size / 2
        var vertices: [Mesh.Vertex] = []
        for x in [-h, h] {
            for y in [-h, h] {
                for z in [-h, h] { vertices.append(Mesh.Vertex(x: x, y: y, z: z)) }
            }
        }
        return Mesh(vertices: vertices, triangles: [])
    }

    func testFramingShowsTheEntireMeshForVariousSizes() {
        for size in [Float(0.5), 2, 20, 200, 5000] {
            let mesh = cube(size)
            let framing = try? XCTUnwrap(CameraFraming.suggest(for: mesh))
            guard let framing else { return XCTFail("no framing for size \(size)") }
            XCTAssertTrue(
                CameraFraming.showsEntirely(framing, mesh),
                "size \(size): framing clips the mesh (zNear \(framing.zNear), zFar \(framing.zFar))")
        }
    }

    func testFarPlaneExceedsDefaultOf100ForALargeModel() {
        let framing = try? XCTUnwrap(CameraFraming.suggest(for: cube(20)))
        guard let framing else { return XCTFail("no framing") }
        XCTAssertGreaterThan(framing.zFar, 100)
    }

    func testEmptyMeshHasNoFraming() {
        XCTAssertNil(CameraFraming.suggest(for: Mesh(vertices: [], triangles: [])))
    }
}
