import Foundation

/// The switches of a CrossOver's Game compatibility row, each a patch of
/// CrossOver's own files: hiding WINELOADER from games, starting launcher
/// apps with the bottle's variables, filling in the CPU features Rosetta
/// lacks, and fixing black in-game videos. A switch reads on only when its
/// patch is whole (its badge reads Patched); turning it away from what the
/// disk holds queues the change as a row is ticked, and turning it back
/// drops it. Partly patched and Not signed read off, so turning it on
/// completes or signs again.
extension AppModel {
    /// The sections the Game compatibility row shows as switches, in order.
    nonisolated public static let switchSections: [PatchSection] = [
        .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder,
    ]

    /// What the disk holds of `section`'s patch in `runner`; nil where the
    /// patch is not offered, as for Yaagl, or `section` is no switch.
    public func switchState(_ section: PatchSection, of runner: Runner) -> PatchState? {
        switch section {
        case .wineloader: runner.wineloader
        case .launcherEnv: runner.launcherEnv
        case .cpuFeatures: runner.cpuFeatures
        case .videoDecoder: runner.videoDecoder
        case .wine, .gptk, .dxmt: nil
        }
    }

    /// The files of `section`'s patch the switch leaves as shipped, as
    /// builds Cuvee does not support yet, while it changes the rest, each in
    /// one plain line. None where the switch itself has nothing to change,
    /// which its own line says.
    public func switchLeftAsShipped(_ section: PatchSection, of runner: Runner) -> [String] {
        guard section == .videoDecoder else { return [] }
        switch runner.videoDecoder {
        case .unsupported?, .missing?, nil: return []
        case .original?, .patched?, .partlyPatched?, .patchedUnsigned?, .patchedEarlierIdentity?: break
        }
        return runner.videoDecoderParts.filter { if case .unrecognised = $0.state { true } else { false } }
            .map(\.sentence)
    }

    /// Whether `section`'s patch is whole in `runner` now.
    func switchOnDisk(_ section: PatchSection, _ runner: Runner) -> Bool {
        switchState(section, of: runner) == .patched
    }

    /// The switch's position: the queued change while one is, otherwise
    /// what the disk holds.
    public func switchShown(_ section: PatchSection, for runner: Runner) -> Bool {
        let onDisk = switchOnDisk(section, runner)
        return isSelected(runner.path, in: section) ? !onDisk : onDisk
    }

    /// Why the switch cannot be turned now; nil when it can.
    public func switchHint(_ section: PatchSection, for runner: Runner) -> String? {
        if run.isRunning { return busyNote }
        if case .unavailable(let reason) = eligibility(of: runner, in: section) { return reason }
        return nil
    }

    /// Turns the switch to `on`: a change from the disk is queued, and a
    /// turn back to the disk drops it.
    public func setSwitchShown(_ on: Bool, _ section: PatchSection, for runner: Runner) {
        guard on != switchShown(section, for: runner) else { return }
        let queues = on != switchOnDisk(section, runner)
        // A queued change can always be dropped, as a ticked row can be
        // unticked while its runner is held.
        guard !run.isRunning, !queues || switchHint(section, for: runner) == nil else { return }
        setSelected(queues, runner.path, in: section)
    }

    /// What turning the switch does to `runner`, as its queued line says
    /// it; unavailable, with why, where the switch cannot be turned.
    func switchEligibility(_ section: PatchSection, of runner: Runner) -> Eligibility {
        let words = SwitchWords(section)
        switch switchState(section, of: runner) {
        case nil: return .unavailable(words.crossOverOnly)
        case .original?: return .change(words.turnOn)
        case .patched?: return .change(words.turnOff)
        case .partlyPatched?, .patchedUnsigned?, .patchedEarlierIdentity?: return .change(words.complete)
        case .unsupported(let reason)?: return .unavailable(reason)
        case .missing?: return .unavailable(words.notFound)
        }
    }

    /// The job the queued switch runs on `runner`.
    func switchJob(_ section: PatchSection, of runner: Runner) -> Job? {
        let on = !switchOnDisk(section, runner)
        return switch section {
        case .wineloader: .setWineloaderHidden(runner: runner.path, hidden: on)
        case .launcherEnv: .setLauncherEnv(runner: runner.path, on: on)
        case .cpuFeatures: .setCPUFeatures(runner: runner.path, on: on)
        case .videoDecoder: .setVideoDecoder(runner: runner.path, on: on)
        case .wine, .gptk, .dxmt: nil
        }
    }

    /// The job that turns the switch off in `runner`, as Restore Originals
    /// runs it.
    static func switchOff(_ section: PatchSection, of runner: URL) -> Job? {
        switch section {
        case .wineloader: .setWineloaderHidden(runner: runner, hidden: false)
        case .launcherEnv: .setLauncherEnv(runner: runner, on: false)
        case .cpuFeatures: .setCPUFeatures(runner: runner, on: false)
        case .videoDecoder: .setVideoDecoder(runner: runner, on: false)
        case .wine, .gptk, .dxmt: nil
        }
    }

    /// True when some of `section`'s patch is in `runner`, so Restore
    /// Originals puts CrossOver's own files back.
    func switchRestorable(_ section: PatchSection, _ runner: Runner) -> Bool {
        switch switchState(section, of: runner) {
        case .patched?, .partlyPatched?, .patchedUnsigned?, .patchedEarlierIdentity?: true
        case .original?, .unsupported?, .missing?, nil: false
        }
    }

    /// What a switch's badge says where Wine's words do not fit: a patch an
    /// earlier version of Cuvee wrote carries no identity, so it reads as an
    /// earlier version. Nil where the badge says what Wine's would.
    nonisolated public static func switchBadgeWords(_ state: PatchState) -> String? {
        state == .patchedEarlierIdentity ? switchEarlierVersion : nil
    }

    nonisolated public static let switchEarlierVersion = "Earlier version"
    nonisolated public static let wineloaderCrossOverOnly = "Only CrossOver's Wine can hide WINELOADER."
    nonisolated public static let wineloaderNotFound = "Its ntdll.so and launcher were not found."
    nonisolated public static let launcherEnvCrossOverOnly = "Only CrossOver has launcher apps."
    nonisolated public static let launcherEnvNotFound = "Its launcher, bin/wine, was not found."
    nonisolated public static let cpuFeaturesCrossOverOnly = "Only CrossOver's Intel bottles can load Cuvee's library."
    nonisolated public static let cpuFeaturesNotFound = "Its Intel ntdll.so was not found."
    nonisolated public static let videoDecoderCrossOverOnly = "Only CrossOver's video decoder can be changed."
    nonisolated public static let videoDecoderNotFound = "Its video decoder, winegstreamer.dll, was not found."
}

/// What a switch's lines say, by section.
private struct SwitchWords {
    let turnOn, turnOff, complete, crossOverOnly, notFound: String

    init(_ section: PatchSection) {
        switch section {
        case .launcherEnv:
            turnOn = "start launcher apps with the bottle's variables"
            turnOff = "start launcher apps as CrossOver ships them, putting back its own launcher"
            complete = turnOn
            crossOverOnly = AppModel.launcherEnvCrossOverOnly
            notFound = AppModel.launcherEnvNotFound
        case .cpuFeatures:
            turnOn = "fill in the CPU features Rosetta lacks"
            turnOff = "stop filling in CPU features, putting back CrossOver's own ntdll.so"
            complete = turnOn
            crossOverOnly = AppModel.cpuFeaturesCrossOverOnly
            notFound = AppModel.cpuFeaturesNotFound
        case .videoDecoder:
            turnOn = "fix black in-game videos"
            turnOff = "stop fixing black in-game videos, putting back CrossOver's own video decoder"
            complete = turnOn
            crossOverOnly = AppModel.videoDecoderCrossOverOnly
            notFound = AppModel.videoDecoderNotFound
        case .wineloader, .wine, .gptk, .dxmt:
            turnOn = "hide WINELOADER from games"
            turnOff = "show WINELOADER to games again, putting back CrossOver's own files"
            complete = "hide WINELOADER from games in every file"
            crossOverOnly = AppModel.wineloaderCrossOverOnly
            notFound = AppModel.wineloaderNotFound
        }
    }
}
