import Foundation

public struct SourcePosition: Equatable, Hashable {
    public let line: Int
    public let col: Int

    public init(line: Int, col: Int) {
        self.line = line
        self.col = col
    }

    public var isPresent: Bool { line >= 1 && col >= 1 }
}

extension SourcePosition {
    public func range(in text: String) -> NSRange? {
        guard isPresent, let line = SourcePosition.lineBounds(line, in: text) else { return nil }
        guard line.count > 0 else { return nil }
        let offset = min(col - 1, line.count - 1)
        return SourcePosition.range(of: line.start + offset, in: text)
    }

    public func lineRange(in text: String) -> NSRange? {
        guard isPresent, let line = SourcePosition.lineBounds(line, in: text), line.count > 0
        else { return nil }
        guard let start = SourcePosition.offset(of: line.start, in: text),
            let end = SourcePosition.offset(of: line.end, in: text)
        else { return nil }
        return NSRange(location: start, length: end - start)
    }

    private struct LineBounds {
        let start: Int
        let end: Int
        var count: Int { end - start }
    }

    private static func lineBounds(_ line: Int, in text: String) -> LineBounds? {
        guard line >= 1 else { return nil }
        let scalars = Array(text.unicodeScalars)
        var current = 1
        var start = 0
        var index = 0
        while index <= scalars.count {
            if index == scalars.count { return current == line ? LineBounds(start: start, end: index) : nil }
            if scalars[index] == "\n" {
                if current == line { return LineBounds(start: start, end: index) }
                current += 1
                start = index + 1
            }
            index += 1
        }
        return nil
    }

    private static func offset(of scalar: Int, in text: String) -> Int? {
        let scalars = Array(text.unicodeScalars)
        guard scalar >= 0, scalar <= scalars.count else { return nil }
        return scalars[0..<scalar].reduce(0) { $0 + utf16Length($1) }
    }

    private static func range(of scalar: Int, in text: String) -> NSRange? {
        let scalars = Array(text.unicodeScalars)
        guard scalar >= 0, scalar < scalars.count, let location = offset(of: scalar, in: text)
        else { return nil }
        return NSRange(location: location, length: utf16Length(scalars[scalar]))
    }

    private static func utf16Length(_ scalar: Unicode.Scalar) -> Int {
        scalar.value > 0xFFFF ? 2 : 1
    }
}

public struct DiagnosticEvent: Equatable {
    public enum Kind: String, Equatable {
        case error
        case warning
        case echo
    }

    public let kind: Kind
    public let phase: String?
    public let position: SourcePosition?
    public let message: String

    public init(kind: Kind, phase: String? = nil, position: SourcePosition? = nil, message: String) {
        self.kind = kind
        self.phase = phase
        self.position = position
        self.message = message
    }
}

public enum DiagnosticItem: Equatable {
    case event(DiagnosticEvent)
    case unreadable(String)
    case truncated

    public var event: DiagnosticEvent? {
        if case .event(let event) = self { return event }
        return nil
    }
}

public enum DiagnosticLine {
    private struct Wire: Decodable {
        let kind: String
        let phase: String?
        let line: Int?
        let col: Int?
        let message: String
    }

    public static func decode(_ line: String) -> DiagnosticItem {
        guard let data = line.data(using: .utf8),
            let wire = try? JSONDecoder().decode(Wire.self, from: data),
            let kind = DiagnosticEvent.Kind(rawValue: wire.kind)
        else { return .unreadable(line) }
        return .event(
            DiagnosticEvent(
                kind: kind,
                phase: wire.phase,
                position: position(line: wire.line, col: wire.col),
                message: wire.message))
    }

    private static func position(line: Int?, col: Int?) -> SourcePosition? {
        guard let line, let col else { return nil }
        let position = SourcePosition(line: line, col: col)
        return position.isPresent ? position : nil
    }
}

public final class DiagnosticStream {
    private enum StreamCapacity {
        case accepting(bytes: Int)
        case overflowed
    }

    private let lock = NSLock()
    private var buffer = Data()
    private var stored: [DiagnosticItem] = []
    private var capacity: StreamCapacity = .accepting(bytes: 0)

    public init() {}

    public func consume(_ chunk: Data) {
        lock.lock()
        defer { lock.unlock() }
        buffer.append(chunk)
        while let index = buffer.firstIndex(of: 0x0A) {
            let line = buffer[buffer.startIndex..<index]
            buffer.removeSubrange(buffer.startIndex...index)
            accept(String(decoding: line, as: UTF8.self))
        }
    }

    public func consume(line: String) {
        lock.lock()
        defer { lock.unlock() }
        accept(line)
    }

    public func finish() {
        lock.lock()
        defer { lock.unlock() }
        buffer.removeAll()
    }

    public var items: [DiagnosticItem] {
        lock.lock()
        defer { lock.unlock() }
        switch capacity {
        case .accepting:
            return stored
        case .overflowed:
            return stored + [.truncated]
        }
    }

    private func accept(_ line: String) {
        guard !line.isEmpty else { return }
        guard case .accepting(let bytes) = capacity else { return }
        guard stored.count < Console.entriesPerRenderCap else {
            capacity = .overflowed
            return
        }
        let item = DiagnosticLine.decode(line)
        let itemBytes = DiagnosticStream.byteCount(of: item)
        guard bytes + itemBytes <= Console.messageBytesPerRenderCap else {
            capacity = .overflowed
            return
        }
        capacity = .accepting(bytes: bytes + itemBytes)
        stored.append(item)
    }

    private static func byteCount(of item: DiagnosticItem) -> Int {
        switch item {
        case .event(let event): return event.message.utf8.count
        case .unreadable(let text): return text.utf8.count
        case .truncated: return 0
        }
    }
}
