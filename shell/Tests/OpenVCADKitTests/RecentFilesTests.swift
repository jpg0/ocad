import XCTest
@testable import OpenVCADKit

/// The Open Recent list. It lives in `UserDefaults`, so each test gets its own
/// suite and tears it down, leaving the developer's real defaults alone.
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

    /// A fresh store over the same defaults sees what a previous one wrote:
    /// the list outlives the process (it is what makes it "recent" at all).
    func testItPersistsAcrossStoreInstances() {
        recents().add(URL(fileURLWithPath: "/tmp/a.ml"))
        XCTAssertEqual(recents().paths, ["/tmp/a.ml"])
    }
}
