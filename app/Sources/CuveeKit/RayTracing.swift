/// What the engine found of a CrossOver's ray tracing fix: the state of its
/// files, and which of its bottles it can reach.
public struct RayTracing: Sendable, Hashable, FrontSwitch {
    /// Whether one kind of bottle can get the fix.
    public typealias Cover = BottleCover<FrontLeftOut>

    public var state: PatchState
    public var intel: Cover
    public var arm: Cover

    public init(state: PatchState, intel: Cover = .covered, arm: Cover = .covered) {
        self.state = state
        self.intel = intel
        self.arm = arm
    }

    static let what = "this fix"
    static let needsD3DMetal = "where the crash happens"
}
