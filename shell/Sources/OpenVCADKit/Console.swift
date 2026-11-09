import Foundation

public enum ConsoleSeverity: String, Equatable {
    case error
    case warning
    case info
}

public enum ConsoleSource: String, Equatable {
    case frontEnd
    case engine
    case kernel
    case shell
}

public struct ConsoleEntry: Equatable {
    public let severity: ConsoleSeverity
    public let source: ConsoleSource
    public let position: SourcePosition?
    public let message: String
    public let documentName: String
    public let sequence: Int

    public init(
        severity: ConsoleSeverity, source: ConsoleSource, position: SourcePosition?, message: String,
        documentName: String, sequence: Int
    ) {
        self.severity = severity
        self.source = source
        self.position = position
        self.message = message
        self.documentName = documentName
        self.sequence = sequence
    }

    public func sequenced(_ sequence: Int) -> ConsoleEntry {
        ConsoleEntry(
            severity: severity, source: source, position: position, message: message,
            documentName: documentName, sequence: sequence)
    }

    public var location: String? {
        guard let position else { return nil }
        return "line \(position.line), column \(position.col)"
    }

    public var displayText: String {
        var parts: [String] = []
        if !documentName.isEmpty { parts.append(documentName) }
        if let location { parts.append(location) }
        parts.append(message)
        return parts.joined(separator: " · ")
    }
}

public final class Console {
    public static let entriesPerRenderCap = 1000
    public static let messageBytesPerRenderCap = 256 * 1024

    public static let truncationMessage =
        "output truncated: the front-end produced more than \(entriesPerRenderCap) entries or "
        + "\(messageBytesPerRenderCap / 1024) KiB of message text for one render"

    private var stored: [ConsoleEntry] = []
    private var nextSequence = 1

    public init() {}

    public var entries: [ConsoleEntry] { stored }

    public var isEmpty: Bool { stored.isEmpty }

    public func append(_ entry: ConsoleEntry) {
        stored.append(entry.sequenced(nextSequence))
        nextSequence += 1
    }

    public func append(contentsOf new: [ConsoleEntry]) {
        let (kept, truncated) = Console.capped(new)
        for entry in kept { append(entry) }
        guard truncated else { return }
        append(Console.truncationEntry(documentName: new.last?.documentName ?? ""))
    }

    public func clear() { stored.removeAll() }

    private static func capped(_ entries: [ConsoleEntry]) -> ([ConsoleEntry], Bool) {
        var kept: [ConsoleEntry] = []
        var bytes = 0
        for entry in entries {
            let size = entry.message.utf8.count
            guard kept.count < entriesPerRenderCap, bytes + size <= messageBytesPerRenderCap else {
                return (kept, true)
            }
            kept.append(entry)
            bytes += size
        }
        return (kept, false)
    }
}

extension Console {
    public static func entries(
        diagnostics: [DiagnosticItem], documentName: String
    ) -> [ConsoleEntry] {
        var (entries, truncated) = frontEnd(diagnostics, documentName: documentName)
        if truncated { entries.append(truncationEntry(documentName: documentName)) }
        return entries
    }

    public static func entries(
        fidelity: String, degradations: [Degradation], diagnostics: [DiagnosticItem],
        documentName: String
    ) -> [ConsoleEntry] {
        var (entries, truncated) = frontEnd(diagnostics, documentName: documentName)
        entries += kernel(fidelity: fidelity, degradations: degradations, documentName: documentName)
        if truncated { entries.append(truncationEntry(documentName: documentName)) }
        return entries
    }

    public static func entries(
        failure error: Error, diagnostics: [DiagnosticItem], documentName: String
    ) -> [ConsoleEntry] {
        var (entries, truncated) = frontEnd(diagnostics, documentName: documentName)
        if !diagnostics.contains(where: { $0.event?.kind == .error }) {
            entries.append(entry(for: error, documentName: documentName))
        }
        if truncated { entries.append(truncationEntry(documentName: documentName)) }
        return entries
    }

    public static func entry(for error: Error, documentName: String) -> ConsoleEntry {
        switch error {
        case let error as ScadImportError:
            return ConsoleEntry(
                severity: .error, source: .frontEnd, position: error.position,
                message: error.message, documentName: documentName, sequence: 0)
        case let error as OpenVCADError:
            switch error {
            case .model(_, let message):
                return ConsoleEntry(
                    severity: .error, source: .engine, position: nil, message: message,
                    documentName: documentName, sequence: 0)
            case .openSCAD(let message, _):
                return ConsoleEntry(
                    severity: .error, source: .frontEnd, position: nil, message: message,
                    documentName: documentName, sequence: 0)
            }
        case let error as KernelError:
            return ConsoleEntry(
                severity: .error, source: .kernel, position: nil, message: error.description,
                documentName: documentName, sequence: 0)
        default:
            return ConsoleEntry(
                severity: .error, source: .shell, position: nil, message: "\(error)",
                documentName: documentName, sequence: 0)
        }
    }

    public static func entry(startupFailure message: String) -> ConsoleEntry {
        ConsoleEntry(
            severity: .error, source: .shell, position: nil, message: message, documentName: "",
            sequence: 0)
    }

    public static func entry(backendChange backend: String?) -> ConsoleEntry {
        let title = backend.map(RenderStatus.backendTitle) ?? "default"
        return ConsoleEntry(
            severity: .info, source: .shell, position: nil, message: "Kernel backend: \(title)",
            documentName: "", sequence: 0)
    }

    public static func entry(missingBackend message: String) -> ConsoleEntry {
        ConsoleEntry(
            severity: .warning, source: .shell, position: nil, message: message, documentName: "",
            sequence: 0)
    }

    public static func truncationEntry(documentName: String) -> ConsoleEntry {
        ConsoleEntry(
            severity: .info, source: .frontEnd, position: nil, message: truncationMessage,
            documentName: documentName, sequence: 0)
    }

    private static func frontEnd(
        _ items: [DiagnosticItem], documentName: String
    ) -> ([ConsoleEntry], Bool) {
        var entries: [ConsoleEntry] = []
        var truncated = false
        for item in items {
            switch item {
            case .event(let event):
                entries.append(entry(for: event, documentName: documentName))
            case .unreadable(let text):
                entries.append(
                    ConsoleEntry(
                        severity: .info, source: .frontEnd, position: nil, message: text,
                        documentName: documentName, sequence: 0))
            case .truncated:
                truncated = true
            }
        }
        return (entries, truncated)
    }

    private static func entry(for event: DiagnosticEvent, documentName: String) -> ConsoleEntry {
        ConsoleEntry(
            severity: severity(for: event.kind), source: .frontEnd, position: event.position,
            message: event.message, documentName: documentName, sequence: 0)
    }

    private static func severity(for kind: DiagnosticEvent.Kind) -> ConsoleSeverity {
        switch kind {
        case .echo: return .info
        case .warning: return .warning
        case .error: return .error
        }
    }

    private static func kernel(
        fidelity: String, degradations: [Degradation], documentName: String
    ) -> [ConsoleEntry] {
        if degradations.isEmpty {
            guard fidelity != "analytic" else { return [] }
            return [
                ConsoleEntry(
                    severity: .warning, source: .kernel, position: nil,
                    message: "fidelity \(fidelity): not analytic, and the Kernel named no degradation",
                    documentName: documentName, sequence: 0)
            ]
        }
        return degradations.map { degradation in
            ConsoleEntry(
                severity: degradation.wrongGeometry ? .error : .warning, source: .kernel,
                position: nil, message: degradation.message, documentName: documentName, sequence: 0)
        }
    }
}
