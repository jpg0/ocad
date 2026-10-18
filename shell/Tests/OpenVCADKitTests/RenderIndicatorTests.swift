import XCTest
@testable import OpenVCADKit

final class RenderIndicatorTests: XCTestCase {
    func testTheFirstRenderSaysOnlyThatItIsRendering() {
        XCTAssertEqual(RenderIndicator.text(hasMesh: false), "rendering…")
    }

    func testALaterRenderNamesTheMeshTheViewportIsStillShowing() {
        XCTAssertEqual(
            RenderIndicator.text(hasMesh: true),
            "rendering… the viewport still shows the previous mesh")
    }

    func testEveryBeginIssuesAFreshToken() {
        var indicator = RenderIndicator()
        let first = indicator.begin()
        let second = indicator.begin()

        XCTAssertNotEqual(first, second)
        XCTAssertEqual(indicator.inFlight, second)
        XCTAssertTrue(indicator.isCurrent(second))
        XCTAssertFalse(indicator.isCurrent(first))
    }

    func testOnlyTheLatestRenderCanSettleTheIndicator() {
        var indicator = RenderIndicator()
        let superseded = indicator.begin()
        let current = indicator.begin()

        XCTAssertFalse(indicator.finish(superseded))
        XCTAssertEqual(indicator.inFlight, current)
        XCTAssertTrue(indicator.finish(current))
        XCTAssertNil(indicator.inFlight)
    }

    func testAFinishedRenderCannotSettleTheIndicatorTwice() {
        var indicator = RenderIndicator()
        let token = indicator.begin()

        XCTAssertTrue(indicator.finish(token))
        XCTAssertFalse(indicator.finish(token))
    }

    func testCancellingStrandsTheRenderThatWasInFlight() {
        var indicator = RenderIndicator()
        let token = indicator.begin()
        indicator.cancel()

        XCTAssertNil(indicator.inFlight)
        XCTAssertFalse(indicator.isCurrent(token))
        XCTAssertFalse(indicator.finish(token))
    }

    func testTheDelayOutlastsAFastRenderAndPrecedesAPersonNoticing() {
        XCTAssertGreaterThan(RenderIndicator.showDelay, 0.05)
        XCTAssertLessThanOrEqual(RenderIndicator.showDelay, 0.5)
    }
}
