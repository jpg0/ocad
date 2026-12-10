import Foundation

public struct KernelSummary: Decodable, Equatable {
    public let fidelity: String
    public let triangles: Int
    public let whyNotBrep: String?
    public let degradations: [Degradation]
    public let backend: String?

    enum CodingKeys: String, CodingKey {
        case fidelity, triangles, degradations, backend
        case whyNotBrep = "why_not_brep"
    }
}

public struct KernelBackends: Decodable, Equatable {
    public let backends: [String]
    public let defaultBackend: String

    enum CodingKeys: String, CodingKey {
        case backends
        case defaultBackend = "default"
    }
}

extension KernelBackends {
    public static let occtRebuildCommand =
        "CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build -p kernel-host --features occt-builtin"

    public var missingOcctNotice: String? {
        guard !backends.contains("occt") else { return nil }
        return """
            this kernel-host was built without the OpenCascade backend, so Models that need it (2D \
            shapes, extrusions, offsets and the rest) will not render. Rebuild it with \
            `\(Self.occtRebuildCommand)`.
            """
    }

    public func resolvedBackend(selected: String?) -> String {
        if let selected, backends.contains(selected) { return selected }
        return defaultBackend
    }
}

public struct Degradation: Decodable, Equatable {
    public let kind: String
    public let message: String
    public let wrongGeometry: Bool

    enum CodingKeys: String, CodingKey {
        case kind, message
        case wrongGeometry = "wrong_geometry"
    }
}

public struct KernelResult {
    public let summary: KernelSummary
    public let mesh: Mesh
}

public enum KernelError: Error, CustomStringConvertible {
    case failed(String)
    case badSummary(String)

    public var description: String {
        switch self {
        case .failed(let message): return "the Kernel failed: \(message)"
        case .badSummary(let message): return "unreadable Kernel summary: \(message)"
        }
    }
}

public final class KernelClient {
    private let binary: URL

    public init(binary: URL) { self.binary = binary }

    public func run(requestJSON: String, stlURL: URL, backend: String? = nil) throws -> KernelResult {
        let out = try invoke(requestJSON: requestJSON, arguments: [stlURL.path], backend: backend)
        let summary = try decodeSummary(from: out)
        let stl = try Data(contentsOf: stlURL)
        return KernelResult(summary: summary, mesh: try Mesh(binarySTL: stl))
    }

    public func runSTEP(
        requestJSON: String, stepURL: URL, backend: String? = nil
    ) throws -> KernelSummary {
        let out = try invoke(
            requestJSON: requestJSON, arguments: [stepURL.path, "--step"], backend: backend)
        return try decodeSummary(from: out)
    }

    private func decodeSummary(from out: Data) throws -> KernelSummary {
        let text = String(decoding: out, as: UTF8.self)
        for line in text.split(whereSeparator: \.isNewline) {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed.hasPrefix("{"),
                let summary = try? JSONDecoder().decode(
                    KernelSummary.self, from: Data(trimmed.utf8))
            {
                return summary
            }
        }
        throw KernelError.badSummary(text)
    }

    private func invoke(
        requestJSON: String, arguments: [String], backend: String?
    ) throws -> Data {
        let process = Process()
        process.executableURL = binary
        var args = arguments
        if let backend { args.append(contentsOf: ["--backend", backend]) }
        process.arguments = args
        let stdinPipe = Pipe(), stdoutPipe = Pipe(), stderrPipe = Pipe()
        process.standardInput = stdinPipe
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe
        try process.run()
        stdinPipe.fileHandleForWriting.write(Data(requestJSON.utf8))
        try? stdinPipe.fileHandleForWriting.close()
        let out = stdoutPipe.fileHandleForReading.readDataToEndOfFile()
        let err = stderrPipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw KernelError.failed(String(decoding: err, as: UTF8.self))
        }
        return out
    }

    public func availableBackends() throws -> KernelBackends {
        let process = Process()
        process.executableURL = binary
        process.arguments = ["--backends"]
        let stdoutPipe = Pipe(), stderrPipe = Pipe()
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe
        try process.run()
        let out = stdoutPipe.fileHandleForReading.readDataToEndOfFile()
        let err = stderrPipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else {
            throw KernelError.failed(String(decoding: err, as: UTF8.self))
        }
        guard let backends = try? JSONDecoder().decode(KernelBackends.self, from: out) else {
            throw KernelError.badSummary(String(decoding: out, as: UTF8.self))
        }
        return backends
    }
}
