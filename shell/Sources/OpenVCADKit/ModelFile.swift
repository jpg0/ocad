import Foundation

/// Reading and writing a Model's source.
///
/// A Model is an OCaml program (CONTEXT.md, *Model*), and lives on disk as an
/// OpenVCAD file — `.ocad`, UTF-8 encoded — the way OpenSCAD uses `.scad`. The
/// contents are still ordinary OCaml source, so nothing about evaluation
/// changes; only the extension marks it as a Model. AppKit-free and testable
/// (ADR-0011, ADR-0012).
public enum ModelFile {
    public enum Failure: Error, CustomStringConvertible {
        case notUTF8(URL)

        public var description: String {
            switch self {
            case .notUTF8(let url):
                return "\(url.lastPathComponent) is not UTF-8 text"
            }
        }
    }

    /// A Model's extension.
    public static let fileExtension = "ocad"

    /// What a new, unsaved Model is called.
    public static let defaultName = "Untitled.\(fileExtension)"

    public static func read(_ url: URL) throws -> String {
        let data = try Data(contentsOf: url)
        guard let source = String(data: data, encoding: .utf8) else {
            throw Failure.notUTF8(url)
        }
        return source
    }

    public static func write(_ source: String, to url: URL) throws {
        try Data(source.utf8).write(to: url, options: .atomic)
    }
}
