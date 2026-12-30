import Foundation

/// What the engine found of a CrossOver's multi frame generation switch.
public struct FrameGeneration: Sendable, Hashable, FrontSwitch {
    /// Whether one kind of bottle can get it.
    public typealias Cover = BottleCover<FrontLeftOut>

    public var state: PatchState
    /// The state of the setting that leaves its frames unpaced: original
    /// while they are paced to the display, the default.
    public var unpaced: PatchState
    public var intel: Cover
    public var arm: Cover
    /// Why this Mac keeps it from working, in the engine's words: DLSS is
    /// off. Nil where it can work.
    public var dlssOff: String?

    public init(
        state: PatchState, unpaced: PatchState = .original, intel: Cover = .covered, arm: Cover = .covered,
        dlssOff: String? = nil
    ) {
        self.state = state
        self.unpaced = unpaced
        self.intel = intel
        self.arm = arm
        self.dlssOff = dlssOff
    }

    static let what = "multi frame generation"
    static let needsD3DMetal = "which frame generation needs"
}

/// The switch that has Cuvee's library in front of D3DMetal make the frames of
/// multi frame generation in a CrossOver's D3DMetal bottles. It queues as the
/// other switches do (RunnerSwitches.swift).
extension AppModel {
    /// What changing `runner`'s switch to `choice` does; unavailable, with
    /// why, where it cannot.
    func frameGenerationEligibility(of runner: Runner, to choice: SwitchChoice) -> Eligibility {
        guard let found = runner.frameGeneration else {
            return .unavailable(Self.frameGenerationCrossOverOnly)
        }
        let updates = found.state == .patchedEarlierIdentity
        return frontEligibility(
            found, of: runner, to: choice, turnOn: updates ? Self.frameGenerationUpdate : Self.frameGenerationTurnOn,
            turnOff: Self.frameGenerationTurnOff, held: found.dlssOff)
    }

    /// The lines under the switch. While it is shown on: games offer 3x and
    /// 4x only on an RTX 50 card, and any of it only in a bottle with DLSS on.
    /// Either way: the bottles whose own setting goes the other way.
    public func frameGenerationNotes(for runner: Runner) -> [String] {
        guard runner.frameGeneration != nil else { return [] }
        guard switchShown(.frameGeneration, for: runner) else {
            // The library that would make the frames stays only for the other
            // switch it has a part of.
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
        let updates = on && runner.frameGeneration?.state == .patchedEarlierIdentity
        return ReviewItem(
            key: key, title: PatchSection.frameGeneration.title, target: runner.name,
            does: updates
                ? Self.frameGenerationUpdates : on ? Self.frameGenerationTurnsOn : Self.frameGenerationTurnsOff,
            downloads: nil,
            replaces: updates
                ? Self.frameGenerationReplacesLibrary : on ? Self.rayTracingChanges : Self.rayTracingPutsBack,
            keeps: on ? Self.switchKeeps : nil, cannotKeep: nil)
    }

    static let frameGenerationTurnOn = "make 2x, 3x and 4x frames in D3DMetal bottles with DLSS on"
    static let frameGenerationUpdate = "make 2x, 3x and 4x frames with this version of Cuvee's library"
    static let frameGenerationTurnOff = "leave games D3DMetal's own 2x frame generation"
    nonisolated public static let frameGenerationCrossOverOnly =
        "Only CrossOver's bottles can load Cuvee's D3DMetal library."
    nonisolated public static func frameGenerationNeedsRTX50(_ card: Card) -> String {
        "Games offer 3x and 4x only on an RTX 50 card. This CrossOver tells games it is an \(card.title), so they "
            + "offer 2x alone. Pick the RTX 5090 in GPU identity for more."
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
        + "at 2x too, and lets games offer 3x and 4x."
    nonisolated static let frameGenerationUpdates =
        "Has this version of Cuvee's D3DMetal library make the frames between real ones, in place of an earlier one."
    nonisolated static let frameGenerationReplacesLibrary =
        "Puts this version's libraries in place of the ones an earlier Cuvee put beside Wine."
    nonisolated static let frameGenerationTurnsOff = "Games get D3DMetal's own 2x frame generation again."
}

/// The switch under multi frame generation that paces its frames to the
/// display, on by default. Off, the setting that turns multi frame generation
/// on says so, and frames are shown as made, as with V-Sync off. It shows
/// only while multi frame generation does, can only be turned off while that
/// is on or queued on, and turning that off takes the choice with it.
extension AppModel {
    /// Off while the setting that leaves frames unpaced is in place, as
    /// another switch reads on while its patch is.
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
        guard runner.frameGeneration != nil else { return .unavailable(Self.frameGenerationCrossOverOnly) }
        guard choice == .off else { return .change(Self.framePacingTurnOn) }
        return switchShown(.frameGeneration, for: runner)
            ? .change(Self.framePacingTurnOff) : .unavailable(Self.framePacingNeedsFrameGeneration)
    }

    /// Drops a queued change to the pacing switch of `runner` while multi
    /// frame generation is shown off: turning that off takes the choice of
    /// pacing with it.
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
            replaces: Self.framePacingChanges, keeps: nil, cannotKeep: nil)
    }

    static let framePacingTurnOn = "pace frames to the display again"
    /// The pacing switch's badge while no setting leaves frames unpaced:
    /// paced frames are the default, so nothing is patched.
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
    nonisolated static let framePacingChanges = "Writes the choice to the settings beside Cuvee's library."
}
