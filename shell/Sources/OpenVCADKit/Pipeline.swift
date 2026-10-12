import Foundation

/// What a Model renders to: the Mesh, plus whether the Kernel kept a B-rep and
/// any degradations it reported (ADR-0005). The Shell shows the fidelity, so a
/// silently-meshed result is visible.
public struct Render {
    public let mesh: Mesh
    public let fidelity: String
    public let degradations: [String]

    public var isAnalytic: Bool { fidelity == "analytic" }
}

public enum OpenVCADError: Error, CustomStringConvertible {
    case model(phase: String, message: String)

    public var description: String {
        switch self {
        case .model(let phase, let message):
            return "\(phase): \(message)"
        }
    }
}

/// The whole Shell pipeline, minus the Shell: Model source -> Engine (warm) ->
/// Geometry tree -> Kernel -> Mesh. No AppKit, so it runs in tests headlessly.
public final class Pipeline {
    private let engine: EngineClient
    private let kernel: KernelClient

    /// Tessellation tolerances in degrees (CONTEXT.md, *Tessellation quality*):
    /// a coarse preview that keeps edits snappy, and a finer export whose facets
    /// a slicer can print. Both go to the same Engine; only the number differs.
    public static let previewTessellationDeg = 15.0
    public static let exportTessellationDeg = 2.0

    public init(engineBinary: URL, libDirectory: URL, kernelBinary: URL) throws {
        engine = try EngineClient(engineBinary: engineBinary, libDirectory: libDirectory)
        kernel = KernelClient(binary: kernelBinary)
    }

    public func render(
        model: String, deadlineMS: Int = 2000,
        tessellationDeg: Double = Pipeline.previewTessellationDeg
    ) throws -> Render {
        switch try engine.evaluate(
            model: model, deadlineMS: deadlineMS, tessellationDeg: tessellationDeg)
        {
        case .diagnostic(let diagnostic):
            throw OpenVCADError.model(phase: diagnostic.phase, message: diagnostic.message)
        case .request(let requestJSON):
            let stl = FileManager.default.temporaryDirectory
                .appendingPathComponent("openvcad-\(UUID().uuidString).stl")
            defer { try? FileManager.default.removeItem(at: stl) }
            let result = try kernel.run(requestJSON: requestJSON, stlURL: stl)
            return Render(
                mesh: result.mesh,
                fidelity: result.summary.fidelity,
                degradations: result.summary.degradations.map(\.message))
        }
    }

    public func close() { engine.close() }

    /// Render the Model at *export* quality and write it as binary STL.
    ///
    /// Export is finer than the preview (CONTEXT.md, *Tessellation quality*), and
    /// the caller supplies the destination; the Mesh written is returned so the
    /// caller can report it. This is the Shell's one export entry point, so the
    /// behavior lives here — testable headlessly — rather than in the UI.
    @discardableResult
    public func exportSTL(model: String, to url: URL) throws -> Mesh {
        let render = try render(model: model, tessellationDeg: Pipeline.exportTessellationDeg)
        try render.mesh.binarySTL().write(to: url, options: .atomic)
        return render.mesh
    }
}
