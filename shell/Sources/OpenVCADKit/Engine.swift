import Foundation

/// A byte-oriented reader over a `FileHandle`, so we can read a header line and
/// then exactly N payload bytes without losing the rest of the stream.
final class FDReader {
    private let handle: FileHandle
    private var buffer = Data()

    init(_ handle: FileHandle) { self.handle = handle }

    private func fill() -> Bool {
        // `availableData` returns as soon as any bytes are available (and empty
        // at EOF); `read(upToCount:)` blocks for the full count on a pipe.
        let chunk = handle.availableData
        if chunk.isEmpty { return false }
        buffer.append(chunk)
        return true
    }

    func readLine() -> String? {
        while true {
            if let idx = buffer.firstIndex(of: 0x0A) {
                let line = buffer[buffer.startIndex..<idx]
                buffer.removeSubrange(buffer.startIndex...idx)
                return String(decoding: line, as: UTF8.self)
            }
            if !fill() { return nil }
        }
    }

    func readN(_ n: Int) -> Data? {
        while buffer.count < n {
            if !fill() { return nil }
        }
        let head = buffer.prefix(n)
        buffer.removeFirst(n)
        return Data(head)
    }
}

/// Temporary diagnostics, enabled with OPENVCAD_DEBUG.
func debugLog(_ message: String) {
    if ProcessInfo.processInfo.environment["OPENVCAD_DEBUG"] != nil {
        FileHandle.standardError.write(Data(("kit: " + message + "\n").utf8))
    }
}

/// The Engine's answer to one edit: either a Geometry-tree `request` (JSON), or
/// a structured `diagnostic` (ADR-0010) — never a crash.
public enum EvalResult {
    case request(String)
    case diagnostic(Diagnostic)
}

/// `{ "ok": false, "phase": ..., "message": ... }` from the Engine.
public struct Diagnostic: Decodable, Equatable {
    public let phase: String
    public let message: String
}

public enum EngineError: Error, CustomStringConvertible {
    case closed
    case protocolIssue(String)

    public var description: String {
        switch self {
        case .closed: return "the Engine closed the connection"
        case .protocolIssue(let header): return "unexpected Engine header: \(header)"
        }
    }
}

/// A warm, long-lived Engine pool (ADR-0010). Spawns `serve` once and speaks its
/// framed protocol; a Model edit is a `evaluate` call.
public final class EngineClient {
    private let process = Process()
    private let input: FileHandle
    private let reader: FDReader
    private var nextID = 1

    public init(engineBinary: URL, libDirectory: URL, poolSize: Int = 2, maxEvals: Int = 100) throws {
        process.executableURL = engineBinary
        process.arguments = [libDirectory.path, String(poolSize), String(maxEvals)]
        let stdinPipe = Pipe(), stdoutPipe = Pipe()
        process.standardInput = stdinPipe
        process.standardOutput = stdoutPipe
        process.standardError = FileHandle.nullDevice
        try process.run()
        input = stdinPipe.fileHandleForWriting
        reader = FDReader(stdoutPipe.fileHandleForReading)
    }

    private func send(_ header: String, payload: Data = Data()) {
        debugLog("send: \(header) (+\(payload.count) bytes)")
        input.write(Data((header + "\n").utf8))
        if !payload.isEmpty { input.write(payload) }
        debugLog("send: flushed")
    }

    /// Evaluate a Model, asking the Engine for a request tessellated at
    /// `tessellationDeg` (CONTEXT.md, *Tessellation quality*): the caller picks a
    /// coarse preview or a fine export, and one warm Engine serves both.
    public func evaluate(
        model: String, deadlineMS: Int = 2000, tessellationDeg: Double = 15.0
    ) throws -> EvalResult {
        let id = nextID
        nextID += 1
        let payload = Data(model.utf8)
        send("EVAL \(id) \(deadlineMS) \(tessellationDeg) \(payload.count)", payload: payload)

        guard let header = reader.readLine() else { throw EngineError.closed }
        debugLog("recv: \(header)")
        let parts = header.split(separator: " ").map(String.init)
        guard parts.count >= 3, let length = Int(parts[2]) else {
            throw EngineError.protocolIssue(header)
        }
        guard let body = reader.readN(length) else { throw EngineError.closed }
        let text = String(decoding: body, as: UTF8.self)
        if parts[0] == "OK" { return .request(text) }
        let diagnostic = (try? JSONDecoder().decode(Diagnostic.self, from: body))
            ?? Diagnostic(phase: "engine", message: text)
        return .diagnostic(diagnostic)
    }

    public func close() {
        try? input.close()
        if process.isRunning { process.terminate() }
    }

    deinit { close() }
}
