import XCTest
@testable import OpenVCADKit

final class KernelBackendsTests: XCTestCase {
    func testABuildWithoutOpenCascadeSaysSoAndNamesTheRebuildCommand() throws {
        let backends = KernelBackends(backends: ["vcad"], defaultBackend: "vcad")
        let notice = try XCTUnwrap(backends.missingOcctNotice)
        XCTAssertTrue(notice.contains("OpenCascade"), notice)
        XCTAssertTrue(notice.contains(KernelBackends.occtRebuildCommand), notice)
    }

    func testABuildWithOpenCascadeSaysNothing() {
        XCTAssertNil(
            KernelBackends(backends: ["vcad", "occt"], defaultBackend: "occt").missingOcctNotice)
        XCTAssertNil(KernelBackends(backends: ["occt"], defaultBackend: "occt").missingOcctNotice)
    }

    func testNothingPersistedFollowsTheBinarysDefault() {
        let both = KernelBackends(backends: ["vcad", "occt"], defaultBackend: "occt")
        XCTAssertEqual(both.resolvedBackend(selected: nil), "occt")
        let vcadOnly = KernelBackends(backends: ["vcad"], defaultBackend: "vcad")
        XCTAssertEqual(vcadOnly.resolvedBackend(selected: nil), "vcad")
    }

    func testAPersistedChoiceWinsWhileItIsStillCompiledIn() {
        let both = KernelBackends(backends: ["vcad", "occt"], defaultBackend: "occt")
        XCTAssertEqual(both.resolvedBackend(selected: "vcad"), "vcad")
        XCTAssertEqual(both.resolvedBackend(selected: "occt"), "occt")
    }

    func testAStalePersistedChoiceFallsBackToTheDefault() {
        let vcadOnly = KernelBackends(backends: ["vcad"], defaultBackend: "vcad")
        XCTAssertEqual(vcadOnly.resolvedBackend(selected: "occt"), "vcad")
    }
}
