import Foundation

public enum StepImport {
    public static func wrapperModel(for url: URL) -> String {
        let escaped = url.standardizedFileURL.path
            .replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\"", with: "\\\"")
            .replacingOccurrences(of: "\n", with: "\\n")
            .replacingOccurrences(of: "\r", with: "\\r")
            .replacingOccurrences(of: "\t", with: "\\t")
        return "import_step \"\(escaped)\"\n"
    }

    public static func suggestedDocumentName(for url: URL) -> String {
        url.deletingPathExtension().lastPathComponent + ".ocad"
    }
}
