import Foundation

/// One graduation mark on an axis: where along the axis, and whether it is a
/// large (10 mm) or small (1 mm) mark.
public struct AxisTick: Equatable {
    public let offset: Float
    public let large: Bool
}

/// How to draw the coordinate axes: their length, the metric graduations, and
/// where the ticks go.
public struct AxesPlan: Equatable {
    public let smallStep: Float
    public let largeStep: Float
    /// Ticks are drawn within ±`range`.
    public let range: Float
    /// Axis half-length. Large enough that the axes run off past the camera's
    /// far plane, so they read as heading to infinity.
    public let length: Float
    public let ticks: [AxisTick]
}

/// The coordinate axes: X, Y and Z through the origin, graduated in millimetres
/// — a large mark every 10 mm and a small mark every 1 mm (OpenSCAD-style
/// reference geometry, but metric and drawn along all three axes).
public enum Axes {
    public static let smallStep: Float = 1
    public static let largeStep: Float = 10
    public static let infiniteLength: Float = 1_000_000
    public static let minRange: Float = 30
    public static let maxRange: Float = 200

    /// Plan the axes for a model whose largest coordinate is `halfExtent`.
    /// Ticks are graduated at a fixed 1 mm / 10 mm — a metric ruler, not a
    /// resolution-dependent grid — so the range only decides how far they run.
    /// It is sized to roughly fill the framed view, so labels stay visible.
    public static func plan(halfExtent: Float) -> AxesPlan {
        let range = min(max(halfExtent * 2.5, minRange), maxRange)
        let count = Int(range / smallStep)
        let every = Int((largeStep / smallStep).rounded())

        var ticks: [AxisTick] = []
        ticks.reserveCapacity(count * 2)
        for i in -count...count where i != 0 {
            ticks.append(AxisTick(offset: Float(i) * smallStep, large: i % every == 0))
        }
        return AxesPlan(
            smallStep: smallStep, largeStep: largeStep, range: range,
            length: infiniteLength, ticks: ticks)
    }
}
