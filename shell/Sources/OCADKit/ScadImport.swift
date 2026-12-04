import Foundation

public struct ScadOutput {
    public let text: String
    public let diagnostics: [DiagnosticItem]

    public init(text: String, diagnostics: [DiagnosticItem]) {
        self.text = text
        self.diagnostics = diagnostics
    }
}

public enum ScadImportError: Error, CustomStringConvertible {
    case failed(String, [DiagnosticItem])
    case diagnostic(DiagnosticEvent, [DiagnosticItem])

    public var description: String {
        switch self {
        case .failed(let text, _):
            return text
        case .diagnostic(let event, _):
            let position = event.position ?? SourcePosition(line: 0, col: 0)
            return "scad-import: \(event.phase ?? "eval") error at line \(position.line), "
                + "column \(position.col): \(event.message)"
        }
    }

    public var message: String {
        switch self {
        case .failed(let text, _): return text
        case .diagnostic(let event, _): return event.message
        }
    }

    public var position: SourcePosition? {
        switch self {
        case .failed: return nil
        case .diagnostic(let event, _): return event.position
        }
    }

    public var diagnostics: [DiagnosticItem] {
        switch self {
        case .failed(_, let diagnostics): return diagnostics
        case .diagnostic(_, let diagnostics): return diagnostics
        }
    }
}

private final class PipeCollector {
    private let handle: FileHandle
    private let limit: Int?
    private let lock = NSLock()
    private var data = Data()

    init(_ handle: FileHandle, limit: Int? = nil) {
        self.handle = handle
        self.limit = limit
    }

    func readToEnd() {
        while true {
            let chunk = handle.availableData
            if chunk.isEmpty { break }
            store(chunk)
        }
    }

    func store(_ chunk: Data) {
        lock.lock()
        defer { lock.unlock() }
        guard let limit else {
            data.append(chunk)
            return
        }
        guard data.count < limit else { return }
        data.append(chunk.prefix(limit - data.count))
    }

    var contents: Data {
        lock.lock()
        defer { lock.unlock() }
        return data
    }
}

public final class ScadImporter {
    private let binary: URL

    public init(binary: URL) { self.binary = binary }

    public func toModel(scadFile: URL) throws -> String {
        try run(arguments: [scadFile.path, "--to", "ml", "--diagnostics", "json"]).text
    }

    public func model(source: String, baseDirectory: URL? = nil) throws -> ScadOutput {
        try run(
            arguments: stdinArguments(baseDirectory: baseDirectory, format: "ml"), source: source)
    }

    public func toModel(source: String, baseDirectory: URL? = nil) throws -> String {
        try model(source: source, baseDirectory: baseDirectory).text
    }

    public func request(
        source: String, baseDirectory: URL? = nil, tessellationDeg: Double = 15.0
    ) throws -> ScadOutput {
        try run(
            arguments: stdinArguments(baseDirectory: baseDirectory, format: "json")
                + ["--deg", String(tessellationDeg)],
            source: source)
    }

    public func toRequest(
        source: String, baseDirectory: URL? = nil, tessellationDeg: Double = 15.0
    ) throws -> String {
        try request(
            source: source, baseDirectory: baseDirectory, tessellationDeg: tessellationDeg
        ).text
    }

    private func stdinArguments(baseDirectory: URL?, format: String) -> [String] {
        var arguments = ["-", "--to", format, "--diagnostics", "json"]
        if let baseDirectory { arguments += ["--base-dir", baseDirectory.path] }
        return arguments
    }

    private func run(arguments: [String], source: String? = nil) throws -> ScadOutput {
        guard FileManager.default.isExecutableFile(atPath: binary.path) else {
            throw ScadImportError.failed(
                "the OpenSCAD importer is not built at \(binary.path) — run `cargo build -p scad-import`",
                [])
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
        let stdout = PipeCollector(out.fileHandleForReading)
        let raw = PipeCollector(err.fileHandleForReading, limit: Console.messageBytesPerRenderCap)
        let diagnostics = DiagnosticStream()
        let readers = DispatchGroup()
        readers.enter()
        DispatchQueue.global().async {
            stdout.readToEnd()
            readers.leave()
        }
        readers.enter()
        DispatchQueue.global().async {
            ScadImporter.drain(err.fileHandleForReading, into: diagnostics, keeping: raw)
            readers.leave()
        }
        readers.wait()
        process.waitUntilExit()

        let items = diagnostics.items
        guard process.terminationStatus == 0 else {
            if let event = items.compactMap(\.event).last(where: { $0.kind == .error }) {
                throw ScadImportError.diagnostic(event, items)
            }
            let text = String(decoding: raw.contents, as: UTF8.self)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            throw ScadImportError.failed(
                text.isEmpty ? "the importer failed with no message" : text, items)
        }
        return ScadOutput(text: String(decoding: stdout.contents, as: UTF8.self), diagnostics: items)
    }

    private static func drain(
        _ handle: FileHandle, into diagnostics: DiagnosticStream, keeping raw: PipeCollector
    ) {
        while true {
            let chunk = handle.availableData
            if chunk.isEmpty { break }
            raw.store(chunk)
            diagnostics.consume(chunk)
        }
        diagnostics.finish()
    }
}
