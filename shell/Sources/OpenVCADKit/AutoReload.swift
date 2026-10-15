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

public final class FileWatcher {
    public let url: URL
    public private(set) var baseline: FileIdentity?

    private let probe: FileProbing
    private var reportedIdentity: FileIdentity?
    private var reportedChange: FileChange?

    public init(url: URL, probe: FileProbing = SystemFileProbe()) {
        self.url = url
        self.probe = probe
        baseline = probe.identity(of: url)
    }

    public func poll() -> FileChange {
        guard let current = probe.identity(of: url) else {
            forgetReport()
            return .missing
        }
        if current == baseline {
            forgetReport()
            return .unchanged
        }
        if let reportedChange, reportedIdentity == current { return reportedChange }
        let change: FileChange
        do {
            change = .changed(source: try probe.read(url))
        } catch {
            forgetReport()
            return .unreadable(message: "\(error)")
        }
        reportedIdentity = current
        reportedChange = change
        return change
    }

    public func captureBaseline() {
        baseline = probe.identity(of: url)
        forgetReport()
    }

    public func commitBaseline() {
        guard let reportedIdentity else { return }
        baseline = reportedIdentity
        forgetReport()
    }

    private func forgetReport() {
        reportedIdentity = nil
        reportedChange = nil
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
