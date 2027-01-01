import Foundation

/// What a Fixes and features switch is to be. The shader cache is on up to
/// a size, the others just on.
enum SwitchChoice: Sendable, Hashable {
    case off, on
    case upTo(ShaderCacheSize)

    var size: ShaderCacheSize? {
        if case .upTo(let size) = self { size } else { nil }
    }
}

/// The button beside the badge of a switch whose patch is in place but not
/// whole, not this version's or not what is picked.
public struct SwitchUpdate: Sendable, Hashable {
    /// What it says: what it queues, or that it takes that back.
    public let title: String
    /// Why it cannot be pressed now; nil when it can.
    public let hint: String?
    /// What it queues, in a sentence, where its title leaves that open.
    public var does: String? = nil
}

/// The switches of a CrossOver's Fixes and features row, each a patch of
/// CrossOver's own files: hiding WINELOADER from games, starting launcher
/// apps with the bottle's variables, filling in the CPU features Rosetta
/// lacks, fixing in-game videos, keeping more compiled shaders, whose
/// size is in ShaderCacheSwitch.swift, and fixing ray tracing crashes. A
/// switch reads on while any of its patch is in place, since games use what
/// is there; turning it away from what the disk holds queues the change as a
/// row is ticked, and turning it back drops it. A patch that is in place but
/// not whole or not this version's (its badge reads Partly patched, Not
/// signed or Earlier version) has a button beside the badge that queues
/// putting that right.
///
/// A queued change is the very choice to make, never "the other way than
/// the disk", so a disk that changes before Apply cannot turn it into its
/// opposite. The choice goes with the tick that queues it, which goes once
/// the disk holds the choice.
extension AppModel {
    /// The sections the Fixes and features row shows as switches, in order.
    nonisolated public static let switchSections: [PatchSection] = [
        .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
        .framePacing,
    ]

    /// What the disk holds of `section`'s patch in `runner`; nil where the
    /// patch is not offered, as for Yaagl, or `section` is no switch.
    public func switchState(_ section: PatchSection, of runner: Runner) -> PatchState? {
        Self.switchState(section, in: runner)
    }

    nonisolated static func switchState(_ section: PatchSection, in runner: Runner) -> PatchState? {
        switch section {
        case .wineloader: runner.wineloader
        case .launcherEnv: runner.launcherEnv
        case .cpuFeatures: runner.cpuFeatures
        case .videoDecoder: runner.videoDecoder
        case .shaderCache: runner.shaderCache?.state
        case .rayTracing: runner.rayTracing?.state
        case .frameGeneration: runner.frameGeneration?.state
        case .framePacing: runner.frameGeneration?.unpaced
        case .wine, .gptk, .dxmt: nil
        }
    }

    /// What `section`'s switch leaves as it is while it changes the rest,
    /// each in one plain line: a file of a build Cuvee does not support yet,
    /// the WMV and WMA decoder where something is in its way, or a kind of
    /// bottle its fix does not reach. None where the switch itself has
    /// nothing to change, which its own line says.
    public func switchLeftAsShipped(_ section: PatchSection, of runner: Runner) -> [String] {
        if section == .shaderCache { return runner.shaderCache?.leftOutLines ?? [] }
        if let front = frontSwitch(section, of: runner) { return front.leftOutLines }
        guard section == .videoDecoder else { return [] }
        switch runner.videoDecoder {
        case .unsupported?, .anotherVersion?, .missing?, nil: return []
        case .original?, .patched?, .partlyPatched?, .patchedUnsigned?, .patchedEarlierIdentity?: break
        }
        return runner.videoDecoderParts.compactMap(\.leftAloneLine)
    }

    /// What the disk holds of `section`'s switch: on while any of its patch
    /// is in place.
    func switchOnDisk(_ section: PatchSection, _ runner: Runner) -> SwitchChoice {
        if section == .shaderCache { return shaderCacheOnDisk(runner) }
        if section == .framePacing { return framePacingOnDisk(runner) }
        return switchInPlace(section, runner) ? .on : .off
    }

    /// True while some of `section`'s patch is in `runner`, whole or not:
    /// games may use it, and Restore Originals puts CrossOver's own files
    /// back.
    func switchInPlace(_ section: PatchSection, _ runner: Runner) -> Bool {
        switchState(section, of: runner)?.isInPlace ?? false
    }

    /// True where `section`'s patch is in place but not whole or not this
    /// version's, which its update button puts right.
    func switchIsBehind(_ section: PatchSection, _ runner: Runner) -> Bool {
        guard switchInPlace(section, runner) else { return false }
        if section == .shaderCache, runner.shaderCache?.size == nil { return true }
        return switchState(section, of: runner) != .patched
    }

    /// What turning the switch to `on` asks for.
    func switchChoice(on: Bool, _ section: PatchSection, for runner: Runner) -> SwitchChoice {
        guard on else { return .off }
        return section == .shaderCache ? .upTo(shaderCacheSizeToQueue(for: runner)) : .on
    }

    /// What the change to `runner` makes: the queued choice, or the one
    /// turning the switch would queue.
    func switchTarget(_ section: PatchSection, of runner: Runner) -> SwitchChoice {
        switchChoices[ResultKey(section, runner.path)]
            ?? switchChoice(on: switchOnDisk(section, runner) == .off, section, for: runner)
    }

    /// What the window shows: the queued change while one is, otherwise
    /// what the disk holds. All are off while the page is queued to go back
    /// whole.
    func switchChoiceShown(_ section: PatchSection, for runner: Runner) -> SwitchChoice {
        if isPutBackQueued(on: runner) { return .off }
        return isSelected(runner.path, in: section) ? switchTarget(section, of: runner) : switchOnDisk(section, runner)
    }

    /// The switch's position.
    public func switchShown(_ section: PatchSection, for runner: Runner) -> Bool {
        switchChoiceShown(section, for: runner) != .off
    }

    /// Why the switch cannot be turned now; nil when it can.
    public func switchHint(_ section: PatchSection, for runner: Runner) -> String? {
        if run.isRunning { return busyNote }
        if case .unavailable(let reason) = eligibility(of: runner, in: section) { return reason }
        return nil
    }

    /// True when the switch can be turned now. A queued change can always
    /// be turned back, as a ticked row can be unticked while its runner is
    /// held.
    public func canChangeSwitch(_ section: PatchSection, for runner: Runner) -> Bool {
        isSelected(runner.path, in: section) ? !run.isRunning : switchHint(section, for: runner) == nil
    }

    /// Turns the switch to `on`: a change from the disk is queued, and a
    /// turn back to the disk drops it.
    public func setSwitchShown(_ on: Bool, _ section: PatchSection, for runner: Runner) {
        guard on != switchShown(section, for: runner), canChangeSwitch(section, for: runner) else { return }
        let held = switchOnDisk(section, runner)
        let isBack = on == (held != .off)
        choose(isBack ? held : switchChoice(on: on, section, for: runner), section, for: runner)
    }

    /// The button beside the badge of a patch that is in place but behind;
    /// nil where the patch is whole or not there, and while the switch is
    /// queued off, which the switch itself takes back.
    public func switchUpdate(_ section: PatchSection, for runner: Runner) -> SwitchUpdate? {
        guard switchIsBehind(section, runner), switchShown(section, for: runner) else { return nil }
        if isSelected(runner.path, in: section) {
            return SwitchUpdate(title: Self.switchUpdateUndo, hint: busyNote)
        }
        let title =
            switch switchState(section, of: runner) {
            case .patchedEarlierIdentity?: Self.switchUpdateEarlier
            case .patchedUnsigned?: Self.switchUpdateUnsigned
            default: Self.switchUpdatePartly
            }
        if let busyNote { return SwitchUpdate(title: title, hint: busyNote) }
        let choice = switchChoice(on: true, section, for: runner)
        guard case .unavailable(let reason) = eligibility(of: runner, in: section, to: choice) else {
            return SwitchUpdate(title: title, hint: nil)
        }
        return SwitchUpdate(title: title, hint: reason)
    }

    /// Why the button beside the badge waits, for the switch's line; nil
    /// when it does not, and where the page or a warning under the switch
    /// says it.
    public func switchUpdateHeld(_ section: PatchSection, for runner: Runner) -> String? {
        guard !run.isRunning, !pageSaysWhy(of: runner), switchWarnings(section, for: runner).isEmpty else { return nil }
        return switchUpdate(section, for: runner)?.hint
    }

    /// Queues putting `section`'s patch in `runner` right, or drops the
    /// change queued on it.
    public func toggleSwitchUpdate(_ section: PatchSection, for runner: Runner) {
        guard let update = switchUpdate(section, for: runner), update.hint == nil else { return }
        guard !isSelected(runner.path, in: section) else {
            return choose(switchOnDisk(section, runner), section, for: runner)
        }
        setSelected(true, runner.path, in: section)
        switchChoices[ResultKey(section, runner.path)] = switchChoice(on: true, section, for: runner)
    }

    /// Queues `choice` on `runner`, or drops its change where the disk
    /// already holds it.
    func choose(_ choice: SwitchChoice, _ section: PatchSection, for runner: Runner) {
        let queues = choice != switchOnDisk(section, runner)
        setSelected(queues, runner.path, in: section)
        if queues { switchChoices[ResultKey(section, runner.path)] = choice }
        // One turned off by hand ends what its page's switch for everything
        // asked for, also where that is queued.
        if choice == .off { pagesTurnedOn.remove(runner.path) }
        if section == .frameGeneration { dropFramePacingWithoutFrameGeneration(of: runner) }
    }

    /// Drops each queued change whose choice the disk meanwhile holds; one
    /// that puts a patch right goes once that is whole.
    func dropSwitchChoicesOnDisk() {
        for runner in runners {
            for section in Self.switchSections
            where switchChoices[ResultKey(section, runner.path)] == switchOnDisk(section, runner)
                && !switchIsBehind(section, runner)
            {
                selection[section]?.remove(runner.path)
            }
        }
    }

    /// What changing `runner`'s switch to `choice` does, as its queued line
    /// says it; unavailable, with why, where it cannot.
    func switchEligibility(_ section: PatchSection, of runner: Runner, to choice: SwitchChoice) -> Eligibility {
        if section == .shaderCache { return shaderCacheEligibility(of: runner, to: choice) }
        if section == .rayTracing { return rayTracingEligibility(of: runner, to: choice) }
        if section == .frameGeneration { return frameGenerationEligibility(of: runner, to: choice) }
        if section == .framePacing { return framePacingEligibility(of: runner, to: choice) }
        let words = SwitchWords(section)
        switch switchState(section, of: runner) {
        case nil: return .unavailable(words.crossOverOnly)
        case .unsupported(let reason)?, .anotherVersion(let reason)?: return .unavailable(reason)
        case .missing?: return .unavailable(words.notFound)
        case .original?, .patched?, .partlyPatched?, .patchedUnsigned?, .patchedEarlierIdentity?: break
        }
        guard choice != .off else { return .change(words.turnOff) }
        return .change(switchInPlace(section, runner) ? words.complete : words.turnOn)
    }

    /// The job the queued switch runs on `runner`.
    func switchJob(_ section: PatchSection, of runner: Runner) -> Job? {
        let target = switchTarget(section, of: runner)
        let on = target != .off
        return switch section {
        case .wineloader: .setWineloaderHidden(runner: runner.path, hidden: on)
        case .launcherEnv: .setLauncherEnv(runner: runner.path, on: on)
        case .cpuFeatures: .setCPUFeatures(runner: runner.path, on: on)
        case .videoDecoder: .setVideoDecoder(runner: runner.path, on: on)
        case .shaderCache: .setShaderCache(runner: runner.path, size: target.size)
        case .rayTracing: .setRayTracing(runner: runner.path, on: on)
        case .frameGeneration: .setFrameGeneration(runner: runner.path, on: on)
        case .framePacing: .setFramePacing(runner: runner.path, paced: on)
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
        case .shaderCache: .setShaderCache(runner: runner, size: nil)
        case .rayTracing: .setRayTracing(runner: runner, on: false)
        case .frameGeneration: .setFrameGeneration(runner: runner, on: false)
        case .framePacing: .setFramePacing(runner: runner, paced: true)
        case .wine, .gptk, .dxmt: nil
        }
    }

    /// The size a whole patch holds, which its badge says beside its state;
    /// nil for a switch without one.
    public func switchSizeOnDisk(_ section: PatchSection, of runner: Runner) -> String? {
        guard section == .shaderCache, !switchIsBehind(section, runner) else { return nil }
        return switchOnDisk(section, runner).size?.title
    }

    /// What a switch's badge says where Wine's words do not fit: a patch an
    /// earlier version of Cuvee wrote carries no identity, so it reads as an
    /// earlier version. Nil where the badge says what Wine's would.
    nonisolated public static func switchBadgeWords(_ state: PatchState) -> String? {
        state == .patchedEarlierIdentity ? switchEarlierVersion : nil
    }

    nonisolated public static let switchEarlierVersion = "Earlier version"
    nonisolated static let switchUpdateEarlier = "Update"
    nonisolated static let switchUpdatePartly = "Finish"
    nonisolated static let switchUpdateUnsigned = "Sign Again"
    nonisolated static let switchUpdateUndo = "Undo"
    nonisolated public static let wineloaderCrossOverOnly = "Only CrossOver's Wine can hide WINELOADER."
    nonisolated public static let wineloaderNotFound = "Its ntdll.so and launcher were not found."
    nonisolated public static let launcherEnvCrossOverOnly = "Only CrossOver has launcher apps."
    nonisolated public static let launcherEnvNotFound = "Its launcher, bin/wine, was not found."
    nonisolated public static let cpuFeaturesCrossOverOnly = "Only CrossOver's Intel bottles can load Cuvee's library."
    nonisolated public static let cpuFeaturesNotFound = "Its Intel ntdll.so was not found."
    nonisolated public static let videoDecoderCrossOverOnly = "Only CrossOver's video decoder can be changed."
    nonisolated public static let videoDecoderNotFound = "Its video decoder, winegstreamer.dll, was not found."
}

/// What a switch's lines say, by section. Those of the shader cache and ray
/// tracing hang on the bottles they reach, so they are made in
/// ShaderCacheSwitch.swift and RayTracingSwitch.swift.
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
            turnOff = "stop filling in CPU features"
            complete = turnOn
            crossOverOnly = AppModel.cpuFeaturesCrossOverOnly
            notFound = AppModel.cpuFeaturesNotFound
        case .videoDecoder:
            turnOn = "fix in-game videos"
            turnOff = "stop fixing in-game videos, putting back CrossOver's own video decoder"
            complete = turnOn
            crossOverOnly = AppModel.videoDecoderCrossOverOnly
            notFound = AppModel.videoDecoderNotFound
        case .wineloader, .shaderCache, .rayTracing, .frameGeneration, .framePacing, .wine, .gptk, .dxmt:
            turnOn = "hide WINELOADER from games"
            turnOff = "show WINELOADER to games again, putting back CrossOver's own files"
            complete = "hide WINELOADER from games in every file"
            crossOverOnly = AppModel.wineloaderCrossOverOnly
            notFound = AppModel.wineloaderNotFound
        }
    }
}
