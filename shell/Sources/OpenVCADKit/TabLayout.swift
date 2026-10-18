import Foundation

public enum TabLayout {
    public static let minimum = 64.0
    public static let maximum = 240.0

    public static func widths(fitting: [Double], available: Double) -> [Double] {
        let wanted = fitting.map { min(max($0, minimum), maximum) }
        let total = wanted.reduce(0, +)
        guard available > 0, total > available else { return wanted }
        return wanted.map { $0 * available / total }
    }
}
