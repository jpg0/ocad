import Foundation

/// How large a ground grid should be drawn for a given model: a "nice" spacing
/// and an extent that comfortably covers the model without an absurd number of
/// lines (OpenSCAD's ground grid, adapted to a model of any size).
public struct GridRecommendation: Equatable {
    public let step: Float
    public let extent: Float

    /// Number of grid lines from the centre to the edge.
    public var linesPerSide: Int { Int((extent / step).rounded()) }
}

public enum Grid {
    /// Human-friendly spacings: 1-2-5 decades.
    public static let steps: [Float] =
        [0.1, 0.2, 0.5, 1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000]

    /// Choose a spacing and extent for a mesh. With no mesh, an OpenSCAD-like
    /// default: a 100 mm grid at 10 mm.
    public static func recommend(for mesh: Mesh?, maxLinesPerSide: Int = 40) -> GridRecommendation {
        guard let b = mesh?.bounds else {
            return GridRecommendation(step: 10, extent: 100)
        }
        let xs = max(abs(b.min.x), abs(b.max.x))
        let ys = max(abs(b.min.y), abs(b.max.y))
        let zs = max(abs(b.min.z), abs(b.max.z))
        let half = max(max(xs, ys), max(zs, 1))

        // Cover the model with ~50% headroom.
        let target = half * 1.5
        let step = steps.first { target / $0 <= Float(maxLinesPerSide) } ?? steps[steps.count - 1]
        let extent = (target / step).rounded(.up) * step
        return GridRecommendation(step: step, extent: max(extent, step))
    }
}
