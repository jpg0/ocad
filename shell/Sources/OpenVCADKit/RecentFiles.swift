import Foundation

public struct RecentFiles {
    public static let limit = 10

    public static let defaultKey = "openvcad.recents"

    private let defaults: UserDefaults
    private let key: String

    public init(defaults: UserDefaults = .standard, key: String = RecentFiles.defaultKey) {
        self.defaults = defaults
        self.key = key
    }

    public var paths: [String] {
        defaults.stringArray(forKey: key) ?? []
    }

    public var urls: [URL] {
        paths.map { URL(fileURLWithPath: $0) }
    }

    public func existingURLs(fileManager: FileManager = .default) -> [URL] {
        urls.filter { fileManager.fileExists(atPath: $0.path) }
    }

    public func add(_ url: URL) {
        let path = url.standardizedFileURL.path
        var list = paths.filter { $0 != path }
        list.insert(path, at: 0)
        defaults.set(Array(list.prefix(Self.limit)), forKey: key)
    }

    public func remove(_ url: URL) {
        let path = url.standardizedFileURL.path
        defaults.set(paths.filter { $0 != path }, forKey: key)
    }

    public func clear() {
        defaults.removeObject(forKey: key)
    }
}
