import Foundation

public struct ViewState: Equatable {
    public var framing: Framing?
    public var projection: Projection

    public init(framing: Framing? = nil, projection: Projection = .perspective) {
        self.framing = framing
        self.projection = projection
    }

    public var isFramed: Bool { framing != nil }
}
