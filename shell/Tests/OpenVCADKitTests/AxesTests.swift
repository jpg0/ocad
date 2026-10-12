import XCTest
@testable import OpenVCADKit

final class AxesTests: XCTestCase {
    func testGraduationsAreMetric() {
        let plan = Axes.plan(halfExtent: 20)
        XCTAssertEqual(plan.smallStep, 1)
        XCTAssertEqual(plan.largeStep, 10)

        for tick in plan.ticks {
            XCTAssertEqual(
                tick.large, tick.offset.truncatingRemainder(dividingBy: 10) == 0,
                "offset \(tick.offset) has the wrong mark size")
        }
        XCTAssertTrue(plan.ticks.contains { $0.large })
        XCTAssertTrue(plan.ticks.contains { !$0.large })
    }

    func testRangeCoversTheModelAndStaysBounded() {
        for half in [Float(1), 20, 200, 5000] {
            let plan = Axes.plan(halfExtent: half)
            XCTAssertLessThanOrEqual(plan.range, Axes.maxRange)
            XCTAssertGreaterThanOrEqual(plan.range, Axes.minRange)
            XCTAssertFalse(plan.ticks.contains { $0.offset == 0 })
            XCTAssertEqual(plan.ticks.count, Int(plan.range / plan.smallStep) * 2)
        }
    }

    func testAxesRunFarPastAnyModel() {
        let plan = Axes.plan(halfExtent: 5000)
        XCTAssertGreaterThanOrEqual(plan.length, 1_000_000)
        XCTAssertGreaterThan(plan.length, plan.range * 100)
    }
}
