import Foundation

public struct RenderStatus: Equatable {
    public let quality: RenderQuality
    public let text: String
    public let isDegraded: Bool

    public init(
        quality: RenderQuality, milliseconds: Double, triangles: Int, fidelity: String,
        degradations: [String], backend: String?
    ) {
        self.quality = quality
        var line = String(
            format: "%@ · %.0f ms · %d triangles · %@", quality.rawValue, milliseconds, triangles,
            fidelity == "analytic" ? "analytic" : "fidelity \(fidelity)")
        if let backend { line += " · \(RenderStatus.backendTitle(backend))" }
        if !degradations.isEmpty {
            line += " · degraded: " + degradations.joined(separator: "; ")
        }
        text = line
        isDegraded = fidelity != "analytic" || !degradations.isEmpty
    }

    public init(_ render: Render, quality: RenderQuality, milliseconds: Double) {
        self.init(
            quality: quality, milliseconds: milliseconds, triangles: render.mesh.triangles.count,
            fidelity: render.fidelity, degradations: render.degradations, backend: render.backend)
    }

    public static func backendTitle(_ backend: String) -> String {
        switch backend {
        case "occt": return "OpenCascade"
        case "vcad": return "vcad"
        default: return backend
        }
    }
}
