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
