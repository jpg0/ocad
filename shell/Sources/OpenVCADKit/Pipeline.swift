import Foundation

public struct Render {
    public let mesh: Mesh
    public let fidelity: String
    public let degradations: [String]
    public let backend: String?

    public var isAnalytic: Bool { fidelity == "analytic" }
}

public enum OpenVCADError: Error, CustomStringConvertible {
    case model(phase: String, message: String)
    case openSCAD(message: String)

    public var description: String {
        switch self {
        case .model(let phase, let message):
            return "\(phase): \(message)"
        case .openSCAD(let message):
            return "OpenSCAD: \(message)"
        }
    }
}

public final class Pipeline {
    private let engine: EngineClient
    private let kernel: KernelClient
    private let importer: ScadImporter

    public var kernelBackend: String?

    public static let previewTessellationDeg = 15.0
    public static let exportTessellationDeg = 2.0

    public init(
        engineBinary: URL, libDirectory: URL, kernelBinary: URL, scadBinary: URL
    ) throws {
        engine = try EngineClient(engineBinary: engineBinary, libDirectory: libDirectory)
        kernel = KernelClient(binary: kernelBinary)
        importer = ScadImporter(binary: scadBinary)
    }

    public func render(
        source: String, language: DocumentLanguage, deadlineMS: Int = 2000,
        tessellationDeg: Double = Pipeline.previewTessellationDeg
    ) throws -> Render {
        let requestJSON: String
        switch language {
        case .openvcad:
            switch try engine.evaluate(
                model: source, deadlineMS: deadlineMS, tessellationDeg: tessellationDeg)
            {
            case .diagnostic(let diagnostic):
                throw OpenVCADError.model(phase: diagnostic.phase, message: diagnostic.message)
            case .request(let json):
                requestJSON = json
            }
        case .openscad:
            do {
                requestJSON = try importer.toRequest(source: source, tessellationDeg: tessellationDeg)
            } catch let error as ScadImportError {
                throw OpenVCADError.openSCAD(message: error.description)
            }
        }

        let stl = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-\(UUID().uuidString).stl")
        defer { try? FileManager.default.removeItem(at: stl) }
        let result = try kernel.run(requestJSON: requestJSON, stlURL: stl, backend: kernelBackend)
        return Render(
            mesh: result.mesh,
            fidelity: result.summary.fidelity,
            degradations: result.summary.degradations.map(\.message),
            backend: result.summary.backend)
    }

    public func render(
        model: String, deadlineMS: Int = 2000,
        tessellationDeg: Double = Pipeline.previewTessellationDeg
    ) throws -> Render {
        try render(
            source: model, language: .openvcad, deadlineMS: deadlineMS,
            tessellationDeg: tessellationDeg)
    }

    public func close() { engine.close() }

    public func kernelBackends() -> KernelBackends? {
        try? kernel.availableBackends()
    }

    @discardableResult
    public func exportSTL(
        source: String, language: DocumentLanguage, to url: URL
    ) throws -> Mesh {
        let render = try render(
            source: source, language: language,
            tessellationDeg: Pipeline.exportTessellationDeg)
        try render.mesh.binarySTL().write(to: url, options: .atomic)
        return render.mesh
    }

    @discardableResult
    public func exportSTL(model: String, to url: URL) throws -> Mesh {
        try exportSTL(source: model, language: .openvcad, to: url)
    }
}
