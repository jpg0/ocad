import Foundation

/// The Models opened recently, most-recent first, persisted in `UserDefaults`
/// under a stable key so they survive a relaunch.
///
/// Injectable (and AppKit-free), so it is tested without touching the user's
/// real defaults (ADR-0011). Each read goes back to the defaults, so a write
/// never resurrects a list another instance has since changed (ADR-0012).
public struct RecentFiles {
    /// How many to remember. Anything past this falls off the end.
    public static let limit = 10

    /// The key the sibling vcad app uses is `vcad.recents`; this is ours.
    public static let defaultKey = "openvcad.recents"

    private let defaults: UserDefaults
    private let key: String

    public init(defaults: UserDefaults = .standard, key: String = RecentFiles.defaultKey) {
        self.defaults = defaults
        self.key = key
    }

    /// Absolute paths, most-recent first.
    public var paths: [String] {
        defaults.stringArray(forKey: key) ?? []
    }

    public var urls: [URL] {
        paths.map { URL(fileURLWithPath: $0) }
    }

    /// Move `url` to the front, without duplicates, keeping at most `limit`.
    public func add(_ url: URL) {
        let path = url.standardizedFileURL.path
        var list = paths.filter { $0 != path }
        list.insert(path, at: 0)
        defaults.set(Array(list.prefix(Self.limit)), forKey: key)
    }

    /// Forget `url` — used when a Recent turns out to have moved or been
    /// deleted, so a dead entry does not linger in the menu.
    public func remove(_ url: URL) {
        let path = url.standardizedFileURL.path
        defaults.set(paths.filter { $0 != path }, forKey: key)
    }

    public func clear() {
        defaults.removeObject(forKey: key)
    }
}
