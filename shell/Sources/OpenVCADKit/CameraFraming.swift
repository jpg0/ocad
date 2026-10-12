import Foundation

/// A camera placement that frames a model without clipping it.
public struct Framing: Equatable {
    public struct Point: Equatable {
        public let x: Float, y: Float, z: Float
        public init(x: Float, y: Float, z: Float) { self.x = x; self.y = y; self.z = z }
    }

    public let position: Point
    public let target: Point
    public let zNear: Float
    public let zFar: Float
}

/// Choose a camera that frames a Mesh.
///
/// SceneKit's default `zFar` is 100, which silently clips any model whose
/// camera distance exceeds it — a Mesh that looks correct until you rotate it
/// ("the back half disappears"). This computes a distance from the model's
/// bounding sphere and clipping planes that bracket it, and it lives here (not
/// in the app) so it can be tested without a display.
public enum CameraFraming {
    public static func suggest(for mesh: Mesh) -> Framing? {
        guard let b = mesh.bounds else { return nil }
        let cx = (b.min.x + b.max.x) / 2
        let cy = (b.min.y + b.max.y) / 2
        let cz = (b.min.z + b.max.z) / 2
        let dx = b.max.x - b.min.x
        let dy = b.max.y - b.min.y
        let dz = b.max.z - b.min.z

        let radius = 0.5 * (dx * dx + dy * dy + dz * dz).squareRoot()
        let distance = max(radius * 3.5, 1)

        // A three-quarter view, as unit-ish direction components.
        let position = Framing.Point(
            x: cx + 0.6 * distance, y: cy - 0.7 * distance, z: cz + 0.5 * distance)
        return Framing(
            position: position,
            target: Framing.Point(x: cx, y: cy, z: cz),
            zNear: distance * 0.01,
            zFar: distance * 20)
    }

    /// Does this framing show the whole mesh? True when every vertex is between
    /// the clipping planes and in front of the camera.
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
}
