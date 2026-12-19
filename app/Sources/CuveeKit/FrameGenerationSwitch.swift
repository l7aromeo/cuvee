import Foundation

/// What the engine found of a CrossOver's multi frame generation switch: the
/// state of its line in the launcher, and whether some kind of bottle can
/// use it.
public struct FrameGeneration: Sendable, Hashable {
    /// The line's state in CrossOver's launcher, bin/wine.
    public var state: PatchState
    /// Why it cannot be turned on, in the engine's words: no kind of bottle
    /// can use it. Nil where one can.
    public var refusal: String?
    /// No kind can use it yet, and some kind waits only on Fix ray tracing
    /// crashes: turned on first in the same Apply, this switch can turn on.
    public var waitsOnRayTracing: Bool

    public init(state: PatchState, refusal: String? = nil, waitsOnRayTracing: Bool = false) {
        self.state = state
        self.refusal = refusal
        self.waitsOnRayTracing = waitsOnRayTracing
    }
}

/// The switch that has Cuvee's D3DMetal library make 3x and 4x frame
/// generation in a CrossOver's D3DMetal bottles. It queues as the other
/// switches do (RunnerSwitches.swift); where only Fix ray tracing crashes is
/// off, turning that on in the same Apply lets it turn on, as ray tracing
/// waits on a GPTK install.
extension AppModel {
    /// What changing `runner`'s switch does; unavailable, with why, where it
    /// cannot. Turning it off always can.
    func frameGenerationEligibility(of runner: Runner) -> Eligibility {
        guard let switchState = runner.frameGeneration else {
            return .unavailable(Self.frameGenerationCrossOverOnly)
        }
        switch switchState.state {
        case .missing: return .unavailable(Self.launcherEnvNotFound)
        case .unsupported(let reason), .anotherVersion(let reason): return .unavailable(reason)
        case .original, .patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity: break
        }
        guard switchTarget(.frameGeneration, of: runner) != .off else {
            return .change(Self.frameGenerationTurnOff)
        }
        guard let refusal = switchState.refusal else { return .change(Self.frameGenerationTurnOn) }
        if switchState.waitsOnRayTracing, rayTracingQueuedOn(runner) {
            return .change(Self.frameGenerationTurnOnAfterRayTracing)
        }
        return .unavailable(refusal)
    }

    /// Whether the switch on `runner` waits on the ray tracing switch in
    /// the same run: no kind of bottle can use it before.
    func frameGenerationWaitsOnRayTracing(_ runner: Runner) -> Bool {
        runner.frameGeneration?.waitsOnRayTracing ?? false
    }

    /// Whether Apply turns on Fix ray tracing crashes in `runner`.
    private func rayTracingQueuedOn(_ runner: Runner) -> Bool {
        isSelected(runner.path, in: .rayTracing) && switchTarget(.rayTracing, of: runner) != .off
    }

    /// The lines under the switch while it is shown on: games offer 3x and
    /// 4x only on an RTX 50 card, and only in a bottle with DLSS on.
    public func frameGenerationNotes(for runner: Runner) -> [String] {
        guard runner.frameGeneration != nil, switchShown(.frameGeneration, for: runner) else { return [] }
        let card = card(for: runner)
        let needsCard = card.offersMultiFrameGeneration ? [] : [Self.frameGenerationNeedsRTX50(card)]
        return needsCard + [Self.frameGenerationNeedsDLSS]
    }

    /// What the queued change does to `runner`, for Review.
    func frameGenerationReviewItem(_ key: ResultKey, of runner: Runner) -> ReviewItem {
        let on = switchTarget(.frameGeneration, of: runner) != .off
        return ReviewItem(
            key: key, title: PatchSection.frameGeneration.title, target: runner.name,
            does: on ? Self.frameGenerationTurnsOn : Self.frameGenerationTurnsOff, downloads: nil,
            replaces: on ? Self.frameGenerationAdds : Self.frameGenerationTakesOut, keeps: on ? Self.switchKeeps : nil,
            cannotKeep: nil)
    }

    static let frameGenerationTurnOn = "make 3x and 4x frames in D3DMetal bottles with DLSS on"
    static let frameGenerationTurnOnAfterRayTracing = "\(frameGenerationTurnOn), once ray tracing crashes are fixed"
    static let frameGenerationTurnOff = "leave games D3DMetal's own 2x frame generation"
    nonisolated public static let frameGenerationCrossOverOnly =
        "Only CrossOver's bottles can load Cuvee's D3DMetal library."
    /// The row's line where the switch waited on a ray tracing change in
    /// the same run that did not finish: nothing was asked of the engine.
    static let frameGenerationWaitedOnRayTracing =
        "Not changed: it waited on Fix ray tracing crashes, which did not finish."
    nonisolated public static func frameGenerationNeedsRTX50(_ card: Card) -> String {
        "Games offer 3x and 4x only on an RTX 50 card, and this CrossOver tells games it is an \(card.title). "
            + "Pick the RTX 5090 in GPU identity."
    }
    nonisolated public static let frameGenerationNeedsDLSS =
        "Each bottle needs DLSS turned on in CrossOver's settings for it. A bottle that sets CUVEE_MFG=0 "
        + "keeps D3DMetal's own 2x."
    nonisolated static let frameGenerationTurnsOn =
        "Has Cuvee's D3DMetal library make the frames between real ones in every D3DMetal bottle with DLSS on, "
        + "so games can offer 3x and 4x."
    nonisolated static let frameGenerationTurnsOff = "Games get D3DMetal's own 2x frame generation again."
    nonisolated static let frameGenerationAdds =
        "Adds a line to CrossOver's launcher, bin/wine, that sets CUVEE_MFG=1 before each bottle's own settings."
    nonisolated static let frameGenerationTakesOut = "Takes that line out of bin/wine again."
}
