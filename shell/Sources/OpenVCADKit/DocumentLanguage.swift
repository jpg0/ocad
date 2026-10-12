import Foundation

public enum DocumentLanguage: String, CaseIterable, Equatable {
    case openvcad
    case openscad

    public var fileExtension: String {
        switch self {
        case .openvcad: return ModelFile.fileExtension
        case .openscad: return "scad"
        }
    }

    public var displayName: String {
        switch self {
        case .openvcad: return "OpenVCAD"
        case .openscad: return "OpenSCAD"
        }
    }

    public var defaultName: String { "Untitled.\(fileExtension)" }

    public static func of(_ url: URL?) -> DocumentLanguage {
        guard let ext = url?.pathExtension.lowercased(), !ext.isEmpty else { return .openvcad }
        return ext == "scad" ? .openscad : .openvcad
    }
}
