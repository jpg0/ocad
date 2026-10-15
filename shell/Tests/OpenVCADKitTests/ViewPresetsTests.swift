import XCTest
@testable import OpenVCADKit

private func cube(_ size: Float, centre: Framing.Point = Framing.Point(x: 0, y: 0, z: 0)) -> Mesh {
    let h = size / 2
    var vertices: [Mesh.Vertex] = []
    for x in [-h, h] {
        for y in [-h, h] {
            for z in [-h, h] {
                vertices.append(
                    Mesh.Vertex(x: x + centre.x, y: y + centre.y, z: z + centre.z))
            }
        }
    }
    return Mesh(vertices: vertices, triangles: [])
}

private func cross(_ a: Framing.Point, _ b: Framing.Point) -> Framing.Point {
    Framing.Point(
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x)
}

private func dot(_ a: Framing.Point, _ b: Framing.Point) -> Float {
    a.x * b.x + a.y * b.y + a.z * b.z
}

private func resolve(_ up: Framing.Point, for direction: Framing.Point) -> Framing.Point {
    (up - direction * dot(up, direction)).normalized ?? up
}

private let unitX = Framing.Point(x: 1, y: 0, z: 0)
private let unitY = Framing.Point(x: 0, y: 1, z: 0)
private let unitZ = Framing.Point(x: 0, y: 0, z: 1)

private func assertRelative(
    _ value: Float, _ expected: Float, tolerance: Float = 1e-6, _ message: String = "",
    file: StaticString = #filePath, line: UInt = #line
) {
    let allowed = tolerance * Swift.max(1, Swift.max(abs(value), abs(expected)))
    XCTAssertEqual(value, expected, accuracy: allowed, message, file: file, line: line)
}

private func assertPoint(
    _ point: Framing.Point, _ expected: Framing.Point, accuracy: Float = 1e-5,
    _ message: String = "", file: StaticString = #filePath, line: UInt = #line
) {
    XCTAssertEqual(point.x, expected.x, accuracy: accuracy, "\(message) x", file: file, line: line)
    XCTAssertEqual(point.y, expected.y, accuracy: accuracy, "\(message) y", file: file, line: line)
    XCTAssertEqual(point.z, expected.z, accuracy: accuracy, "\(message) z", file: file, line: line)
}

final class ViewPresetTests: XCTestCase {
    private func suggested(_ mesh: Mesh) -> Framing {
        guard let framing = CameraFraming.suggest(for: mesh) else {
            XCTFail("no framing for \(mesh.vertices.count) vertices")
            return Framing(
                position: Framing.Point(x: 0, y: 0, z: 0), target: Framing.Point(x: 0, y: 0, z: 0),
                zNear: 0, zFar: 0)
        }
        return framing
    }

    func testTheEightPresetsAreOpenSCADsInOpenSCADsOrder() {
        XCTAssertEqual(
            ViewPreset.allCases.map(\.title),
            ["Top", "Bottom", "Left", "Right", "Front", "Back", "Diagonal", "Center"])
        XCTAssertEqual(ViewPreset.allCases.count, 8)
    }

    func testEachPresetLooksFromItsNamedAxis() {
        let axes: [ViewPreset: Framing.Point] = [
            .right: unitX,
            .left: Framing.Point(x: -1, y: 0, z: 0),
            .back: unitY,
            .front: Framing.Point(x: 0, y: -1, z: 0),
            .top: unitZ,
            .bottom: Framing.Point(x: 0, y: 0, z: -1),
        ]
        for (preset, axis) in axes {
            guard let orientation = preset.orientation else {
                return XCTFail("\(preset) has no orientation")
            }
            assertPoint(orientation.direction, axis, "\(preset)")
        }
    }

    func testEveryOrientationPresetLandsOnItsAxis() {
        let mesh = cube(20)
        let start = suggested(mesh)
        for preset in ViewPreset.allCases {
            guard let orientation = preset.orientation else { continue }
            guard let applied = CameraFraming.applying(preset, to: start, mesh: mesh) else {
                return XCTFail("\(preset) did not apply")
            }
            guard let direction = applied.direction else {
                return XCTFail("\(preset) has no direction")
            }
            assertPoint(direction, orientation.direction, "\(preset)")
        }
    }

    func testTopAndBottomAreMirrorsAndNeitherIsDegenerate() {
        guard let top = ViewPreset.top.orientation, let bottom = ViewPreset.bottom.orientation
        else { return XCTFail("Top and Bottom have no orientation") }
        assertPoint(top.direction + bottom.direction, Framing.Point(x: 0, y: 0, z: 0))
        XCTAssertEqual(top.up, bottom.up)
        XCTAssertEqual(cross(top.up, top.direction).length, 1, accuracy: 1e-5)

        for preset in ViewPreset.allCases {
            guard let orientation = preset.orientation else { continue }
            XCTAssertGreaterThan(
                cross(orientation.up, orientation.direction).length, 0.1,
                "\(preset) up is parallel to its view direction")
        }
    }

    func testTheUpVectorIsPlusZEverywhereButTopAndBottom() {
        for preset in ViewPreset.allCases {
            guard let orientation = preset.orientation else { continue }
            switch preset {
            case .top, .bottom: XCTAssertEqual(orientation.up, unitY, "\(preset)")
            default: XCTAssertEqual(orientation.up, Framing.worldUp, "\(preset)")
            }
        }
    }

    func testEveryPresetKeepsTheTargetTheDistanceAndTheClipPlanes() {
        let mesh = cube(20, centre: Framing.Point(x: 7, y: -3, z: 2))
        let start = suggested(mesh)
        for preset in ViewPreset.allCases {
            guard let applied = CameraFraming.applying(preset, to: start, mesh: mesh) else {
                return XCTFail("\(preset) did not apply")
            }
            assertPoint(applied.target, start.target, "\(preset) target")
            XCTAssertEqual(applied.distance, start.distance, accuracy: 1e-4, "\(preset) distance")
            XCTAssertEqual(applied.zNear, start.zNear, "\(preset) zNear")
            XCTAssertEqual(applied.zFar, start.zFar, "\(preset) zFar")
        }
    }

    func testApplyingAPresetTwiceEqualsApplyingItOnce() {
        let mesh = cube(20)
        let start = suggested(mesh)
        for preset in ViewPreset.allCases {
            guard let once = CameraFraming.applying(preset, to: start, mesh: mesh),
                let twice = CameraFraming.applying(preset, to: once, mesh: mesh)
            else { return XCTFail("\(preset) did not apply") }
            XCTAssertEqual(once, twice, "\(preset) is not idempotent")
        }
    }

    func testApplyingAPresetTheViewIsAlreadyInIsIdempotentAfterAnOrbit() {
        let mesh = cube(20)
        let orbited = Framing(
            position: Framing.Point(x: 12, y: -9, z: 7), target: Framing.Point(x: 30, y: 4, z: -6),
            zNear: 0.2, zFar: 900)
        for preset in ViewPreset.allCases {
            guard let once = CameraFraming.applying(preset, to: orbited, mesh: mesh),
                let twice = CameraFraming.applying(preset, to: once, mesh: mesh)
            else { return XCTFail("\(preset) did not apply") }
            XCTAssertEqual(once, twice, "\(preset) is not idempotent")
        }
    }

    func testEveryPresetStoresAnUpPerpendicularToTheViewDirection() {
        let mesh = cube(20)
        let start = suggested(mesh)
        for preset in ViewPreset.allCases {
            guard let applied = CameraFraming.applying(preset, to: start, mesh: mesh),
                let direction = applied.direction
            else { return XCTFail("\(preset) did not apply") }
            XCTAssertEqual(dot(applied.up, direction), 0, accuracy: 1e-5, "\(preset) up")
            XCTAssertEqual(applied.up.length, 1, accuracy: 1e-5, "\(preset) up length")
        }
    }

    func testOrientationPresetsNeedNoMesh() {
        let start = suggested(cube(20))
        for preset in ViewPreset.allCases where !preset.needsMesh {
            XCTAssertNotNil(
                CameraFraming.applying(preset, to: start, mesh: nil), "\(preset) needs a Mesh")
        }
        XCTAssertTrue(ViewPreset.center.needsMesh)
        XCTAssertNil(CameraFraming.applying(.center, to: start, mesh: nil))
    }

    func testCenterMovesOnlyTheTarget() {
        let mesh = cube(20, centre: Framing.Point(x: 30, y: 4, z: -6))
        let start = Framing(
            position: Framing.Point(x: 12, y: -9, z: 7), target: Framing.Point(x: 0, y: 0, z: 0),
            zNear: 0.5, zFar: 1000)
        guard let centred = CameraFraming.applying(.center, to: start, mesh: mesh) else {
            return XCTFail("Center did not apply")
        }
        assertPoint(centred.target, Framing.Point(x: 30, y: 4, z: -6), "target")
        assertPoint(
            centred.position - start.position, centred.target - start.target, "position delta")
        XCTAssertEqual(centred.distance, start.distance, accuracy: 1e-4, "distance")
        guard let before = start.direction, let after = centred.direction else {
            return XCTFail("no direction")
        }
        assertPoint(after, before, "direction")
        XCTAssertEqual(centred.up, start.up)
        XCTAssertEqual(centred.zNear, start.zNear)
        XCTAssertEqual(centred.zFar, start.zFar)
    }

    func testDiagonalIsTheSuggestedDirection() {
        guard let suggested = CameraFraming.suggest(for: cube(20)),
            let direction = suggested.direction
        else { return XCTFail("no framing") }
        assertPoint(direction, ViewPreset.diagonalOrientation.direction, "diagonal")
        assertPoint(
            direction, Framing.Point(x: 0.6, y: -0.7, z: 0.5).normalized!, "diagonal normalised")
        XCTAssertEqual(direction.length, 1, accuracy: 1e-5)
    }

    func testFramingDefaultsToTheWorldUpAndMeasuresItsDistance() {
        let framing = Framing(
            position: Framing.Point(x: 0, y: 0, z: 10), target: Framing.Point(x: 0, y: 0, z: 0),
            zNear: 0.1, zFar: 100)
        XCTAssertEqual(framing.up, Framing.worldUp)
        XCTAssertEqual(framing.distance, 10, accuracy: 1e-5)
        assertPoint(framing.direction!, unitZ)
    }

    func testAZeroDistanceFramingHasNoDirectionAndNoFit() {
        let point = Framing.Point(x: 1, y: 2, z: 3)
        let degenerate = Framing(position: point, target: point, zNear: 0.01, zFar: 20)
        XCTAssertNil(degenerate.direction)
        XCTAssertEqual(degenerate.distance, 0)
        XCTAssertNil(CameraFraming.fit(for: cube(20), keepingOrientationOf: degenerate))
    }
}

final class ViewAllTests: XCTestCase {
    private let sizes: [Float] = [0.5, 2, 20, 200, 5000]

    func testViewAllShowsTheEntireMeshAtEveryPresetOrientation() {
        for size in sizes {
            let mesh = cube(size)
            guard let start = CameraFraming.suggest(for: mesh) else {
                return XCTFail("no framing for size \(size)")
            }
            for preset in ViewPreset.allCases {
                guard let oriented = CameraFraming.applying(preset, to: start, mesh: mesh),
                    let fitted = CameraFraming.fit(for: mesh, keepingOrientationOf: oriented)
                else { return XCTFail("no fit for size \(size) at \(preset)") }
                XCTAssertTrue(
                    CameraFraming.showsEntirely(fitted, mesh),
                    "size \(size), \(preset): the fit clips the mesh")
                XCTAssertEqual(
                    fitted.distance, CameraFraming.fitDistance(for: mesh)!, accuracy: 1e-3,
                    "size \(size), \(preset): fit distance")
            }
        }
    }

    func testViewAllCentresOnTheBoundingBoxCentreAndKeepsTheOrientation() {
        let mesh = cube(200, centre: Framing.Point(x: 30, y: 4, z: -6))
        let start = Framing(
            position: Framing.Point(x: 12, y: -9, z: 7), target: Framing.Point(x: 0, y: 0, z: 0),
            up: unitZ, zNear: 0.5, zFar: 1000)
        guard let fitted = CameraFraming.fit(for: mesh, keepingOrientationOf: start) else {
            return XCTFail("no fit")
        }
        assertPoint(fitted.target, Framing.Point(x: 30, y: 4, z: -6), "target")
        XCTAssertEqual(
            fitted.distance, CameraFraming.fitDistance(for: mesh)!, accuracy: 1e-3, "distance")
        assertPoint(fitted.direction!, start.direction!, "direction")
        XCTAssertGreaterThan(dot(fitted.up, start.up), 0, "up flipped")
        assertPoint(fitted.up, resolve(start.up, for: fitted.direction!), "up")
        XCTAssertEqual(dot(fitted.up, fitted.direction!), 0, accuracy: 1e-5, "up")
        XCTAssertEqual(fitted.zNear, fitted.distance * 0.01, accuracy: 1e-4)
        XCTAssertEqual(fitted.zFar, fitted.distance * 20, accuracy: 1e-2)
        XCTAssertTrue(CameraFraming.showsEntirely(fitted, mesh))
    }

    func testViewAllInOrthographicContainsTheMesh() {
        for size in sizes {
            let mesh = cube(size)
            guard let start = CameraFraming.suggest(for: mesh),
                let fitted = CameraFraming.fit(for: mesh, keepingOrientationOf: start)
            else { return XCTFail("no fit for size \(size)") }
            let scale = Projection.orthographicScale(distance: fitted.distance)
            XCTAssertGreaterThanOrEqual(scale, size / 2, "size \(size): the scale is too small")
        }
    }

    func testZeroExtentMeshFits() {
        let mesh = Mesh(vertices: [Mesh.Vertex(x: 3, y: 4, z: 5)], triangles: [])
        guard let start = CameraFraming.suggest(for: mesh),
            let fitted = CameraFraming.fit(for: mesh, keepingOrientationOf: start)
        else { return XCTFail("no fit") }
        assertPoint(fitted.target, Framing.Point(x: 3, y: 4, z: 5), "target")
        XCTAssertEqual(fitted.distance, 1, accuracy: 1e-5)
        XCTAssertEqual(fitted.zNear, 0.01, accuracy: 1e-6)
        XCTAssertEqual(fitted.zFar, 20, accuracy: 1e-5)
        XCTAssertTrue(CameraFraming.showsEntirely(fitted, mesh))
    }

    func testEmptyMeshHasNoFit() {
        let empty = Mesh(vertices: [], triangles: [])
        let framing = Framing(
            position: Framing.Point(x: 0, y: 0, z: 10), target: Framing.Point(x: 0, y: 0, z: 0),
            zNear: 0.1, zFar: 100)
        XCTAssertNil(CameraFraming.suggest(for: empty))
        XCTAssertNil(CameraFraming.fitDistance(for: empty))
        XCTAssertNil(CameraFraming.fit(for: empty, keepingOrientationOf: framing))
        XCTAssertNil(CameraFraming.reclipped(framing, for: empty))
        XCTAssertNil(CameraFraming.applying(.center, to: framing, mesh: empty))
    }

    func testAnEditReclipsWithoutMovingTheCamera() {
        let framed = CameraFraming.suggest(for: cube(20))!
        let big = cube(200)
        guard let grown = CameraFraming.reclipped(framed, for: big) else {
            return XCTFail("no reclip")
        }
        XCTAssertEqual(grown.position, framed.position)
        XCTAssertEqual(grown.target, framed.target)
        XCTAssertEqual(grown.up, framed.up)
        XCTAssertEqual(grown.distance, framed.distance)
        XCTAssertEqual(grown.zNear, CameraFraming.fitDistance(for: big)! * 0.01, accuracy: 1e-4)
        XCTAssertEqual(grown.zFar, CameraFraming.fitDistance(for: big)! * 20, accuracy: 1e-2)
        XCTAssertGreaterThan(grown.zFar, framed.zFar)
        XCTAssertTrue(CameraFraming.showsEntirely(grown, big))
    }

    func testReclippingTakesTheLargerOfTheMeshFitAndTheCameraDistance() {
        let big = cube(200)
        let fit = CameraFraming.fitDistance(for: big)!
        let far = Framing(
            position: Framing.Point(x: 0, y: 0, z: 4000), target: Framing.Point(x: 0, y: 0, z: 0),
            zNear: 1, zFar: 100)
        guard let reclipped = CameraFraming.reclipped(far, for: big) else {
            return XCTFail("no reclip")
        }
        XCTAssertEqual(reclipped.distance, 4000)
        XCTAssertGreaterThan(far.distance, fit, "the camera is farther than the fit")
        XCTAssertEqual(reclipped.zNear, far.distance * 0.01, accuracy: 1e-4)
        XCTAssertEqual(reclipped.zFar, far.distance * 20, accuracy: 1e-2)
        XCTAssertGreaterThan(
            reclipped.zFar, far.distance, "the far plane must not clip a zoomed-out camera")
        XCTAssertTrue(CameraFraming.showsEntirely(reclipped, big))
    }

    func testTheFitRuleIsTheOneSuggestUses() {
        for size in sizes {
            let mesh = cube(size)
            guard let suggested = CameraFraming.suggest(for: mesh) else {
                return XCTFail("no framing for size \(size)")
            }
            XCTAssertEqual(
                suggested.distance, CameraFraming.fitDistance(for: mesh)!, accuracy: 1e-3,
                "size \(size)")
            XCTAssertEqual(suggested.zNear, suggested.distance * 0.01, accuracy: 1e-4)
            XCTAssertEqual(suggested.zFar, suggested.distance * 20, accuracy: 1e-2)
        }
    }
}

final class ProjectionTests: XCTestCase {
    func testOrthographicScaleIsTheHalfHeightAtTheTargetPlane() {
        XCTAssertEqual(Projection.fieldOfView, 60)
        for distance in [Float(0.5), 1, 12.5, 100, 5000] {
            let expected = Float(Double(distance) * tan(30.0 * .pi / 180))
            assertRelative(
                Projection.orthographicScale(distance: distance), expected,
                "distance \(distance)")
            assertRelative(
                Projection.orthographicScale(distance: distance),
                distance * tan(Projection.fieldOfView * .pi / 360), "distance \(distance)")
        }
        assertRelative(Projection.orthographicScale(distance: 10, fieldOfView: 90), 10)
    }

    func testSwitchingProjectionKeepsTheFraming() {
        guard let framed = CameraFraming.suggest(for: cube(20)) else {
            return XCTFail("no framing")
        }
        var state = ViewState(framing: framed, projection: .perspective)
        state.projection = .orthographic
        let scale = Projection.orthographicScale(distance: state.framing!.distance)
        XCTAssertEqual(
            scale, framed.distance * tan(Projection.fieldOfView * .pi / 360), accuracy: 1e-4)
        state.projection = .perspective
        XCTAssertEqual(state.framing, framed)
        XCTAssertEqual(state.projection, .perspective)
    }

    func testProjectionIsPartOfTheState() {
        guard let framed = CameraFraming.suggest(for: cube(20)) else {
            return XCTFail("no framing")
        }
        XCTAssertNotEqual(
            ViewState(framing: framed, projection: .orthographic),
            ViewState(framing: framed, projection: .perspective))
        XCTAssertEqual(Projection.allCases, [.perspective, .orthographic])
    }

    func testADocumentStartsUnframedAndInPerspective() {
        let state = ViewState()
        XCTAssertNil(state.framing)
        XCTAssertFalse(state.isFramed)
        XCTAssertEqual(state.projection, .perspective)
        var framed = state
        framed.framing = CameraFraming.suggest(for: cube(20))
        XCTAssertTrue(framed.isFramed)
    }
}
