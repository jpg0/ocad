import Foundation

public struct ThreeMFExport {
    public let data: Data
    public let triangles: Int
    public let degradations: [String]
    public let diagnostics: [DiagnosticItem]

    public init(
        data: Data, triangles: Int, degradations: [String],
        diagnostics: [DiagnosticItem] = []
    ) {
        self.data = data
        self.triangles = triangles
        self.degradations = degradations
        self.diagnostics = diagnostics
    }
}

public enum ThreeMFError: Error, CustomStringConvertible {
    case nonFiniteCoordinate

    public var description: String {
        switch self {
        case .nonFiniteCoordinate:
            return "the Mesh has a coordinate that is not a finite number"
        }
    }
}

public enum ThreeMF {
    public static let application = "OpenVCAD"
    public static let defaultColor = "#217399FF"

    public static let contentTypesPart = "[Content_Types].xml"
    public static let relationshipsPart = "_rels/.rels"
    public static let modelPart = "3D/3dmodel.model"

    public static func write(_ mesh: Mesh, title: String, created: Date) throws -> ThreeMFExport {
        let topology = mesh.topology()
        let welded = topology.welded

        for vertex in welded.vertices where !(vertex.x.isFinite && vertex.y.isFinite && vertex.z.isFinite) {
            throw ThreeMFError.nonFiniteCoordinate
        }

        let data = try Zip.stored([
            ZipEntry(name: contentTypesPart, data: Data(contentTypesXML.utf8)),
            ZipEntry(name: relationshipsPart, data: Data(relationshipsXML.utf8)),
            ZipEntry(
                name: modelPart,
                data: Data(modelXML(title: title, created: created, mesh: welded).utf8)),
        ])

        var degradations: [String] = []
        if topology.openEdges > 0 || topology.overusedEdges > 0 {
            degradations.append(
                "the Mesh is not manifold: \(topology.openEdges) open edges and "
                    + "\(topology.overusedEdges) edges shared by more than two triangles")
        }
        if topology.inconsistentEdges > 0 {
            degradations.append(
                "the Mesh is not consistently oriented: \(topology.inconsistentEdges) edges are "
                    + "traversed the same way by both of their triangles")
        }
        if welded.volume < 0 {
            degradations.append(
                String(format: "the Mesh is inside-out (volume %.4f mm³)", welded.volume))
        }
        if topology.droppedDegenerateTriangles == 1 {
            degradations.append("1 degenerate triangle was dropped")
        } else if topology.droppedDegenerateTriangles > 1 {
            degradations.append(
                "\(topology.droppedDegenerateTriangles) degenerate triangles were dropped")
        }
        if welded.triangles.isEmpty {
            degradations.append("the Mesh has no triangles")
        }

        return ThreeMFExport(
            data: data, triangles: welded.triangles.count, degradations: degradations)
    }

    private static let contentTypesXML = """
        <?xml version="1.0" encoding="UTF-8"?>
        <Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
          <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
          <Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/>
        </Types>
        """ + "\n"

    private static let relationshipsXML = """
        <?xml version="1.0" encoding="UTF-8"?>
        <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
          <Relationship Id="rel0" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel" Target="/3D/3dmodel.model"/>
        </Relationships>
        """ + "\n"

    private static func modelXML(title: String, created: Date, mesh: Mesh) -> String {
        let name = escaped(title)
        var xml = ""
        xml.reserveCapacity(mesh.vertices.count * 72 + mesh.triangles.count * 56 + 1024)

        xml += "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        xml += "<model xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" unit=\"millimeter\">\n"
        xml += "  <metadata name=\"Title\" preserve=\"1\">\(name)</metadata>\n"
        xml += "  <metadata name=\"Application\" preserve=\"1\">\(application)</metadata>\n"
        xml += "  <metadata name=\"CreationDate\" preserve=\"1\">\(timestamp(created))</metadata>\n"
        xml += "  <resources>\n"
        xml += "    <basematerials id=\"1\">\n"
        xml += "      <base name=\"Default\" displaycolor=\"\(defaultColor)\"/>\n"
        xml += "    </basematerials>\n"
        xml += "    <object id=\"2\" name=\"\(name)\" type=\"model\" pid=\"1\" pindex=\"0\">\n"
        xml += "      <mesh>\n"
        xml += "        <vertices>\n"
        for vertex in mesh.vertices {
            xml += "          <vertex x=\"\(vertex.x)\" y=\"\(vertex.y)\" z=\"\(vertex.z)\"/>\n"
        }
        xml += "        </vertices>\n"
        xml += "        <triangles>\n"
        for triangle in mesh.triangles {
            xml += "          <triangle v1=\"\(triangle.a)\" v2=\"\(triangle.b)\" v3=\"\(triangle.c)\"/>\n"
        }
        xml += "        </triangles>\n"
        xml += "      </mesh>\n"
        xml += "    </object>\n"
        xml += "  </resources>\n"
        xml += "  <build>\n"
        xml += "    <item objectid=\"2\"/>\n"
        xml += "  </build>\n"
        xml += "</model>\n"
        return xml
    }

    private static let timestampFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(identifier: "UTC")
        formatter.dateFormat = "yyyy-MM-dd'T'HH:mm:ss'Z'"
        return formatter
    }()

    private static func timestamp(_ date: Date) -> String {
        timestampFormatter.string(from: date)
    }

    private static func escaped(_ text: String) -> String {
        var out = ""
        out.reserveCapacity(text.count)
        for character in text {
            switch character {
            case "&": out += "&amp;"
            case "<": out += "&lt;"
            case ">": out += "&gt;"
            case "\"": out += "&quot;"
            case "'": out += "&apos;"
            default: out.append(character)
            }
        }
        return out
    }
}

extension Pipeline {
    @discardableResult
    public func export3MF(
        source: String, language: DocumentLanguage, title: String, to url: URL,
        created: Date = Date()
    ) throws -> ThreeMFExport {
        let render = try render(
            source: source, language: language,
            tessellationDeg: Pipeline.exportTessellationDeg)
        let export = try ThreeMF.write(render.mesh, title: title, created: created)
        try export.data.write(to: url, options: .atomic)
        return ThreeMFExport(
            data: export.data, triangles: export.triangles,
            degradations: export.degradations + render.degradations,
            diagnostics: render.diagnostics)
    }
}
