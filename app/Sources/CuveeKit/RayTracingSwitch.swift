import Foundation

/// The switch that keeps games with ray tracing from crashing. It queues as
/// the other switches do (RunnerSwitches.swift).
extension AppModel {
    /// What changing `runner`'s switch does; unavailable, with why, where it
    /// cannot. Turning a whole patch off always can, also where it reaches no
    /// bottle any more.
    func rayTracingEligibility(of runner: Runner) -> Eligibility {
        guard let fix = runner.rayTracing else { return .unavailable(Self.rayTracingCrossOverOnly) }
        switch fix.state {
        case .missing: return .unavailable(Self.rayTracingNotFound)
        case .unsupported(let reason), .anotherVersion(let reason): return .unavailable(reason)
        case .original, .patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity: break
        }
        guard switchTarget(.rayTracing, of: runner) != .off else { return .change(Self.rayTracingTurnOff) }
        return fix.unavailable.map(Eligibility.unavailable) ?? .change(Self.rayTracingTurnOn)
    }

    /// The lines under `section`'s switch that warn: the patch on disk
    /// reaches no bottle any more, or a cache of the size shown does not fit
    /// on the disk.
    public func switchWarnings(_ section: PatchSection, for runner: Runner) -> [String] {
        switch section {
        case .shaderCache: return shaderCacheWarnings(for: runner)
        case .rayTracing:
            guard switchOnDisk(.rayTracing, runner) != .off else { return [] }
            return [runner.rayTracing?.lostEffect].compactMap { $0 }
        case .wine, .gptk, .dxmt, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder: return []
        }
    }

    static let rayTracingTurnOn = "run games without NVIDIA's opacity micromaps"
    static let rayTracingTurnOff = "stop fixing ray tracing crashes"
    nonisolated public static let rayTracingCrossOverOnly = "Only CrossOver's bottles can load Cuvee's library."
    nonisolated public static let rayTracingNotFound = "Its ntdll.so was not found."
}
