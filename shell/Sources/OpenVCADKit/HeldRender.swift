public struct HeldRender: Equatable {
    public let status: RenderStatus

    public init(_ render: Render, milliseconds: Double) {
        status = RenderStatus(render, quality: .exact, milliseconds: milliseconds)
    }

    public static func isAvailable(mesh: Mesh?, held: HeldRender?) -> Bool {
        guard let mesh, !mesh.triangles.isEmpty else { return false }
        return held == nil
    }

    public static func reusesHeldMesh(_ held: HeldRender?) -> Bool { held != nil }
}

public enum HeldRenderEvent: CaseIterable, Equatable {
    case edit
    case reload
    case tabSwitch
    case backendChange
    case tabClose
    case cameraMove
    case viewPreset
    case viewAll
    case projectionChange
    case axesToggle
    case orientationToggle
    case save
    case export

    public var clearsHeldRender: Bool {
        switch self {
        case .edit, .reload, .backendChange, .tabClose:
            return true
        case .tabSwitch, .cameraMove, .viewPreset, .viewAll, .projectionChange, .axesToggle,
            .orientationToggle, .save, .export:
            return false
        }
    }
}
