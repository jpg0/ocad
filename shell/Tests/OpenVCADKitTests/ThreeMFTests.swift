import XCTest
@testable import OpenVCADKit

private let instant = Date(timeIntervalSince1970: 1_760_000_000)
private let laterInstant = Date(timeIntervalSince1970: 1_760_003_600)
private let instantStamp = "2025-10-09T08:53:20Z"
private let laterStamp = "2025-10-09T09:53:20Z"

private func u16(_ data: Data, _ offset: Int) -> UInt16 {
    UInt16(
        littleEndian: data.withUnsafeBytes {
            $0.loadUnaligned(fromByteOffset: offset, as: UInt16.self)
        })
}

private func u32(_ data: Data, _ offset: Int) -> UInt32 {
    UInt32(
        littleEndian: data.withUnsafeBytes {
            $0.loadUnaligned(fromByteOffset: offset, as: UInt32.self)
        })
}

private let testCrcTable: [UInt32] = (0..<256).map { value -> UInt32 in
    var remainder = UInt32(value)
    for _ in 0..<8 {
        remainder = (remainder & 1) != 0 ? 0xEDB88320 ^ (remainder >> 1) : remainder >> 1
    }
    return remainder
}

private func testCrc32(_ data: Data) -> UInt32 {
    var remainder: UInt32 = 0xFFFFFFFF
    for byte in data {
        remainder = testCrcTable[Int((remainder ^ UInt32(byte)) & 0xFF)] ^ (remainder >> 8)
    }
    return remainder ^ 0xFFFFFFFF
}

private enum ZipReadError: Error {
    case truncated
    case noEndRecord
    case comment
    case badDirectoryHeader
    case badLocalHeader
    case directoryMismatch
}

private struct StoredZip {
    struct Entry {
        let name: String
        let method: UInt16
        let flags: UInt16
        let centralExtraLength: UInt16
        let localFlags: UInt16
        let localMethod: UInt16
        let localExtraLength: UInt16
        let localTime: UInt16
        let localDate: UInt16
        let crc: UInt32
        let compressedSize: UInt32
        let uncompressedSize: UInt32
        let localOffset: UInt32
        let data: Data
    }

    let entries: [Entry]
    let commentLength: UInt16
    let declaredCount: UInt16
    let directoryOffset: UInt32
    let directorySize: UInt32

    init(_ archive: Data) throws {
        guard archive.count >= 22 else { throw ZipReadError.truncated }
        let end = archive.count - 22
        guard u32(archive, end) == 0x06054b50 else { throw ZipReadError.noEndRecord }
        commentLength = u16(archive, end + 20)
        guard commentLength == 0 else { throw ZipReadError.comment }
        declaredCount = u16(archive, end + 10)
        directorySize = u32(archive, end + 12)
        directoryOffset = u32(archive, end + 16)
        guard directoryOffset + directorySize == UInt32(end) else {
            throw ZipReadError.directoryMismatch
        }

        var found: [Entry] = []
        var cursor = Int(directoryOffset)
        for _ in 0..<Int(declaredCount) {
            guard u32(archive, cursor) == 0x02014b50 else {
                throw ZipReadError.badDirectoryHeader
            }
            let flags = u16(archive, cursor + 8)
            let method = u16(archive, cursor + 10)
            let crc = u32(archive, cursor + 16)
            let compressedSize = u32(archive, cursor + 20)
            let uncompressedSize = u32(archive, cursor + 24)
            let nameLength = Int(u16(archive, cursor + 28))
            let extraLength = u16(archive, cursor + 30)
            let entryCommentLength = Int(u16(archive, cursor + 32))
            let localOffset = u32(archive, cursor + 42)
            let name = String(
                decoding: archive[(cursor + 46)..<(cursor + 46 + nameLength)], as: UTF8.self)

            let header = Int(localOffset)
            guard u32(archive, header) == 0x04034b50 else { throw ZipReadError.badLocalHeader }
            let localNameLength = Int(u16(archive, header + 26))
            let localExtraLength = u16(archive, header + 28)
            let start = header + 30 + localNameLength + Int(localExtraLength)
            let stop = start + Int(compressedSize)
            guard stop <= archive.count else { throw ZipReadError.truncated }

            found.append(
                Entry(
                    name: name, method: method, flags: flags,
                    centralExtraLength: extraLength,
                    localFlags: u16(archive, header + 6),
                    localMethod: u16(archive, header + 8),
                    localExtraLength: localExtraLength,
                    localTime: u16(archive, header + 10),
                    localDate: u16(archive, header + 12),
                    crc: crc, compressedSize: compressedSize,
                    uncompressedSize: uncompressedSize, localOffset: localOffset,
                    data: Data(archive[start..<stop])))
            cursor += 46 + nameLength + Int(extraLength) + entryCommentLength
        }
        guard cursor == Int(directoryOffset + directorySize) else {
            throw ZipReadError.directoryMismatch
        }
        entries = found
    }

    func part(_ name: String) throws -> Data {
        try XCTUnwrap(entries.first { $0.name == name }?.data, "no \(name) part")
    }

    func text(_ name: String) throws -> String {
        String(decoding: try part(name), as: UTF8.self)
    }
}

private final class XMLElements: NSObject, XMLParserDelegate {
    struct Element {
        let name: String
        let attributes: [String: String]
        var text: String
    }

    private(set) var elements: [Element] = []
    private(set) var failure: Error?
    private var open: [Int] = []
    private var pending = ""

    func parser(
        _ parser: XMLParser, didStartElement name: String, namespaceURI: String?,
        qualifiedName: String?, attributes: [String: String]
    ) {
        if let parent = open.last { elements[parent].text += pending }
        pending = ""
        elements.append(Element(name: name, attributes: attributes, text: ""))
        open.append(elements.count - 1)
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) {
        pending += string
    }

    func parser(
        _ parser: XMLParser, didEndElement name: String, namespaceURI: String?,
        qualifiedName: String?
    ) {
        guard let index = open.popLast() else { return }
        elements[index].text += pending
        pending = ""
    }

    func parser(_ parser: XMLParser, parseErrorOccurred error: Error) {
        failure = error
    }

    static func parse(_ text: String) throws -> XMLElements {
        let recorder = XMLElements()
        let parser = XMLParser(data: Data(text.utf8))
        parser.delegate = recorder
        parser.shouldProcessNamespaces = false
        XCTAssertTrue(parser.parse(), "XMLParser refused \(text.prefix(200))")
        XCTAssertNil(recorder.failure)
        return recorder
    }

    func named(_ name: String) -> [Element] {
        elements.filter { $0.name == name }
    }
}

final class ThreeMFTests: XCTestCase {
    private func indexedCube() -> Mesh {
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
            vertices: v, triangles: t.map { Mesh.Triangle(a: $0.0, b: $0.1, c: $0.2) })
    }

    private func deindexed(_ mesh: Mesh) -> Mesh {
        var vertices: [Mesh.Vertex] = []
        var triangles: [Mesh.Triangle] = []
        for t in mesh.triangles {
            let base = UInt32(vertices.count)
            vertices.append(mesh.vertices[Int(t.a)])
            vertices.append(mesh.vertices[Int(t.b)])
            vertices.append(mesh.vertices[Int(t.c)])
            triangles.append(Mesh.Triangle(a: base, b: base + 1, c: base + 2))
        }
        return Mesh(vertices: vertices, triangles: triangles)
    }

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

    private func scratchDirectory() throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-3mf-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    private let model = """
        cube ~size:(v 20. 20. 20.) ()
        -- cylinder ~radius:5. ~height:40. ()
        """

    func testPackageIsExactlyThreeStoredPartsInOrder() throws {
        let export = try ThreeMF.write(indexedCube(), title: "cube.scad", created: instant)
        let zip = try StoredZip(export.data)

        XCTAssertEqual(zip.entries.count, 3)
        XCTAssertEqual(
            zip.entries.map(\.name),
            ["[Content_Types].xml", "_rels/.rels", "3D/3dmodel.model"])
        XCTAssertEqual(zip.declaredCount, 3)
        XCTAssertEqual(zip.commentLength, 0)

        for entry in zip.entries {
            XCTAssertEqual(entry.method, 0, entry.name)
            XCTAssertEqual(entry.localMethod, 0, entry.name)
            XCTAssertEqual(entry.flags & 0x0008, 0, entry.name)
            XCTAssertEqual(entry.localFlags & 0x0008, 0, entry.name)
            XCTAssertEqual(entry.centralExtraLength, 0, entry.name)
            XCTAssertEqual(entry.localExtraLength, 0, entry.name)
            XCTAssertEqual(entry.localDate, 0x0021, entry.name)
            XCTAssertEqual(entry.localTime, 0, entry.name)
            XCTAssertEqual(entry.compressedSize, entry.uncompressedSize, entry.name)
            XCTAssertEqual(entry.uncompressedSize, UInt32(entry.data.count), entry.name)
            XCTAssertEqual(entry.crc, testCrc32(entry.data), entry.name)
        }

        XCTAssertEqual(zip.entries[0].localOffset, 0)
    }

    func testContentTypesPartDeclaresExactlyTheTwoDefaults() throws {
        let export = try ThreeMF.write(indexedCube(), title: "cube.scad", created: instant)
        let xml = try XMLElements.parse(try StoredZip(export.data).text("[Content_Types].xml"))

        let root = try XCTUnwrap(xml.elements.first)
        XCTAssertEqual(root.name, "Types")
        XCTAssertEqual(
            root.attributes["xmlns"],
            "http://schemas.openxmlformats.org/package/2006/content-types")

        let defaults = xml.named("Default")
        XCTAssertEqual(defaults.count, 2)
        XCTAssertEqual(
            defaults.map { [$0.attributes["Extension"] ?? "", $0.attributes["ContentType"] ?? ""] },
            [
                ["rels", "application/vnd.openxmlformats-package.relationships+xml"],
                ["model", "application/vnd.ms-package.3dmanufacturing-3dmodel+xml"],
            ])
    }

    func testRelationshipsPartPointsAtTheModelPart() throws {
        let export = try ThreeMF.write(indexedCube(), title: "cube.scad", created: instant)
        let xml = try XMLElements.parse(try StoredZip(export.data).text("_rels/.rels"))

        let root = try XCTUnwrap(xml.elements.first)
        XCTAssertEqual(root.name, "Relationships")
        XCTAssertEqual(
            root.attributes["xmlns"],
            "http://schemas.openxmlformats.org/package/2006/relationships")

        let relationships = xml.named("Relationship")
        XCTAssertEqual(relationships.count, 1)
        let relationship = try XCTUnwrap(relationships.first)
        XCTAssertEqual(relationship.attributes["Id"], "rel0")
        XCTAssertEqual(
            relationship.attributes["Type"],
            "http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel")
        XCTAssertEqual(relationship.attributes["Target"], "/3D/3dmodel.model")
    }

    func testModelPartIsThePinnedDocument() throws {
        let mesh = indexedCube()
        let welded = mesh.topology().welded
        let export = try ThreeMF.write(mesh, title: "cube.scad", created: instant)
        let xml = try XMLElements.parse(try StoredZip(export.data).text("3D/3dmodel.model"))

        let root = try XCTUnwrap(xml.elements.first)
        XCTAssertEqual(root.name, "model")
        XCTAssertEqual(root.attributes["unit"], "millimeter")
        XCTAssertEqual(
            root.attributes["xmlns"],
            "http://schemas.microsoft.com/3dmanufacturing/core/2015/02")
        XCTAssertEqual(root.attributes.keys.sorted(), ["unit", "xmlns"])

        let metadata = xml.named("metadata")
        XCTAssertEqual(
            metadata.map { $0.attributes["name"] ?? "" }, ["Title", "Application", "CreationDate"])
        XCTAssertEqual(metadata.map { $0.attributes["preserve"] ?? "" }, ["1", "1", "1"])
        XCTAssertEqual(metadata.map(\.text), ["cube.scad", "OpenVCAD", instantStamp])

        let bases = xml.named("base")
        XCTAssertEqual(bases.count, 1)
        XCTAssertEqual(bases.first?.attributes["name"], "Default")
        XCTAssertEqual(bases.first?.attributes["displaycolor"], "#217399FF")

        let objects = xml.named("object")
        XCTAssertEqual(objects.count, 1)
        let object = try XCTUnwrap(objects.first)
        XCTAssertEqual(object.attributes["id"], "2")
        XCTAssertEqual(object.attributes["name"], "cube.scad")
        XCTAssertEqual(object.attributes["type"], "model")
        XCTAssertEqual(object.attributes["pid"], "1")
        XCTAssertEqual(object.attributes["pindex"], "0")

        let items = xml.named("item")
        XCTAssertEqual(items.count, 1)
        XCTAssertEqual(items.first?.attributes["objectid"], "2")
        XCTAssertNil(items.first?.attributes["transform"])

        let vertices = xml.named("vertex")
        XCTAssertEqual(vertices.count, welded.vertices.count)
        XCTAssertEqual(vertices.count, 8)
        XCTAssertEqual(
            vertices.map { [$0.attributes["x"] ?? "", $0.attributes["y"] ?? "", $0.attributes["z"] ?? ""] },
            welded.vertices.map { [String(describing: $0.x), String(describing: $0.y), String(describing: $0.z)] })

        let triangles = xml.named("triangle")
        XCTAssertEqual(triangles.count, welded.triangles.count)
        XCTAssertEqual(triangles.count, 12)
        XCTAssertEqual(
            triangles.map { [$0.attributes["v1"] ?? "", $0.attributes["v2"] ?? "", $0.attributes["v3"] ?? ""] },
            welded.triangles.map { [String($0.a), String($0.b), String($0.c)] })
        XCTAssertEqual(
            [triangles[0].attributes["v1"], triangles[0].attributes["v2"], triangles[0].attributes["v3"]],
            ["0", "1", "2"])
    }

    func testTitleIsEscapedSoTheModelPartStillParses() throws {
        let export = try ThreeMF.write(
            indexedCube(), title: "a&b<c>\"d\".ocad", created: instant)
        let xml = try XMLElements.parse(try StoredZip(export.data).text("3D/3dmodel.model"))

        let title = try XCTUnwrap(xml.named("metadata").first)
        XCTAssertEqual(title.attributes["name"], "Title")
        XCTAssertEqual(title.text, "a&b<c>\"d\".ocad")
        XCTAssertEqual(xml.named("object").first?.attributes["name"], "a&b<c>\"d\".ocad")
    }

    func testTwoExportsOfOneMeshAtOneInstantAreByteIdentical() throws {
        let mesh = indexedCube()
        let first = try ThreeMF.write(mesh, title: "cube.scad", created: instant)
        let second = try ThreeMF.write(mesh, title: "cube.scad", created: instant)
        XCTAssertEqual(first.data, second.data)

        let later = try ThreeMF.write(mesh, title: "cube.scad", created: laterInstant)
        XCTAssertNotEqual(first.data, later.data)

        let a = try StoredZip(first.data)
        let b = try StoredZip(later.data)
        XCTAssertEqual(try a.text("[Content_Types].xml"), try b.text("[Content_Types].xml"))
        XCTAssertEqual(try a.text("_rels/.rels"), try b.text("_rels/.rels"))

        let firstModel = try a.text("3D/3dmodel.model")
        let laterModel = try b.text("3D/3dmodel.model")
        XCTAssertTrue(firstModel.contains(">\(instantStamp)<"))
        XCTAssertTrue(laterModel.contains(">\(laterStamp)<"))
        XCTAssertEqual(
            laterModel.replacingOccurrences(of: laterStamp, with: instantStamp), firstModel)
    }

    func testWeldCollapsesTheDeindexedCubeToEightVertices() {
        let mesh = deindexed(indexedCube())
        XCTAssertEqual(mesh.vertices.count, 36)

        let topology = mesh.topology()
        XCTAssertEqual(topology.welded.vertices.count, 8)
        XCTAssertEqual(topology.welded.triangles.count, 12)
        XCTAssertEqual(topology.droppedDegenerateTriangles, 0)
        XCTAssertEqual(topology.openEdges, 0)
        XCTAssertEqual(topology.overusedEdges, 0)
        XCTAssertEqual(topology.inconsistentEdges, 0)
        XCTAssertTrue(topology.isManifold)
        XCTAssertEqual(topology.welded.volume, 1, accuracy: 1e-6)

        XCTAssertEqual(mesh.vertices.count, 36)
        XCTAssertEqual(mesh.triangles.count, 12)
    }

    func testWeldingIsIdempotent() {
        let once = indexedCube().topology()
        let twice = once.welded.topology()

        XCTAssertEqual(twice.welded.vertices, once.welded.vertices)
        XCTAssertEqual(twice.welded.triangles, once.welded.triangles)
        XCTAssertEqual(twice.droppedDegenerateTriangles, 0)
        XCTAssertEqual(twice.openEdges, once.openEdges)
        XCTAssertEqual(twice.overusedEdges, once.overusedEdges)
        XCTAssertEqual(twice.inconsistentEdges, once.inconsistentEdges)
    }

    func testTheThreeCountsSayThreeDifferentThings() {
        let intact = indexedCube().topology()
        XCTAssertEqual(
            [intact.openEdges, intact.overusedEdges, intact.inconsistentEdges], [0, 0, 0])
        XCTAssertTrue(intact.isManifold)

        var removed = indexedCube()
        removed.triangles.removeFirst()
        let hole = removed.topology()
        XCTAssertEqual([hole.openEdges, hole.overusedEdges, hole.inconsistentEdges], [3, 0, 0])
        XCTAssertFalse(hole.isManifold)

        var flipped = indexedCube()
        flipped.triangles[0] = Mesh.Triangle(
            a: flipped.triangles[0].a, b: flipped.triangles[0].c, c: flipped.triangles[0].b)
        let wound = flipped.topology()
        XCTAssertEqual([wound.openEdges, wound.overusedEdges, wound.inconsistentEdges], [0, 0, 3])
        XCTAssertFalse(wound.isManifold)

        var duplicated = indexedCube()
        duplicated.triangles.append(duplicated.triangles[0])
        let doubled = duplicated.topology()
        XCTAssertEqual([doubled.openEdges, doubled.overusedEdges, doubled.inconsistentEdges], [0, 3, 0])
        XCTAssertFalse(doubled.isManifold)
    }

    func testAMissingTriangleIsReportedAndTheFileIsStillWritten() throws {
        var mesh = indexedCube()
        mesh.triangles.removeFirst()

        let export = try ThreeMF.write(mesh, title: "cube.scad", created: instant)
        XCTAssertEqual(
            export.degradations,
            ["the Mesh is not manifold: 3 open edges and 0 edges shared by more than two triangles"])
        XCTAssertEqual(export.triangles, 11)

        let zip = try StoredZip(export.data)
        XCTAssertEqual(zip.entries.count, 3)
        let xml = try XMLElements.parse(try zip.text("3D/3dmodel.model"))
        XCTAssertEqual(xml.named("triangle").count, 11)
        XCTAssertEqual(xml.named("vertex").count, 8)
    }

    func testAFlippedTriangleIsReportedAsOrientationNotAsAHole() throws {
        var mesh = indexedCube()
        mesh.triangles[0] = Mesh.Triangle(
            a: mesh.triangles[0].a, b: mesh.triangles[0].c, c: mesh.triangles[0].b)

        let export = try ThreeMF.write(mesh, title: "cube.scad", created: instant)
        XCTAssertEqual(
            export.degradations,
            [
                "the Mesh is not consistently oriented: 3 edges are traversed the same way by both of their triangles"
            ])
        XCTAssertEqual(export.triangles, 12)
    }

    func testADuplicatedTriangleIsReportedAsAnOverusedEdge() throws {
        var mesh = indexedCube()
        mesh.triangles.append(mesh.triangles[0])

        let export = try ThreeMF.write(mesh, title: "cube.scad", created: instant)
        XCTAssertEqual(
            export.degradations,
            ["the Mesh is not manifold: 0 open edges and 3 edges shared by more than two triangles"])
    }

    func testAnInsideOutMeshIsReportedWithItsVolume() throws {
        var mesh = indexedCube()
        mesh.triangles = mesh.triangles.map { Mesh.Triangle(a: $0.a, b: $0.c, c: $0.b) }

        let export = try ThreeMF.write(mesh, title: "cube.scad", created: instant)
        XCTAssertEqual(export.degradations, ["the Mesh is inside-out (volume -1.0000 mm³)"])
    }

    func testDegenerateTrianglesAreDroppedWithSingularAndPluralWording() throws {
        var one = indexedCube()
        one.triangles.append(Mesh.Triangle(a: 0, b: 0, c: 1))
        let single = try ThreeMF.write(one, title: "cube.scad", created: instant)
        XCTAssertEqual(single.degradations, ["1 degenerate triangle was dropped"])
        XCTAssertEqual(single.triangles, 12)
        XCTAssertEqual(
            try XMLElements.parse(try StoredZip(single.data).text("3D/3dmodel.model"))
                .named("triangle").count, 12)

        var two = indexedCube()
        two.triangles.append(Mesh.Triangle(a: 0, b: 0, c: 1))
        two.triangles.append(Mesh.Triangle(a: 2, b: 3, c: 3))
        let plural = try ThreeMF.write(two, title: "cube.scad", created: instant)
        XCTAssertEqual(plural.degradations, ["2 degenerate triangles were dropped"])
        XCTAssertEqual(plural.triangles, 12)
    }

    func testAnEmptyMeshIsAWellFormedPackageThatSaysSo() throws {
        let export = try ThreeMF.write(
            Mesh(vertices: [], triangles: []), title: "Untitled.ocad", created: instant)

        XCTAssertEqual(export.triangles, 0)
        XCTAssertEqual(export.degradations, ["the Mesh has no triangles"])

        let zip = try StoredZip(export.data)
        XCTAssertEqual(zip.entries.count, 3)
        let xml = try XMLElements.parse(try zip.text("3D/3dmodel.model"))
        XCTAssertEqual(xml.named("vertex").count, 0)
        XCTAssertEqual(xml.named("triangle").count, 0)
        XCTAssertEqual(xml.named("item").count, 1)
        XCTAssertEqual(xml.named("metadata").map(\.text), ["Untitled.ocad", "OpenVCAD", instantStamp])
    }

    func testANonFiniteCoordinateIsRefused() {
        let mesh = Mesh(
            vertices: [
                .init(x: .nan, y: 0, z: 0), .init(x: 1, y: 0, z: 0), .init(x: 0, y: 1, z: 0),
            ],
            triangles: [.init(a: 0, b: 1, c: 2)])

        XCTAssertThrowsError(try ThreeMF.write(mesh, title: "cube.scad", created: instant)) {
            error in
            guard case ThreeMFError.nonFiniteCoordinate = error else {
                return XCTFail("expected a non-finite coordinate refusal, got \(error)")
            }
        }
    }

    func testARealModelExportsWithNoDegradations() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let directory = try scratchDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("cube.3mf")

        let export = try pipeline.export3MF(
            source: model, language: .openvcad, title: "cube.scad", to: url)

        XCTAssertEqual(export.degradations, [])
        XCTAssertGreaterThan(export.triangles, 0)
        XCTAssertEqual(try Data(contentsOf: url), export.data)

        let zip = try StoredZip(export.data)
        XCTAssertEqual(zip.entries.count, 3)
        XCTAssertEqual(try XMLElements.parse(zip.text("3D/3dmodel.model")).named("triangle").count,
            export.triangles)
    }

    func testExportCostAtScale() throws {
        let pipeline = try makePipeline()
        defer { pipeline.close() }

        let directory = try scratchDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let url = directory.appendingPathComponent("sphere.3mf")

        let started = Date()
        let export = try pipeline.export3MF(
            source: "sphere ~radius:10. ()", language: .openvcad, title: "sphere.ocad", to: url)
        let elapsed = Date().timeIntervalSince(started)

        XCTAssertEqual(export.degradations, [])
        XCTAssertGreaterThan(export.triangles, 30_000)
        XCTAssertLessThan(elapsed, 10, "\(export.triangles) triangles took \(elapsed)s")
    }

    func testTheRealOpenSCADReadsTheFileBack() throws {
        let openscad = URL(fileURLWithPath: "/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD")
        try XCTSkipUnless(
            FileManager.default.fileExists(atPath: openscad.path),
            "OpenSCAD is not installed at \(openscad.path); the 3MF round trip is unverified")

        let mesh = deindexed(indexedCube())
        let export = try ThreeMF.write(mesh, title: "cube.scad", created: instant)

        let directory = try scratchDirectory()
        defer { try? FileManager.default.removeItem(at: directory) }
        let package = directory.appendingPathComponent("cube.3mf")
        try export.data.write(to: package)
        let wrapper = directory.appendingPathComponent("wrapper.scad")
        try "import(\"\(package.path)\");\n".write(to: wrapper, atomically: true, encoding: .utf8)
        let rendered = directory.appendingPathComponent("out.stl")

        let process = Process()
        process.executableURL = openscad
        process.arguments = ["-o", rendered.path, wrapper.path]
        let pipe = Pipe()
        process.standardOutput = pipe
        process.standardError = pipe
        try process.run()
        let captured = pipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        let output = String(decoding: captured, as: UTF8.self)

        XCTAssertEqual(process.terminationStatus, 0, output)
        XCTAssertFalse(output.contains("ERROR"), output)
        XCTAssertFalse(output.contains("Parser error"), output)
        XCTAssertTrue(FileManager.default.fileExists(atPath: rendered.path), output)
        XCTAssertEqual(try XCTUnwrap(triangleCount(in: output), "no triangle count in:\n\(output)"),
            export.triangles)
    }

    private func triangleCount(in output: String) -> Int? {
        for line in output.split(separator: "\n") {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            guard trimmed.hasPrefix("Triangles:") else { continue }
            return Int(trimmed.dropFirst("Triangles:".count).trimmingCharacters(in: .whitespaces))
        }
        return nil
    }
}
