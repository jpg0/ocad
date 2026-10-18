import Foundation

public struct RenderIndicator: Equatable {
    public static let showDelay: TimeInterval = 0.15

    public private(set) var inFlight: Int?
    private var issued = 0

    public init() {}

    @discardableResult
    public mutating func begin() -> Int {
        issued += 1
        inFlight = issued
        return issued
    }

    @discardableResult
    public mutating func finish(_ token: Int) -> Bool {
        guard inFlight == token else { return false }
        inFlight = nil
        return true
    }

    public mutating func cancel() {
        inFlight = nil
    }

    public func isCurrent(_ token: Int) -> Bool {
        inFlight == token
    }

    public static func text(hasMesh: Bool) -> String {
        hasMesh ? "rendering… the viewport still shows the previous mesh" : "rendering…"
    }
}
