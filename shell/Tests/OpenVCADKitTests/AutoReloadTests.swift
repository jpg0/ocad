import XCTest
@testable import OpenVCADKit

private final class StubProbe: FileProbing {
    var identity: FileIdentity?
    var contents = ""
    var failure: Error?
    private(set) var reads = 0

    init(identity: FileIdentity?) {
        self.identity = identity
    }

    func identity(of url: URL) -> FileIdentity? { identity }

    func read(_ url: URL) throws -> String {
        reads += 1
        if let failure { throw failure }
        return contents
    }
}

private func identity(_ second: Double, _ size: Int) -> FileIdentity {
    FileIdentity(modificationDate: Date(timeIntervalSince1970: second), size: size)
}

final class AutoReloadTests: XCTestCase {
    private var url: URL!
    private var clock = Date(timeIntervalSince1970: 1_700_000_000)

    override func setUp() {
        super.setUp()
        clock = Date(timeIntervalSince1970: 1_700_000_000)
        url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(UUID().uuidString).ocad")
    }

    override func tearDown() {
        try? FileManager.default.setAttributes(
            [.posixPermissions: 0o644], ofItemAtPath: url.path)
        try? FileManager.default.removeItem(at: url)
        super.tearDown()
    }

    private func write(_ text: String) throws {
        try Data(text.utf8).write(to: url)
        try stamp()
    }

    private func write(_ bytes: [UInt8]) throws {
        try Data(bytes).write(to: url)
        try stamp()
    }

    private func stamp() throws {
        clock = clock.addingTimeInterval(10)
        try FileManager.default.setAttributes([.modificationDate: clock], ofItemAtPath: url.path)
    }

    func testANewFileReportsUnchanged() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        XCTAssertEqual(watcher.poll(), .unchanged)
        XCTAssertEqual(watcher.poll(), .unchanged)
    }

    func testARewriteOfADifferentSizeReportsChanged() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try write("cube ~size:(v 20. 20. 20.) ()")
        XCTAssertEqual(watcher.poll(), .changed(source: "cube ~size:(v 20. 20. 20.) ()"))
    }

    func testARewriteOfTheSameSizeAtALaterDateReportsChanged() throws {
        try write("aaaa")
        let watcher = FileWatcher(url: url)
        try write("bbbb")
        XCTAssertEqual(watcher.poll(), .changed(source: "bbbb"))
    }

    func testATouchWithNoContentChangeReportsChanged() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try stamp()
        XCTAssertEqual(watcher.poll(), .changed(source: "cube ~size:(v 1. 1. 1.) ()"))
    }

    func testAnAtomicReplaceReportsChanged() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try ModelFile.write("cube ~size:(v 2. 2. 2.) ()", to: url)
        XCTAssertEqual(watcher.poll(), .changed(source: "cube ~size:(v 2. 2. 2.) ()"))
    }

    func testDeletingReportsMissing() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try FileManager.default.removeItem(at: url)
        XCTAssertEqual(watcher.poll(), .missing)
        XCTAssertEqual(watcher.poll(), .missing)
    }

    func testAFileThatComesBackUnchangedKeepsItsBaseline() {
        let probe = StubProbe(identity: identity(1, 10))
        let watcher = FileWatcher(url: url, probe: probe)
        probe.identity = nil
        XCTAssertEqual(watcher.poll(), .missing)
        probe.identity = identity(1, 10)
        XCTAssertEqual(watcher.poll(), .unchanged)
        XCTAssertEqual(probe.reads, 0)
        probe.identity = identity(2, 10)
        probe.contents = "new"
        XCTAssertEqual(watcher.poll(), .changed(source: "new"))
        XCTAssertEqual(watcher.baseline, identity(1, 10))
    }

    func testRecreatingReportsChanged() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try FileManager.default.removeItem(at: url)
        XCTAssertEqual(watcher.poll(), .missing)
        try write("cube ~size:(v 3. 3. 3.) ()")
        XCTAssertEqual(watcher.poll(), .changed(source: "cube ~size:(v 3. 3. 3.) ()"))
    }

    func testANonUTF8FileReportsUnreadable() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        let baseline = watcher.baseline
        try write([0xFF, 0xFE, 0x00])
        XCTAssertEqual(
            watcher.poll(), .unreadable(message: "\(url.lastPathComponent) is not UTF-8 text"))
        XCTAssertEqual(watcher.baseline, baseline)
    }

    func testAnUnreadableFileReportsUnreadable() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        let baseline = watcher.baseline
        try write("cube ~size:(v 2. 2. 2.) ()")
        try FileManager.default.setAttributes(
            [.posixPermissions: 0o000], ofItemAtPath: url.path)
        guard case .unreadable = watcher.poll() else {
            return XCTFail("expected unreadable")
        }
        XCTAssertEqual(watcher.baseline, baseline)
    }

    func testAnObstacleRemovedReportsChanged() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try write("cube ~size:(v 2. 2. 2.) ()")
        try FileManager.default.setAttributes(
            [.posixPermissions: 0o000], ofItemAtPath: url.path)
        guard case .unreadable = watcher.poll() else {
            return XCTFail("expected unreadable")
        }
        try FileManager.default.setAttributes(
            [.posixPermissions: 0o644], ofItemAtPath: url.path)
        XCTAssertEqual(watcher.poll(), .changed(source: "cube ~size:(v 2. 2. 2.) ()"))
    }

    func testANonUTF8ObstacleRemovedReportsChanged() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try write([0xFF, 0xFE, 0x00])
        guard case .unreadable = watcher.poll() else {
            return XCTFail("expected unreadable")
        }
        try write("cube ~size:(v 2. 2. 2.) ()")
        XCTAssertEqual(watcher.poll(), .changed(source: "cube ~size:(v 2. 2. 2.) ()"))
    }

    func testADirectoryInPlaceOfTheFileReportsUnreadable() throws {
        try write("cube ~size:(v 1. 1. 1.) ()")
        let watcher = FileWatcher(url: url)
        try FileManager.default.removeItem(at: url)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false)
        guard case .unreadable = watcher.poll() else {
            return XCTFail("expected unreadable")
        }
    }

    func testAnUnchangedPollNeverReadsTheFile() {
        let probe = StubProbe(identity: identity(1, 3))
        let watcher = FileWatcher(url: url, probe: probe)
        XCTAssertEqual(watcher.poll(), .unchanged)
        XCTAssertEqual(probe.reads, 0)
    }

    func testAChangedFileIsReadOncePerIdentity() {
        let probe = StubProbe(identity: identity(1, 3))
        probe.contents = "one"
        let watcher = FileWatcher(url: url, probe: probe)
        probe.identity = identity(2, 3)
        XCTAssertEqual(watcher.poll(), .changed(source: "one"))
        XCTAssertEqual(watcher.poll(), .changed(source: "one"))
        XCTAssertEqual(probe.reads, 1)
    }

    func testAnUnreadableFileIsRetriedOnEveryPoll() {
        let probe = StubProbe(identity: identity(1, 3))
        let watcher = FileWatcher(url: url, probe: probe)
        probe.identity = identity(2, 3)
        probe.failure = ModelFile.Failure.notUTF8(url)
        XCTAssertEqual(
            watcher.poll(), .unreadable(message: "\(url.lastPathComponent) is not UTF-8 text"))
        XCTAssertEqual(
            watcher.poll(), .unreadable(message: "\(url.lastPathComponent) is not UTF-8 text"))
        XCTAssertEqual(probe.reads, 2)
    }

    func testAPollAgainstAMissingFileNeverReads() {
        let probe = StubProbe(identity: identity(1, 3))
        let watcher = FileWatcher(url: url, probe: probe)
        probe.identity = nil
        XCTAssertEqual(watcher.poll(), .missing)
        XCTAssertEqual(probe.reads, 0)
    }

    func testCommittingTheBaselineAdoptsTheIdentityThatWasReported() {
        let probe = StubProbe(identity: identity(1, 3))
        probe.contents = "one"
        let watcher = FileWatcher(url: url, probe: probe)
        probe.identity = identity(2, 3)
        XCTAssertEqual(watcher.poll(), .changed(source: "one"))
        probe.identity = identity(3, 3)
        probe.contents = "two"
        watcher.commitBaseline()
        XCTAssertEqual(watcher.baseline, identity(2, 3))
        XCTAssertEqual(watcher.poll(), .changed(source: "two"))
    }

    func testCapturingTheBaselineAdoptsTheFileNowOnDisk() {
        let probe = StubProbe(identity: identity(1, 3))
        probe.contents = "one"
        let watcher = FileWatcher(url: url, probe: probe)
        probe.identity = identity(2, 3)
        watcher.captureBaseline()
        XCTAssertEqual(watcher.baseline, identity(2, 3))
        XCTAssertEqual(watcher.poll(), .unchanged)
    }

    func testAnUnchangedDocumentDoesNothing() {
        XCTAssertEqual(AutoReload.decide(isEdited: false, report: .unchanged), .nothing)
        XCTAssertEqual(AutoReload.decide(isEdited: true, report: .unchanged), .nothing)
    }

    func testAChangedDocumentWithoutEditsReloads() {
        XCTAssertEqual(
            AutoReload.decide(isEdited: false, report: .changed(source: "new")),
            .reload(source: "new"))
    }

    func testAChangedDocumentWithEditsShowsTheNotice() {
        XCTAssertEqual(
            AutoReload.decide(isEdited: true, report: .changed(source: "new")),
            .notice(.unsavedEdits))
    }

    func testAMissingFileShowsTheNotice() {
        XCTAssertEqual(AutoReload.decide(isEdited: false, report: .missing), .notice(.missing))
        XCTAssertEqual(AutoReload.decide(isEdited: true, report: .missing), .notice(.missing))
    }

    func testAnUnreadableFileShowsTheNotice() {
        XCTAssertEqual(
            AutoReload.decide(isEdited: false, report: .unreadable(message: "no")),
            .notice(.unreadable(message: "no")))
        XCTAssertEqual(
            AutoReload.decide(isEdited: true, report: .unreadable(message: "no")),
            .notice(.unreadable(message: "no")))
    }

    func testAnEditedDocumentNeverReloads() {
        let reports: [FileChange] = [
            .unchanged, .changed(source: "new"), .missing, .unreadable(message: "no"),
        ]
        for report in reports {
            if case .reload = AutoReload.decide(isEdited: true, report: report) {
                XCTFail("an edited document must never be reloaded: \(report)")
            }
        }
    }

    func testOnlyAChangedDocumentReloads() {
        let reports: [FileChange] = [
            .unchanged, .missing, .unreadable(message: "no"),
        ]
        for report in reports {
            if case .reload = AutoReload.decide(isEdited: false, report: report) {
                XCTFail("only a changed document may be reloaded: \(report)")
            }
        }
    }

    func testThePollIntervalIsTheOneTheSpecChose() {
        XCTAssertEqual(AutoReload.pollInterval, 0.2)
    }

    func testAStaleRenderGenerationIsDropped() {
        var generation = RenderGeneration()
        let first = generation.next()
        XCTAssertTrue(generation.isCurrent(first))
        let second = generation.next()
        XCTAssertTrue(generation.isCurrent(second))
        XCTAssertFalse(generation.isCurrent(first))
        XCTAssertFalse(generation.isCurrent(0))
    }

    func testTheRenderGenerationIncreasesMonotonically() {
        var generation = RenderGeneration()
        let stamps = (0..<5).map { _ in generation.next() }
        XCTAssertEqual(stamps, stamps.sorted())
        XCTAssertEqual(Set(stamps).count, stamps.count)
        XCTAssertEqual(generation.current, stamps.last)
    }
}
