public enum RenderQuality: String, CaseIterable, Equatable {
    case preview
    case exact

    public var tessellationDeg: Double {
        switch self {
        case .preview: return Pipeline.previewTessellationDeg
        case .exact: return Pipeline.exportTessellationDeg
        }
    }
}

public enum TessellationPreset: Double, CaseIterable, Equatable {
    case coarse = 20.0
    case medium = 7.0
    case fine = 2.0

    public var label: String {
        switch self {
        case .coarse: return "20°"
        case .medium: return "7°"
        case .fine: return "2°"
        }
    }

    public var deg: Double { rawValue }
}
