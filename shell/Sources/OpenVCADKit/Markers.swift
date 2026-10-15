import Foundation

public struct Marker: Equatable {
    public let position: SourcePosition
    public let message: String
    public let severity: ConsoleSeverity

    public init(position: SourcePosition, message: String, severity: ConsoleSeverity) {
        self.position = position
        self.message = message
        self.severity = severity
    }
}

public final class ErrorMarkers {
    private var stored: [String: [Marker]] = [:]

    public init() {}

    public func record(failure entries: [ConsoleEntry]) {
        var markers: [String: [Marker]] = [:]
        var named: Set<String> = []
        for entry in entries where entry.severity == .error {
            named.insert(entry.documentName)
            guard let position = entry.position else { continue }
            markers[entry.documentName, default: []].append(
                Marker(position: position, message: entry.message, severity: .error))
        }
        for name in named {
            stored[name] = ErrorMarkers.inSourceOrder(markers[name] ?? [])
        }
    }

    public func record(success documentName: String) {
        stored[documentName] = nil
    }

    public func markers(for documentName: String) -> [Marker] {
        stored[documentName] ?? []
    }

    public func marker(for documentName: String) -> Marker? {
        stored[documentName]?.first
    }

    public func next(after marker: Marker?, for documentName: String) -> Marker? {
        guard let markers = stored[documentName], !markers.isEmpty else { return nil }
        guard let marker, let index = markers.firstIndex(of: marker) else { return markers.first }
        return markers[(index + 1) % markers.count]
    }

    public func clear() { stored.removeAll() }

    public var documentNames: [String] { stored.keys.sorted() }

    private static func inSourceOrder(_ markers: [Marker]) -> [Marker] {
        markers.sorted {
            ($0.position.line, $0.position.col) < ($1.position.line, $1.position.col)
        }
    }
}
