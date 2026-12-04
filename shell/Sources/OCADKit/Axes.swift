import Foundation

public struct AxisTick: Equatable {
    public let offset: Float
    public let large: Bool
}

public struct AxesPlan: Equatable {
    public let smallStep: Float
    public let largeStep: Float
    public let range: Float
    public let length: Float
    public let ticks: [AxisTick]
}

public enum Axes {
    public static let smallStep: Float = 1
    public static let largeStep: Float = 10
    public static let infiniteLength: Float = 1_000_000
    public static let minRange: Float = 30
    public static let maxRange: Float = 200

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
