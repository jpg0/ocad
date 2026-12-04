import Foundation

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

    public static let fileExtension = "ocad"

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
