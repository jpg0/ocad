import XCTest
@testable import OpenVCADKit

final class RecentFilesTests: XCTestCase {
    private var suite = ""
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        suite = "OpenVCADKitTests.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
        defaults = nil
        super.tearDown()
    }

    private func recents() -> RecentFiles { RecentFiles(defaults: defaults) }

    func testStartsEmpty() {
        XCTAssertEqual(recents().paths, [])
        XCTAssertEqual(recents().urls, [])
    }

    func testAddPutsTheMostRecentFirst() {
        let recents = recents()
        recents.add(URL(fileURLWithPath: "/tmp/a.ml"))
        recents.add(URL(fileURLWithPath: "/tmp/b.ml"))
        XCTAssertEqual(recents.paths, ["/tmp/b.ml", "/tmp/a.ml"])
    }

    func testAddMovesAnExistingEntryToTheFrontWithoutDuplicating() {
        let recents = recents()
        let a = URL(fileURLWithPath: "/tmp/a.ml")
        recents.add(a)
        recents.add(URL(fileURLWithPath: "/tmp/b.ml"))
        recents.add(a)
        XCTAssertEqual(recents.paths, ["/tmp/a.ml", "/tmp/b.ml"])
    }

    func testPathsAreStoredStandardized() {
        let recents = recents()
        recents.add(URL(fileURLWithPath: "/tmp/./sub/../a.ml"))
        XCTAssertEqual(recents.paths, ["/tmp/a.ml"])
    }

    func testItKeepsAtMostTheLimit() {
        let recents = recents()
        let overflow = 5
        for i in 0..<(RecentFiles.limit + overflow) {
            recents.add(URL(fileURLWithPath: "/tmp/\(i).ml"))
        }
        XCTAssertEqual(recents.paths.count, RecentFiles.limit)
        XCTAssertEqual(recents.paths.first, "/tmp/\(RecentFiles.limit + overflow - 1).ml")
    }

    func testRemove() {
        let recents = recents()
        let a = URL(fileURLWithPath: "/tmp/a.ml")
        recents.add(a)
        recents.add(URL(fileURLWithPath: "/tmp/b.ml"))
        recents.remove(a)
        XCTAssertEqual(recents.paths, ["/tmp/b.ml"])
    }

    func testClear() {
        let recents = recents()
        recents.add(URL(fileURLWithPath: "/tmp/a.ml"))
        recents.clear()
        XCTAssertEqual(recents.paths, [])
    }

    func testItPersistsAcrossStoreInstances() {
        recents().add(URL(fileURLWithPath: "/tmp/a.ml"))
        XCTAssertEqual(recents().paths, ["/tmp/a.ml"])
    }

    func testExistingURLsFiltersOutMissingFilesInOrder() throws {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("OpenVCADRecents-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }

        let first = dir.appendingPathComponent("first.ocad")
        let missing = dir.appendingPathComponent("missing.ocad")
        let second = dir.appendingPathComponent("second.ocad")
        try Data("cube ()\n".utf8).write(to: first)
        try Data("sphere ()\n".utf8).write(to: second)

        let recents = recents()
        recents.add(first)
        recents.add(second)
        recents.add(missing)

        XCTAssertEqual(
            recents.existingURLs().map { $0.standardizedFileURL },
            [second.standardizedFileURL, first.standardizedFileURL])
    }
}
