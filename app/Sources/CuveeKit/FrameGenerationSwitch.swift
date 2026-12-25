import Foundation

/// What the engine found of a CrossOver's multi frame generation switch: the
/// state of its line in the launcher, whether some kind of bottle can use
/// it, and whether an earlier Cuvee's library makes its frames.
public struct FrameGeneration: Sendable, Hashable {
    /// The line's state in CrossOver's launcher, bin/wine; an earlier
    /// version's where the line is on over an earlier Cuvee's library.
    public var state: PatchState
    /// The state of the line that leaves its frames unpaced: original while
    /// they are paced to the display, the default.
    public var unpaced: PatchState
    /// Why it cannot be turned on, in the engine's words: no kind of bottle
    /// can use it. Nil where one can.
    public var refusal: String?
    /// No kind can use it yet, and some kind waits only on Fix ray tracing
    /// crashes: turned on first in the same Apply, this switch can turn on.
    public var waitsOnRayTracing: Bool
    /// An earlier Cuvee's library makes the frames, line or no line: turning
    /// the switch on puts this one's in place first.
    public var earlierLibrary: Bool

    public init(
        state: PatchState, unpaced: PatchState = .original, refusal: String? = nil, waitsOnRayTracing: Bool = false,
        earlierLibrary: Bool = false
    ) {
        self.state = state
        self.unpaced = unpaced
        self.refusal = refusal
        self.waitsOnRayTracing = waitsOnRayTracing
        self.earlierLibrary = earlierLibrary
    }
}

/// The switch that has Cuvee's D3DMetal library make 3x and 4x frame
/// generation in a CrossOver's D3DMetal bottles. It queues as the other
/// switches do (RunnerSwitches.swift); where only Fix ray tracing crashes is
/// off, turning that on in the same Apply lets it turn on, as ray tracing
/// waits on a GPTK install.
extension AppModel {
    /// What changing `runner`'s switch to `choice` does; unavailable, with
    /// why, where it cannot. Turning it off always can.
    func frameGenerationEligibility(of runner: Runner, to choice: SwitchChoice) -> Eligibility {
        guard let switchState = runner.frameGeneration else {
            return .unavailable(Self.frameGenerationCrossOverOnly)
        }
        switch switchState.state {
        case .missing: return .unavailable(Self.launcherEnvNotFound)
        case .unsupported(let reason), .anotherVersion(let reason): return .unavailable(reason)
        case .original, .patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity: break
        }
        guard choice != .off else { return .change(Self.frameGenerationTurnOff) }
        guard let refusal = switchState.refusal else {
            let updates = switchState.state == .patchedEarlierIdentity
            return .change(updates ? Self.frameGenerationUpdate : Self.frameGenerationTurnOn)
        }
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

    /// The lines under the switch. While it is shown on: games offer 3x and
    /// 4x only on an RTX 50 card, and only in a bottle with DLSS on. Either
    /// way: the bottles whose own setting goes the other way.
    public func frameGenerationNotes(for runner: Runner) -> [String] {
        guard runner.frameGeneration != nil else { return [] }
        guard switchShown(.frameGeneration, for: runner) else {
            // Without the ray tracing fix no library is there to make frames.
            guard switchShown(.rayTracing, for: runner) else { return [] }
            let on = names(on: runner, whose: \.ownFrameGeneration, is: true)
            return on.map { [Self.frameGenerationStaysOn(in: $0)] } ?? []
        }
        let card = card(for: runner)
        let notes = [
            card.offersMultiFrameGeneration ? nil : Self.frameGenerationNeedsRTX50(card), Self.frameGenerationNeedsDLSS,
            names(on: runner, whose: \.ownFrameGeneration, is: false).map(Self.frameGenerationStaysOff),
        ]
        return notes.compactMap { $0 }
    }

    /// The bottles on `runner`'s page whose own `setting` is `value`, by
    /// name; nil where there are none.
    private func names(on runner: Runner, whose setting: KeyPath<Bottle, Bool?>, is value: Bool) -> String? {
        let names = pageBottles(on: runner).filter { $0[keyPath: setting] == value }.map(\.name)
        return names.isEmpty ? nil : names.formatted(.list(type: .and))
    }

    /// What the queued change does to `runner`, for Review.
    func frameGenerationReviewItem(_ key: ResultKey, of runner: Runner) -> ReviewItem {
        let on = switchTarget(.frameGeneration, of: runner) != .off
        // Over an earlier library the line is there already.
        let updatesOnly = on && runner.frameGeneration?.state == .patchedEarlierIdentity
        let adds = on && !updatesOnly
        let updates = on && runner.frameGeneration?.earlierLibrary == true
        let changes = [
            on ? nil : Self.frameGenerationTakesOut, adds ? Self.frameGenerationAdds : nil,
            updates ? Self.frameGenerationReplacesLibrary : nil,
        ]
        return ReviewItem(
            key: key, title: PatchSection.frameGeneration.title, target: runner.name,
            does: updatesOnly
                ? Self.frameGenerationUpdates : on ? Self.frameGenerationTurnsOn : Self.frameGenerationTurnsOff,
            downloads: nil, replaces: changes.compactMap { $0 }.joined(separator: " "),
            keeps: adds ? Self.switchKeeps : nil, cannotKeep: nil)
    }

    static let frameGenerationTurnOn = "make 3x and 4x frames in D3DMetal bottles with DLSS on"
    static let frameGenerationTurnOnAfterRayTracing = "\(frameGenerationTurnOn), once ray tracing crashes are fixed"
    static let frameGenerationUpdate = "make 3x and 4x frames with this version of Cuvee's library"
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
    /// Names the bottles, under the switch, that a value of their own keeps
    /// on while it is off.
    nonisolated static func frameGenerationStaysOn(in bottles: String) -> String {
        "Stays on in \(bottles): CUVEE_MFG in a bottle's own cxbottle.conf wins over this switch."
    }
    /// Those kept off while it is on.
    nonisolated static func frameGenerationStaysOff(in bottles: String) -> String {
        "Stays off in \(bottles): CUVEE_MFG in a bottle's own cxbottle.conf wins over this switch."
    }
    nonisolated static let frameGenerationTurnsOn =
        "Has Cuvee's D3DMetal library make the frames between real ones in every D3DMetal bottle with DLSS on, "
        + "so games can offer 3x and 4x."
    nonisolated static let frameGenerationUpdates =
        "Has this version of Cuvee's D3DMetal library make the frames between real ones, in place of an earlier one."
    nonisolated static let frameGenerationReplacesLibrary =
        "Puts this version's cuvee-d3dmetal.dylib in place of the one an earlier Cuvee put beside Wine."
    nonisolated static let frameGenerationTurnsOff = "Games get D3DMetal's own 2x frame generation again."
    nonisolated static let frameGenerationAdds =
        "Adds a line to CrossOver's launcher, bin/wine, that sets CUVEE_MFG=1 before each bottle's own settings."
    nonisolated static let frameGenerationTakesOut = "Takes that line out of bin/wine again."
}

/// The switch under multi frame generation that paces its frames to the
/// display, on by default. Off writes a line that sets
/// CUVEE_MFG_PACING=uncapped beside multi frame generation's own, so frames
/// are shown as made, as with V-Sync off. It shows only while multi frame
/// generation does, can only be turned off while that is on or queued on,
/// and turning that off takes both lines out.
extension AppModel {
    /// Off while the line that leaves frames unpaced is in place, as another
    /// switch reads on while its patch is.
    func framePacingOnDisk(_ runner: Runner) -> SwitchChoice {
        switchInPlace(.framePacing, runner) ? .off : .on
    }

    /// Whether the switch shows: under multi frame generation, while that
    /// is shown on.
    public func framePacingShown(for runner: Runner) -> Bool {
        runner.frameGeneration != nil && switchShown(.frameGeneration, for: runner)
    }

    /// The lines under the switch: what off means, while it is shown off,
    /// and the bottles whose own setting goes the other way.
    public func framePacingNotes(for runner: Runner) -> [String] {
        guard framePacingShown(for: runner) else { return [] }
        let paced = switchShown(.framePacing, for: runner)
        let others = names(on: runner, whose: \.ownFramePacing, is: !paced)
        return [paced ? nil : Self.framePacingOffNote, others.map(paced ? Self.framePacingNot : Self.framePacingStill)]
            .compactMap { $0 }
    }

    /// What changing `runner`'s switch to `choice` does; unavailable, with
    /// why, where it cannot. Pacing again always can.
    func framePacingEligibility(of runner: Runner, to choice: SwitchChoice) -> Eligibility {
        guard let frameGeneration = runner.frameGeneration else {
            return .unavailable(Self.frameGenerationCrossOverOnly)
        }
        switch frameGeneration.unpaced {
        case .missing: return .unavailable(Self.launcherEnvNotFound)
        case .unsupported(let reason), .anotherVersion(let reason): return .unavailable(reason)
        case .original, .patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity: break
        }
        guard choice == .off else { return .change(Self.framePacingTurnOn) }
        return switchShown(.frameGeneration, for: runner)
            ? .change(Self.framePacingTurnOff) : .unavailable(Self.framePacingNeedsFrameGeneration)
    }

    /// Drops a queued change to the pacing switch of `runner` while multi
    /// frame generation is shown off: turning that off takes the pacing
    /// line out with its own.
    func dropFramePacingWithoutFrameGeneration(of runner: Runner) {
        guard !switchShown(.frameGeneration, for: runner) else { return }
        setSelected(false, runner.path, in: .framePacing)
    }

    /// What the queued change does to `runner`, for Review.
    func framePacingReviewItem(_ key: ResultKey, of runner: Runner) -> ReviewItem {
        let paced = switchTarget(.framePacing, of: runner) != .off
        return ReviewItem(
            key: key, title: PatchSection.framePacing.title, target: runner.name,
            does: paced ? Self.framePacingTurnsOn : Self.framePacingTurnsOff, downloads: nil,
            replaces: paced ? Self.framePacingTakesOut : Self.framePacingAdds, keeps: paced ? nil : Self.switchKeeps,
            cannotKeep: nil)
    }

    static let framePacingTurnOn = "pace frames to the display again"
    /// The pacing switch's badge while bin/wine holds no pacing line: paced
    /// frames are the default, so nothing is patched.
    nonisolated public static let framePacingDefaultBadge = "Default"
    static let framePacingTurnOff = "show frames as they are made, without pacing"
    nonisolated public static let framePacingNeedsFrameGeneration =
        "Turn on Multi frame generation first: pacing is a choice under it."
    /// What off means, under the switch while it is off.
    nonisolated public static let framePacingOffNote =
        "Off, frames go out as they are made, as with V-Sync off: a little less lag, but uneven motion, "
        + "and under D3DMetal fewer real frames."
    /// Names the bottles, under the switch, that a value of their own leaves
    /// unpaced while it is on.
    nonisolated static func framePacingNot(in bottles: String) -> String {
        "Not paced in \(bottles): CUVEE_MFG_PACING in a bottle's own cxbottle.conf wins over this switch."
    }
    /// Those kept paced while it is off.
    nonisolated static func framePacingStill(in bottles: String) -> String {
        "Still paced in \(bottles): CUVEE_MFG_PACING in a bottle's own cxbottle.conf wins over this switch."
    }
    nonisolated static let framePacingTurnsOn =
        "Paces the frames multi frame generation makes to the display again, evenly spaced."
    nonisolated static let framePacingTurnsOff =
        "Shows frames as they are made, as with V-Sync off: a little less lag, uneven motion."
    nonisolated static let framePacingAdds =
        "Adds a line to CrossOver's launcher, bin/wine, that sets CUVEE_MFG_PACING=uncapped before each bottle's own "
        + "settings."
    nonisolated static let framePacingTakesOut = "Takes that line out of bin/wine again."
}
