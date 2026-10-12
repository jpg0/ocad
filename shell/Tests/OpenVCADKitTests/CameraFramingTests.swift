import XCTest
@testable import OpenVCADKit

/// Guards the framing bug found by running the Shell: SceneKit's default
/// `zFar` of 100 clipped a model placed ~105 mm from the camera, so the back
/// half vanished as it was rotated. Framing must bracket the whole mesh.
final class CameraFramingTests: XCTestCase {
    /// A cube centred on the origin, as the Kernel would return one.
    private func cube(_ size: Float) -> Mesh {
        let h = size / 2
        var vertices: [Mesh.Vertex] = []
        for x in [-h, h] {
            for y in [-h, h] {
                for z in [-h, h] { vertices.append(Mesh.Vertex(x: x, y: y, z: z)) }
            }
        }
        // Only the vertices matter for framing/bounds.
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
        // The original bug: a 20-cube sits ~105 from the fixed camera, past the
        // default zFar of 100.
        let framing = try? XCTUnwrap(CameraFraming.suggest(for: cube(20)))
        guard let framing else { return XCTFail("no framing") }
        XCTAssertGreaterThan(framing.zFar, 100)
    }

    func testEmptyMeshHasNoFraming() {
        XCTAssertNil(CameraFraming.suggest(for: Mesh(vertices: [], triangles: [])))
    }
}
