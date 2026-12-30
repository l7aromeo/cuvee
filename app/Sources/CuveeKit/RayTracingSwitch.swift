import Foundation

/// The switch that keeps games with ray tracing from crashing. It queues as
/// the other switches do (RunnerSwitches.swift).
extension AppModel {
    /// What changing `runner`'s switch to `choice` does; unavailable, with
    /// why, where it cannot.
    func rayTracingEligibility(of runner: Runner, to choice: SwitchChoice) -> Eligibility {
        guard let fix = runner.rayTracing else { return .unavailable(Self.rayTracingCrossOverOnly) }
        return frontEligibility(
            fix, of: runner, to: choice, turnOn: Self.rayTracingTurnOn, turnOff: Self.rayTracingTurnOff)
    }

    /// The lines under `section`'s switch that warn: the patch on disk
    /// reaches no bottle any more, or this Mac keeps it from working; while it
    /// is shown on, Cuvee's library would do nothing here; or a cache of the
    /// size shown does not fit on the disk.
    public func switchWarnings(_ section: PatchSection, for runner: Runner) -> [String] {
        switch section {
        case .shaderCache: return shaderCacheWarnings(for: runner)
        case .rayTracing, .frameGeneration:
            let onDisk = switchOnDisk(section, runner) != .off
            let dlssOff = section == .frameGeneration ? runner.frameGeneration?.dlssOff.map(frontHasNoEffect) : nil
            let lost = dlssOff ?? frontSwitch(section, of: runner)?.lostEffect
            let hold = switchShown(section, for: runner) ? libraryHold?.warning : nil
            return [onDisk ? lost : nil, hold].compactMap { $0 }
        case .wine, .gptk, .dxmt, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .framePacing:
            return []
        }
    }

    static let rayTracingTurnOn = "run games without NVIDIA's opacity micromaps"
    static let rayTracingTurnOff = "stop fixing ray tracing crashes"
    nonisolated public static let rayTracingCrossOverOnly = "Only CrossOver's bottles can load Cuvee's library."
}
