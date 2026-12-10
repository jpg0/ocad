import Foundation

public struct Render {
    public let mesh: Mesh
    public let fidelity: String
    public let degradations: [String]
    public let degradationDetails: [Degradation]
    public let backend: String?
    public let diagnostics: [DiagnosticItem]

    public var isAnalytic: Bool { fidelity == "analytic" }

    public init(
        mesh: Mesh, fidelity: String, degradations: [String],
        degradationDetails: [Degradation] = [], backend: String?,
        diagnostics: [DiagnosticItem] = []
    ) {
        self.mesh = mesh
        self.fidelity = fidelity
        self.degradations = degradations
        self.degradationDetails = degradationDetails
        self.backend = backend
        self.diagnostics = diagnostics
    }
}

public enum OCADError: Error, CustomStringConvertible {
    case model(phase: String, message: String)
    case openSCAD(message: String, diagnostics: [DiagnosticItem] = [])

    public var diagnostics: [DiagnosticItem] {
        switch self {
        case .model:
            return []
        case .openSCAD(_, let diagnostics):
            return diagnostics
        }
    }

    public var description: String {
        switch self {
        case .model(let phase, let message):
            return "\(phase): \(message)"
        case .openSCAD(let message, _):
            return "OpenSCAD: \(message)"
        }
    }
}

extension Error {
    public var diagnostics: [DiagnosticItem] {
        if let error = self as? OCADError { return error.diagnostics }
        if let error = self as? ScadImportError { return error.diagnostics }
        return []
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
        let (requestJSON, diagnostics) = try evaluateRequestJSON(
            source: source, language: language, deadlineMS: deadlineMS,
            tessellationDeg: tessellationDeg)
        let stl = FileManager.default.temporaryDirectory
            .appendingPathComponent("ocad-\(UUID().uuidString).stl")
        defer { try? FileManager.default.removeItem(at: stl) }
        let result = try kernel.run(requestJSON: requestJSON, stlURL: stl, backend: kernelBackend)
        return Render(
            mesh: result.mesh,
            fidelity: result.summary.fidelity,
            degradations: result.summary.degradations.map(\.message),
            degradationDetails: result.summary.degradations,
            backend: result.summary.backend,
            diagnostics: diagnostics)
    }

    private func evaluateRequestJSON(
        source: String, language: DocumentLanguage, deadlineMS: Int,
        tessellationDeg: Double
    ) throws -> (requestJSON: String, diagnostics: [DiagnosticItem]) {
        switch language {
        case .ocad:
            switch try engine.evaluate(
                model: source, deadlineMS: deadlineMS, tessellationDeg: tessellationDeg)
            {
            case .diagnostic(let diagnostic):
                throw OCADError.model(phase: diagnostic.phase, message: diagnostic.message)
            case .request(let json):
                return (json, [])
            }
        case .openscad:
            do {
                let output = try importer.request(
                    source: source, tessellationDeg: tessellationDeg)
                return (output.text, output.diagnostics)
            } catch let error as ScadImportError {
                throw OCADError.openSCAD(message: error.description, diagnostics: error.diagnostics)
            }
        }
    }

    public func render(
        model: String, deadlineMS: Int = 2000,
        tessellationDeg: Double = Pipeline.previewTessellationDeg
    ) throws -> Render {
        try render(
            source: model, language: .ocad, deadlineMS: deadlineMS,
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
        try exportSTL(source: model, language: .ocad, to: url)
    }

    @discardableResult
    public func exportSTL(mesh: Mesh, to url: URL) throws -> Mesh {
        try mesh.binarySTL().write(to: url, options: .atomic)
        return mesh
    }

    @discardableResult
    public func exportSTEP(
        source: String, language: DocumentLanguage, deadlineMS: Int = 2000, to url: URL
    ) throws -> KernelSummary {
        let (requestJSON, _) = try evaluateRequestJSON(
            source: source, language: language, deadlineMS: deadlineMS,
            tessellationDeg: Pipeline.exportTessellationDeg)
        return try kernel.runSTEP(requestJSON: requestJSON, stepURL: url, backend: kernelBackend)
    }

    @discardableResult
    public func exportSTEP(model: String, to url: URL) throws -> KernelSummary {
        try exportSTEP(source: model, language: .ocad, to: url)
    }
}
