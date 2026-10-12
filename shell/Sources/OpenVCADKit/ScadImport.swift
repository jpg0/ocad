import Foundation

public enum ScadImportError: Error, CustomStringConvertible {
    case failed(String)

    public var description: String {
        switch self {
        case .failed(let message): return message
        }
    }
}

public final class ScadImporter {
    private let binary: URL

    public init(binary: URL) { self.binary = binary }

    public func toModel(scadFile: URL) throws -> String {
        try string(run(arguments: [scadFile.path, "--to", "ml"]))
    }

    public func toModel(source: String, baseDirectory: URL? = nil) throws -> String {
        try string(run(arguments: stdinArguments(baseDirectory: baseDirectory, format: "ml"),
                       source: source))
    }

    public func toRequest(
        source: String, baseDirectory: URL? = nil, tessellationDeg: Double = 15.0
    ) throws -> String {
        try string(run(
            arguments: stdinArguments(baseDirectory: baseDirectory, format: "json")
                + ["--deg", String(tessellationDeg)],
            source: source))
    }

    private func stdinArguments(baseDirectory: URL?, format: String) -> [String] {
        var arguments = ["-", "--to", format]
        if let baseDirectory { arguments += ["--base-dir", baseDirectory.path] }
        return arguments
    }

    private func run(arguments: [String], source: String? = nil) throws -> Data {
        guard FileManager.default.isExecutableFile(atPath: binary.path) else {
            throw ScadImportError.failed(
                "the OpenSCAD importer is not built at \(binary.path) — run `cargo build -p scad-import`")
        }
        let process = Process()
        process.executableURL = binary
        process.arguments = arguments
        let out = Pipe(), err = Pipe()
        process.standardOutput = out
        process.standardError = err
        var stdinPipe: Pipe?
        if source != nil {
            let pipe = Pipe()
            stdinPipe = pipe
            process.standardInput = pipe
        }
        try process.run()
        if let source, let stdinPipe {
            stdinPipe.fileHandleForWriting.write(Data(source.utf8))
            try? stdinPipe.fileHandleForWriting.close()
        }
        let outData = out.fileHandleForReading.readDataToEndOfFile()
        let errData = err.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            let message = String(decoding: errData, as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            throw ScadImportError.failed(
                message.isEmpty ? "the importer failed with no message" : message)
        }
        return outData
    }

    private func string(_ data: Data) -> String { String(decoding: data, as: UTF8.self) }
}
