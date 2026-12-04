import Foundation

public enum DocumentLanguage: String, CaseIterable, Equatable {
    case ocad
    case openscad

    public var fileExtension: String {
        switch self {
        case .ocad: return ModelFile.fileExtension
        case .openscad: return "scad"
        }
    }

    public var displayName: String {
        switch self {
        case .ocad: return "OCAD"
        case .openscad: return "OpenSCAD"
        }
    }

    public var defaultName: String { "Untitled.\(fileExtension)" }

    public static func of(_ url: URL?) -> DocumentLanguage {
        guard let ext = url?.pathExtension.lowercased(), !ext.isEmpty else { return .ocad }
        return ext == "scad" ? .openscad : .ocad
    }
}
