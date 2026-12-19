/// What one Fixes and features switch reaches on one runner, as the engine
/// read it from the disk: the kinds of bottle it changes something for,
/// whether it is on or off, and the only graphics layer whose games it
/// helps, where there is one. A switch Cuvee does not support there reaches
/// nothing.
public struct SwitchReach: Sendable, Hashable {
    public var intel: Bool
    public var arm: Bool
    /// D3DMetal or DXMT; nil where the switch helps games whatever they
    /// draw with.
    public var layer: GraphicsBackend?

    public init(intel: Bool, arm: Bool, layer: GraphicsBackend? = nil) {
        self.intel = intel
        self.arm = arm
        self.layer = layer
    }

    public static let nothing = SwitchReach(intel: false, arm: false)
}

/// The chips under each switch, which say what it reaches on the runner on
/// screen: each kind of bottle always, the layer only where the switch
/// works with that one alone.
extension AppModel {
    /// The chips under `section`'s switch on `runner`, in order: Intel
    /// bottle, Arm bottle, then the layer. None where the switch reaches no
    /// bottle, whose own line says why.
    public func switchChips(_ section: PatchSection, of runner: Runner) -> [String] {
        let reach = runner.switchReach[section] ?? .nothing
        guard reach.intel || reach.arm else { return [] }
        return [
            reach.intel ? Self.intelBottleChip : nil,
            reach.arm ? Self.armBottleChip : nil,
            reach.layer?.title,
        ].compactMap { $0 }
    }

    /// The chips as VoiceOver reads them, in one sentence; nil without any.
    public func switchReachSpoken(_ section: PatchSection, of runner: Runner) -> String? {
        let reach = runner.switchReach[section] ?? .nothing
        let kinds = [reach.intel ? "Intel" : nil, reach.arm ? "Arm" : nil].compactMap { $0 }
        guard !kinds.isEmpty else { return nil }
        let layer = reach.layer.map { ", games on \($0.title) only" } ?? ""
        return "Reaches \(kinds.joined(separator: " and ")) bottles\(layer)."
    }

    nonisolated public static let intelBottleChip = "Intel bottle"
    nonisolated public static let armBottleChip = "Arm bottle"
}
