import Foundation

public struct Framing: Equatable {
    public struct Point: Equatable {
        public let x: Float, y: Float, z: Float
        public init(x: Float, y: Float, z: Float) { self.x = x; self.y = y; self.z = z }
    }

    public static let worldUp = Point(x: 0, y: 0, z: 1)

    public let position: Point
    public let target: Point
    public let up: Point
    public let zNear: Float
    public let zFar: Float

    public init(
        position: Point, target: Point, up: Point = Framing.worldUp, zNear: Float, zFar: Float
    ) {
        self.position = position
        self.target = target
        self.up = up
        self.zNear = zNear
        self.zFar = zFar
    }

    public var distance: Float { position.distance(to: target) }

    public var direction: Point? { (position - target).normalized }
}

extension Framing.Point {
    public var length: Float { (x * x + y * y + z * z).squareRoot() }

    public var normalized: Framing.Point? {
        let magnitude = length
        guard magnitude > 0 else { return nil }
        return Framing.Point(x: x / magnitude, y: y / magnitude, z: z / magnitude)
    }

    public func distance(to other: Framing.Point) -> Float { (self - other).length }

    public static func + (a: Framing.Point, b: Framing.Point) -> Framing.Point {
        Framing.Point(x: a.x + b.x, y: a.y + b.y, z: a.z + b.z)
    }

    public static func - (a: Framing.Point, b: Framing.Point) -> Framing.Point {
        Framing.Point(x: a.x - b.x, y: a.y - b.y, z: a.z - b.z)
    }

    public static func * (point: Framing.Point, scale: Float) -> Framing.Point {
        Framing.Point(x: point.x * scale, y: point.y * scale, z: point.z * scale)
    }
}

public enum CameraFraming {
    public static func suggest(for mesh: Mesh) -> Framing? {
        fit(for: mesh, orientation: ViewPreset.diagonalOrientation)
    }

    public static func fitDistance(for mesh: Mesh) -> Float? {
        guard let bounds = mesh.bounds else { return nil }
        let dx = bounds.max.x - bounds.min.x
        let dy = bounds.max.y - bounds.min.y
        let dz = bounds.max.z - bounds.min.z

        let radius = 0.5 * (dx * dx + dy * dy + dz * dz).squareRoot()
        return max(radius * 3.5, 1)
    }

    public static func clipPlanes(forDistance distance: Float) -> (zNear: Float, zFar: Float) {
        (zNear: distance * 0.01, zFar: distance * 20)
    }

    public static func fit(for mesh: Mesh, orientation: ViewPreset.Orientation) -> Framing? {
        guard let bounds = mesh.bounds, let distance = fitDistance(for: mesh) else { return nil }
        let centre = centre(of: bounds)
        let planes = clipPlanes(forDistance: distance)
        return Framing(
            position: centre + orientation.direction * distance,
            target: centre,
            up: resolvedUp(orientation.up, for: orientation.direction),
            zNear: planes.zNear,
            zFar: planes.zFar)
    }

    public static func fit(for mesh: Mesh, keepingOrientationOf framing: Framing) -> Framing? {
        guard let direction = framing.direction else { return nil }
        return fit(
            for: mesh,
            orientation: ViewPreset.Orientation(direction: direction, up: framing.up))
    }

    public static func reclipped(_ framing: Framing, for mesh: Mesh) -> Framing? {
        guard let fit = fitDistance(for: mesh) else { return nil }
        let planes = clipPlanes(forDistance: max(fit, framing.distance))
        return Framing(
            position: framing.position,
            target: framing.target,
            up: framing.up,
            zNear: planes.zNear,
            zFar: planes.zFar)
    }

    public static func applying(
        _ preset: ViewPreset, to framing: Framing, mesh: Mesh?
    ) -> Framing? {
        guard let orientation = preset.orientation else {
            guard let bounds = mesh?.bounds else { return nil }
            let centre = centre(of: bounds)
            return Framing(
                position: framing.position + (centre - framing.target),
                target: centre,
                up: framing.up,
                zNear: framing.zNear,
                zFar: framing.zFar)
        }
        if alreadyOriented(framing, as: orientation) { return framing }
        return Framing(
            position: framing.target + orientation.direction * framing.distance,
            target: framing.target,
            up: resolvedUp(orientation.up, for: orientation.direction),
            zNear: framing.zNear,
            zFar: framing.zFar)
    }

    public static func showsEntirely(_ framing: Framing, _ mesh: Mesh) -> Bool {
        for v in mesh.vertices {
            let dx = v.x - framing.position.x
            let dy = v.y - framing.position.y
            let dz = v.z - framing.position.z
            let depth = (dx * dx + dy * dy + dz * dz).squareRoot()
            if depth >= framing.zFar || depth <= framing.zNear { return false }
        }
        return true
    }

    private static func centre(of bounds: (min: Mesh.Vertex, max: Mesh.Vertex)) -> Framing.Point {
        Framing.Point(
            x: (bounds.min.x + bounds.max.x) / 2,
            y: (bounds.min.y + bounds.max.y) / 2,
            z: (bounds.min.z + bounds.max.z) / 2)
    }

    private static func resolvedUp(
        _ up: Framing.Point, for direction: Framing.Point
    ) -> Framing.Point {
        (up - direction * dot(up, direction)).normalized ?? up
    }

    private static func alreadyOriented(
        _ framing: Framing, as orientation: ViewPreset.Orientation
    ) -> Bool {
        guard let direction = framing.direction else { return false }
        let up = resolvedUp(orientation.up, for: orientation.direction)
        return dot(direction, orientation.direction) > 1 - 1e-6 && dot(framing.up, up) > 1 - 1e-6
    }

    private static func dot(_ a: Framing.Point, _ b: Framing.Point) -> Float {
        a.x * b.x + a.y * b.y + a.z * b.z
    }
}
