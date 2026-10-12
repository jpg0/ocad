import Foundation

/// A triangle mesh: the tessellated result of a Model (ADR-0012 *Mesh*). The
/// Shell only needs positions and triangles to draw it.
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

    /// Parse a binary STL: 80-byte header, `UInt32` triangle count, then 50
    /// bytes per triangle (normal + 3 vertices + attribute count). Fractional
    /// STL is rare for our writer, but a text file is rejected clearly.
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
                // Skip the facet normal (3 floats); each facet has its own copies
                // of the three vertices, so we emit 3 vertices per triangle.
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

    /// Axis-aligned bounds, or nil when empty.
    public var bounds: (min: Vertex, max: Vertex)? {
        guard let first = vertices.first else { return nil }
        var lo = first, hi = first
        for v in vertices {
            lo.x = Swift.min(lo.x, v.x); lo.y = Swift.min(lo.y, v.y); lo.z = Swift.min(lo.z, v.z)
            hi.x = Swift.max(hi.x, v.x); hi.y = Swift.max(hi.y, v.y); hi.z = Swift.max(hi.z, v.z)
        }
        return (lo, hi)
    }

    /// Signed volume via the divergence theorem (sum of signed tetrahedra).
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

    /// Encode as binary STL: an 80-byte header, a `UInt32` triangle count, then
    /// 50 bytes per triangle — a facet normal, three vertices and a zero
    /// attribute byte count — all little-endian. The mirror of
    /// `init(binarySTL:)`, and the same layout the Kernel writes; so a Mesh
    /// that came in can go back out unchanged.
    public func binarySTL() -> Data {
        var data = Data()
        data.reserveCapacity(84 + triangles.count * 50)

        // Conventionally ASCII, but never parsed for geometry; we tag it so a
        // hex dump of the file is self-describing.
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

    /// Facet normal from the winding (right-hand rule), unit length, or zero for
    /// a degenerate triangle. Computed in `Double` like the Kernel, then stored
    /// as the `Float` an STL carries.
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

private extension Data {
    /// Append a value's little-endian bytes — the byte order STL (and the
    /// Kernel) uses, independent of the host.
    mutating func appendLittleEndian(_ value: UInt32) {
        var littleEndian = value.littleEndian
        Swift.withUnsafeBytes(of: &littleEndian) { append(contentsOf: $0) }
    }

    mutating func appendLittleEndian(_ value: UInt16) {
        var littleEndian = value.littleEndian
        Swift.withUnsafeBytes(of: &littleEndian) { append(contentsOf: $0) }
    }

    /// A 32-bit float, as the IEEE-754 bit pattern STL stores.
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
