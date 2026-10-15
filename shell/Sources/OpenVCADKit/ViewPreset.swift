import Foundation

public enum ViewPreset: String, CaseIterable, Equatable {
    case top
    case bottom
    case left
    case right
    case front
    case back
    case diagonal
    case center

    public struct Orientation: Equatable {
        public let direction: Framing.Point
        public let up: Framing.Point

        public init(direction: Framing.Point, up: Framing.Point) {
            self.direction = direction.normalized ?? direction
            self.up = up.normalized ?? up
        }
    }

    public static let diagonalOrientation = Orientation(
        direction: Framing.Point(x: 0.6, y: -0.7, z: 0.5), up: Framing.worldUp)

    public var title: String {
        switch self {
        case .top: return "Top"
        case .bottom: return "Bottom"
        case .left: return "Left"
        case .right: return "Right"
        case .front: return "Front"
        case .back: return "Back"
        case .diagonal: return "Diagonal"
        case .center: return "Center"
        }
    }

    public var orientation: Orientation? {
        switch self {
        case .top:
            return Orientation(
                direction: Framing.Point(x: 0, y: 0, z: 1), up: Framing.Point(x: 0, y: 1, z: 0))
        case .bottom:
            return Orientation(
                direction: Framing.Point(x: 0, y: 0, z: -1), up: Framing.Point(x: 0, y: 1, z: 0))
        case .left:
            return Orientation(direction: Framing.Point(x: -1, y: 0, z: 0), up: Framing.worldUp)
        case .right:
            return Orientation(direction: Framing.Point(x: 1, y: 0, z: 0), up: Framing.worldUp)
        case .front:
            return Orientation(direction: Framing.Point(x: 0, y: -1, z: 0), up: Framing.worldUp)
        case .back:
            return Orientation(direction: Framing.Point(x: 0, y: 1, z: 0), up: Framing.worldUp)
        case .diagonal:
            return Self.diagonalOrientation
        case .center:
            return nil
        }
    }

    public var needsMesh: Bool { orientation == nil }
}
