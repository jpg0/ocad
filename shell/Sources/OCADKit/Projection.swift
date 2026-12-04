import Foundation

public enum Projection: String, CaseIterable, Equatable {
    case perspective
    case orthographic

    public static let fieldOfView: Float = 60

    public static func orthographicScale(
        distance: Float, fieldOfView: Float = Projection.fieldOfView
    ) -> Float {
        distance * tan(fieldOfView * .pi / 360)
    }
}
