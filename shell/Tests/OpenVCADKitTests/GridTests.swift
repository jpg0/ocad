import XCTest
@testable import OpenVCADKit

final class GridTests: XCTestCase {
    func testRecommendationCoversTheModelAndBoundsLineCount() {
        for size in [Float(1), 20, 200, 5000, 50000] {
            let h = size / 2
            let mesh = Mesh(
                vertices: [
                    Mesh.Vertex(x: -h, y: -h, z: 0), Mesh.Vertex(x: h, y: h, z: size),
                ], triangles: [])
            let rec = Grid.recommend(for: mesh)
            XCTAssertGreaterThanOrEqual(
                rec.extent, h, "size \(size): grid does not reach the model")
            XCTAssertLessThanOrEqual(
                rec.linesPerSide, 40, "size \(size): too many lines (\(rec.linesPerSide))")
            XCTAssertGreaterThan(rec.step, 0)
        }
    }

    func testDefaultWithoutAMesh() {
        let rec = Grid.recommend(for: nil)
        XCTAssertEqual(rec.step, 10)
        XCTAssertGreaterThanOrEqual(rec.extent, 50)
    }
}
