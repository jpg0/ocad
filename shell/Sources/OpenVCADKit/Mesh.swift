import Foundation

public struct Mesh: Equatable {
    public struct Vertex: Equatable {
        public var x: Float, y: Float, z: Float
        public init(x: Float, y: Float, z: Float) { self.x = x; self.y = y; self.z = z }
    }

    public struct Triangle: Equatable {
        public var a: UInt32, b: UInt32, c: UInt32
        public init(a: UInt32, b: UInt32, c: UInt32) { self.a = a; self.b = b; self.c = c }
    }

    public var vertices: [Vertex]
    public var triangles: [Triangle]

    public init(vertices: [Vertex], triangles: [Triangle]) {
        self.vertices = vertices
        self.triangles = triangles
    }

    public init(binarySTL data: Data) throws {
        guard data.count >= 84 else { throw MeshError.truncated }
        let count = data.withUnsafeBytes { $0.loadUnaligned(fromByteOffset: 80, as: UInt32.self) }
        let expected = 84 + Int(count) * 50
        guard data.count >= expected else { throw MeshError.truncated }

        var vertices: [Vertex] = []
        var triangles: [Triangle] = []
        vertices.reserveCapacity(Int(count) * 3)
        triangles.reserveCapacity(Int(count))

        data.withUnsafeBytes { raw in
            var offset = 84
            for _ in 0..<Int(count) {
                let base = offset + 12
                let baseIndex = UInt32(vertices.count)
                for i in 0..<3 {
                    let o = base + i * 12
                    vertices.append(
                        Vertex(
                            x: raw.loadUnaligned(fromByteOffset: o, as: Float.self),
                            y: raw.loadUnaligned(fromByteOffset: o + 4, as: Float.self),
                            z: raw.loadUnaligned(fromByteOffset: o + 8, as: Float.self)))
                }
                triangles.append(Triangle(a: baseIndex, b: baseIndex + 1, c: baseIndex + 2))
                offset += 50
            }
        }
        self.init(vertices: vertices, triangles: triangles)
    }

    public var bounds: (min: Vertex, max: Vertex)? {
        guard let first = vertices.first else { return nil }
        var lo = first, hi = first
        for v in vertices {
            lo.x = Swift.min(lo.x, v.x); lo.y = Swift.min(lo.y, v.y); lo.z = Swift.min(lo.z, v.z)
            hi.x = Swift.max(hi.x, v.x); hi.y = Swift.max(hi.y, v.y); hi.z = Swift.max(hi.z, v.z)
        }
        return (lo, hi)
    }

    public var volume: Double {
        var total: Double = 0
        for t in triangles {
            let a = vertices[Int(t.a)], b = vertices[Int(t.b)], c = vertices[Int(t.c)]
            let ax = Double(a.x), ay = Double(a.y), az = Double(a.z)
            let bx = Double(b.x), by = Double(b.y), bz = Double(b.z)
            let cx = Double(c.x), cy = Double(c.y), cz = Double(c.z)
            total += (ax * (by * cz - bz * cy)
                      - ay * (bx * cz - bz * cx)
                      + az * (bx * cy - by * cx)) / 6
        }
        return total
    }

    public func binarySTL() -> Data {
        var data = Data()
        data.reserveCapacity(84 + triangles.count * 50)

        var header = [UInt8](repeating: 0x20, count: 80)
        for (i, byte) in "OpenVCAD Shell binary STL".utf8.prefix(header.count).enumerated() {
            header[i] = byte
        }
        data.append(contentsOf: header)

        data.appendLittleEndian(UInt32(triangles.count))
        for t in triangles {
            let a = vertices[Int(t.a)], b = vertices[Int(t.b)], c = vertices[Int(t.c)]
            for v in [Mesh.normal(a, b, c), a, b, c] {
                data.appendLittleEndian(v.x)
                data.appendLittleEndian(v.y)
                data.appendLittleEndian(v.z)
            }
            data.appendLittleEndian(UInt16(0))
        }
        return data
    }

    private static func normal(_ a: Vertex, _ b: Vertex, _ c: Vertex) -> Vertex {
        let ux = Double(b.x - a.x), uy = Double(b.y - a.y), uz = Double(b.z - a.z)
        let vx = Double(c.x - a.x), vy = Double(c.y - a.y), vz = Double(c.z - a.z)
        var nx = uy * vz - uz * vy
        var ny = uz * vx - ux * vz
        var nz = ux * vy - uy * vx
        let length = (nx * nx + ny * ny + nz * nz).squareRoot()
        if length > 0 { nx /= length; ny /= length; nz /= length }
        return Vertex(x: Float(nx), y: Float(ny), z: Float(nz))
    }
}

public struct MeshTopology {
    public let welded: Mesh
    public let droppedDegenerateTriangles: Int
    public let openEdges: Int
    public let overusedEdges: Int
    public let inconsistentEdges: Int

    public var isManifold: Bool {
        openEdges == 0 && overusedEdges == 0 && inconsistentEdges == 0
    }
}

private struct VertexKey: Hashable {
    let x: UInt32
    let y: UInt32
    let z: UInt32
}

private struct EdgeKey: Hashable {
    let lo: UInt32
    let hi: UInt32
}

private struct EdgeUse {
    var total = 0
    var forward = 0
}

extension Mesh {
    public func topology() -> MeshTopology {
        var index: [VertexKey: UInt32] = [:]
        var weldedVertices: [Mesh.Vertex] = []
        var weldedTriangles: [Mesh.Triangle] = []
        var edges: [EdgeKey: EdgeUse] = [:]
        var dropped = 0

        index.reserveCapacity(vertices.count)
        weldedVertices.reserveCapacity(vertices.count)
        weldedTriangles.reserveCapacity(triangles.count)
        edges.reserveCapacity(triangles.count * 3)

        func key(of source: UInt32) -> VertexKey {
            let v = vertices[Int(source)]
            return VertexKey(x: v.x.bitPattern, y: v.y.bitPattern, z: v.z.bitPattern)
        }

        func mapped(_ source: UInt32, _ key: VertexKey) -> UInt32 {
            if let existing = index[key] { return existing }
            let created = UInt32(weldedVertices.count)
            index[key] = created
            weldedVertices.append(vertices[Int(source)])
            return created
        }

        func use(_ from: UInt32, _ to: UInt32) {
            let key = EdgeKey(lo: Swift.min(from, to), hi: Swift.max(from, to))
            var seen = edges[key] ?? EdgeUse()
            seen.total += 1
            if from < to { seen.forward += 1 }
            edges[key] = seen
        }

        for t in triangles {
            let ka = key(of: t.a), kb = key(of: t.b), kc = key(of: t.c)
            if ka == kb || kb == kc || ka == kc {
                dropped += 1
                continue
            }
            let a = mapped(t.a, ka), b = mapped(t.b, kb), c = mapped(t.c, kc)
            weldedTriangles.append(Mesh.Triangle(a: a, b: b, c: c))
            use(a, b)
            use(b, c)
            use(c, a)
        }

        var open = 0, overused = 0, inconsistent = 0
        for seen in edges.values {
            if seen.total == 1 {
                open += 1
            } else if seen.total == 2 {
                if seen.forward != 1 { inconsistent += 1 }
            } else {
                overused += 1
            }
        }

        return MeshTopology(
            welded: Mesh(vertices: weldedVertices, triangles: weldedTriangles),
            droppedDegenerateTriangles: dropped,
            openEdges: open,
            overusedEdges: overused,
            inconsistentEdges: inconsistent)
    }
}

private extension Data {
    mutating func appendLittleEndian(_ value: UInt32) {
        var littleEndian = value.littleEndian
        Swift.withUnsafeBytes(of: &littleEndian) { append(contentsOf: $0) }
    }

    mutating func appendLittleEndian(_ value: UInt16) {
        var littleEndian = value.littleEndian
        Swift.withUnsafeBytes(of: &littleEndian) { append(contentsOf: $0) }
    }

    mutating func appendLittleEndian(_ value: Float) {
        appendLittleEndian(value.bitPattern)
    }
}

public enum MeshError: Error, CustomStringConvertible {
    case truncated

    public var description: String {
        switch self {
        case .truncated: return "STL is truncated or not binary"
        }
    }
}
