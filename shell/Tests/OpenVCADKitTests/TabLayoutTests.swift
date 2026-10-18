import XCTest
@testable import OpenVCADKit

final class TabLayoutTests: XCTestCase {
    func testNoTabsTakeNoSpace() {
        XCTAssertEqual(TabLayout.widths(fitting: [], available: 600), [])
    }

    func testTabsThatFitKeepTheirWidth() {
        XCTAssertEqual(TabLayout.widths(fitting: [100, 150], available: 600), [100, 150])
    }

    func testNarrowTabsAreWidenedAndWideTabsCapped() {
        XCTAssertEqual(
            TabLayout.widths(fitting: [10, 900], available: 600),
            [TabLayout.minimum, TabLayout.maximum])
    }

    func testTabsTooWideToShareShrinkInProportion() {
        XCTAssertEqual(TabLayout.widths(fitting: [120, 180], available: 150), [60, 90])
    }

    func testAPaneWithNoRoomLeavesEachTabAtItsMinimum() {
        XCTAssertEqual(TabLayout.widths(fitting: [120, 180], available: 0), [120, 180])
    }
}
