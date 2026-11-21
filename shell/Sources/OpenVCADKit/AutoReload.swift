import Darwin
import Foundation

public struct FileIdentity: Equatable {
    public let modificationDate: Date
    public let size: Int

    public init(modificationDate: Date, size: Int) {
        self.modificationDate = modificationDate
        self.size = size
    }
}

public enum FileChange: Equatable {
    case unchanged
    case changed(source: String)
    case missing
    case unreadable(message: String)
}

public protocol FileProbing {
    func identity(of url: URL) -> FileIdentity?
    func read(_ url: URL) throws -> String
}

public struct SystemFileProbe: FileProbing {
    public init() {}

    public func identity(of url: URL) -> FileIdentity? {
        var info = stat()
        let statCall: (UnsafePointer<CChar>, UnsafeMutablePointer<stat>) -> Int32 = stat
        let status = url.withUnsafeFileSystemRepresentation { path -> Int32 in
            guard let path else { return -1 }
            return statCall(path, &info)
        }
        guard status == 0 else { return nil }
        return FileIdentity(
            modificationDate: Date(
                timeIntervalSince1970: Double(info.st_mtimespec.tv_sec)
                    + Double(info.st_mtimespec.tv_nsec) / 1_000_000_000),
            size: Int(info.st_size))
    }

    public func read(_ url: URL) throws -> String {
        try ModelFile.read(url)
    }
}

public enum WatcherState: Equatable {
    case uninitialized
    case synced(baseline: FileIdentity)
    case changed(baseline: FileIdentity, identity: FileIdentity, change: FileChange)
    case missing
    case unreadable(message: String)
}

public final class FileWatcher {
    public let url: URL
    public private(set) var state: WatcherState

    private let probe: FileProbing

    public var baseline: FileIdentity? {
        switch state {
        case .uninitialized, .missing, .unreadable:
            return nil
        case .synced(let baseline):
            return baseline
        case .changed(let baseline, _, _):
            return baseline
        }
    }

    public init(url: URL, probe: FileProbing = SystemFileProbe()) {
        self.url = url
        self.probe = probe
        if let initial = probe.identity(of: url) {
            state = .synced(baseline: initial)
        } else {
            state = .uninitialized
        }
    }

    public func poll() -> FileChange {
        guard let current = probe.identity(of: url) else {
            state = baseline.map { .synced(baseline: $0) } ?? .missing
            return .missing
        }
        switch state {
        case .synced(let baseline):
            if current == baseline {
                return .unchanged
            }
            do {
                let change = FileChange.changed(source: try probe.read(url))
                state = .changed(baseline: baseline, identity: current, change: change)
                return change
            } catch {
                return .unreadable(message: "\(error)")
            }
        case .changed(let baseline, let reportedIdentity, let reportedChange):
            if current == baseline {
                state = .synced(baseline: baseline)
                return .unchanged
            }
            if current == reportedIdentity {
                return reportedChange
            }
            do {
                let change = FileChange.changed(source: try probe.read(url))
                state = .changed(baseline: baseline, identity: current, change: change)
                return change
            } catch {
                state = .synced(baseline: baseline)
                return .unreadable(message: "\(error)")
            }
        case .uninitialized, .missing, .unreadable:
            do {
                let change = FileChange.changed(source: try probe.read(url))
                state = .changed(baseline: current, identity: current, change: change)
                return change
            } catch {
                state = .unreadable(message: "\(error)")
                return .unreadable(message: "\(error)")
            }
        }
    }

    public func captureBaseline() {
        guard let current = probe.identity(of: url) else {
            state = .missing
            return
        }
        state = .synced(baseline: current)
    }

    public func commitBaseline() {
        guard case .changed(_, let reportedIdentity, _) = state else { return }
        state = .synced(baseline: reportedIdentity)
    }
}

public enum AutoReloadNotice: Equatable {
    case unsavedEdits
    case missing
    case unreadable(message: String)
}

public enum AutoReloadOutcome: Equatable {
    case nothing
    case reload(source: String)
    case notice(AutoReloadNotice)
}

public enum AutoReload {
    public static let pollInterval: TimeInterval = 0.2

    public static func decide(isEdited: Bool, report: FileChange) -> AutoReloadOutcome {
        switch report {
        case .unchanged:
            return .nothing
        case .changed(let source):
            return isEdited ? .notice(.unsavedEdits) : .reload(source: source)
        case .missing:
            return .notice(.missing)
        case .unreadable(let message):
            return .notice(.unreadable(message: message))
        }
    }
}

public struct RenderGeneration {
    public private(set) var current: Int

    public init(current: Int = 0) {
        self.current = current
    }

    public mutating func next() -> Int {
        current += 1
        return current
    }

    public func isCurrent(_ stamp: Int) -> Bool {
        stamp == current
    }
}
