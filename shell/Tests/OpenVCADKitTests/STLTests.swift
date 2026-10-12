import XCTest
@testable import OpenVCADKit

final class STLTests: XCTestCase {
    private func unitCube() -> Mesh {
        let v: [Mesh.Vertex] = [
            .init(x: 0, y: 0, z: 0), .init(x: 1, y: 0, z: 0),
            .init(x: 1, y: 1, z: 0), .init(x: 0, y: 1, z: 0),
            .init(x: 0, y: 0, z: 1), .init(x: 1, y: 0, z: 1),
            .init(x: 1, y: 1, z: 1), .init(x: 0, y: 1, z: 1),
        ]
        let t: [(UInt32, UInt32, UInt32)] = [
            (0, 1, 5), (0, 5, 4),
            (3, 7, 6), (3, 6, 2),
            (0, 4, 7), (0, 7, 3),
            (1, 2, 6), (1, 6, 5),
            (0, 3, 2), (0, 2, 1),
            (4, 5, 6), (4, 6, 7),
        ]
        return Mesh(
            vertices: v,
            triangles: t.map { Mesh.Triangle(a: $0.0, b: $0.1, c: $0.2) })
    }

    private func u32(_ data: Data, at offset: Int) -> UInt32 {
        let raw = data.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: offset, as: UInt32.self) }
        return UInt32(littleEndian: raw)
    }

    private func f32(_ data: Data, at offset: Int) -> Float {
        Float(bitPattern: u32(data, at: offset))
    }

    func testEmptyMeshIsAValidHeaderAndZeroCount() {
        let data = Mesh(vertices: [], triangles: []).binarySTL()
        XCTAssertEqual(data.count, 84)
        XCTAssertEqual(u32(data, at: 80), 0)
    }

    func testLayoutIsHeaderCountThenFiftyBytesPerTriangle() {
        let mesh = unitCube()
        let data = mesh.binarySTL()

        XCTAssertEqual(data.count, 84 + mesh.triangles.count * 50)
        XCTAssertEqual(u32(data, at: 80), UInt32(mesh.triangles.count))

        let header = String(decoding: data[0..<80], as: UTF8.self)
        XCTAssertTrue(header.hasPrefix("OpenVCAD"))

        XCTAssertEqual(data[data.count - 2], 0)
        XCTAssertEqual(data[data.count - 1], 0)
    }

    func testFacetNormalFollowsTheWinding() {
        let mesh = Mesh(
            vertices: [
                .init(x: 0, y: 0, z: 0), .init(x: 1, y: 0, z: 0), .init(x: 0, y: 1, z: 0),
            ],
            triangles: [.init(a: 0, b: 1, c: 2)])
        let data = mesh.binarySTL()

        XCTAssertEqual(f32(data, at: 84), 0)
        XCTAssertEqual(f32(data, at: 88), 0)
        XCTAssertEqual(f32(data, at: 92), 1)
        XCTAssertEqual(f32(data, at: 108), 1)
        XCTAssertEqual(f32(data, at: 124), 1)
    }

    func testDegenerateTriangleHasAZeroNormal() {
        let mesh = Mesh(
            vertices: [
                .init(x: 0, y: 0, z: 0), .init(x: 1, y: 0, z: 0), .init(x: 2, y: 0, z: 0),
            ],
            triangles: [.init(a: 0, b: 1, c: 2)])
        let data = mesh.binarySTL()

        XCTAssertEqual(f32(data, at: 84), 0)
        XCTAssertEqual(f32(data, at: 88), 0)
        XCTAssertEqual(f32(data, at: 92), 0)
    }

    func testRoundTripPreservesGeometry() throws {
        let mesh = unitCube()
        let decoded = try Mesh(binarySTL: mesh.binarySTL())

        XCTAssertEqual(decoded.triangles.count, mesh.triangles.count)
        XCTAssertEqual(decoded.vertices.count, mesh.triangles.count * 3)
        XCTAssertEqual(decoded.volume, mesh.volume, accuracy: 1e-5)
        XCTAssertEqual(decoded.volume, 1, accuracy: 1e-5)
    }
}
