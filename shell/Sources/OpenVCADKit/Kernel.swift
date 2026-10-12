import Foundation

/// The Kernel's fidelity for a rendered Model (ADR-0005): `analytic` when the
/// B-rep survived, down to `triangle-soup`/`mesh-only` when a boolean degraded.
public struct KernelSummary: Decodable, Equatable {
    public let fidelity: String
    public let triangles: Int
    public let whyNotBrep: String?
    public let degradations: [Degradation]

    enum CodingKeys: String, CodingKey {
        case fidelity, triangles, degradations
        case whyNotBrep = "why_not_brep"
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

/// Runs the Kernel helper once per request: a whole Geometry tree in, an STL out
/// (ADR-0002). The Kernel is one-shot by design; the Engine is what stays warm.
public final class KernelClient {
    private let binary: URL

    public init(binary: URL) { self.binary = binary }

    public func run(requestJSON: String, stlURL: URL) throws -> KernelResult {
        let process = Process()
        process.executableURL = binary
        process.arguments = [stlURL.path]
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
        guard let summary = try? JSONDecoder().decode(KernelSummary.self, from: out) else {
            throw KernelError.badSummary(String(decoding: out, as: UTF8.self))
        }
        let stl = try Data(contentsOf: stlURL)
        return KernelResult(summary: summary, mesh: try Mesh(binarySTL: stl))
    }
}
