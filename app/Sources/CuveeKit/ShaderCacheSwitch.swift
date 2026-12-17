import Foundation

/// The switch that keeps more compiled shaders, and the size under it. It
/// queues as the other switches do (RunnerSwitches.swift), with the size as
/// part of the choice.
extension AppModel {
    /// What `runner`'s files hold, as its switch reads them: a patch whose
    /// size the engine could not read is not whole.
    func shaderCacheOnDisk(_ runner: Runner) -> SwitchChoice {
        guard let cache = runner.shaderCache, cache.state == .patched, let size = cache.size else { return .off }
        return .upTo(size)
    }

    /// The size turning `runner`'s switch on asks for: the one the files
    /// hold, as in a half-written patch, before the standard one.
    func shaderCacheSizeToQueue(for runner: Runner) -> ShaderCacheSize {
        runner.shaderCache?.size ?? .standard
    }

    /// The size under `runner`'s switch, shown while the switch is on.
    public func shaderCacheSizeShown(for runner: Runner) -> ShaderCacheSize? {
        switchChoiceShown(.shaderCache, for: runner).size
    }

    /// True when another size can be picked for `runner`: it reaches some
    /// bottle, and the switch itself can be turned.
    public func canPickShaderCacheSize(for runner: Runner) -> Bool {
        runner.shaderCache?.coversAny == true && canChangeSwitch(.shaderCache, for: runner)
    }

    /// Picks `size` for `runner`'s switch, which is on.
    public func pickShaderCacheSize(_ size: ShaderCacheSize, for runner: Runner) {
        guard shaderCacheSizeShown(for: runner) != nil, canPickShaderCacheSize(for: runner) else { return }
        choose(.upTo(size), .shaderCache, for: runner)
    }

    /// What changing `runner`'s switch or size does; unavailable, with why,
    /// where it cannot. Turning a whole patch off always can, also where it
    /// reaches no bottle any more.
    func shaderCacheEligibility(of runner: Runner) -> Eligibility {
        guard let cache = runner.shaderCache else { return .unavailable(Self.shaderCacheCrossOverOnly) }
        switch cache.state {
        case .missing: return .unavailable(Self.shaderCacheNotFound)
        case .unsupported(let reason), .anotherVersion(let reason): return .unavailable(reason)
        case .original, .patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity: break
        }
        if switchTarget(.shaderCache, of: runner) != .off, let why = cache.unavailable { return .unavailable(why) }
        return .change(shaderCachePhrase(for: runner))
    }

    /// What `runner`'s change does, as its queued line says it.
    func shaderCachePhrase(for runner: Runner) -> String {
        let held = shaderCacheOnDisk(runner).size
        switch (held, switchTarget(.shaderCache, of: runner).size) {
        case (nil, let size?):
            // A half-written patch holds a limit Cuvee can't name.
            return runner.shaderCache?.state == .original
                ? "raise the limit from 1 GB to \(size.title)" : "set the limit to \(size.title)"
        case (let held?, let size?):
            let verb = size.mebibytes > held.mebibytes ? "raise" : "lower"
            return "\(verb) the limit from \(held.title) to \(size.title)"
        case (let held?, nil): return "lower the limit from \(held.title) to macOS's own 1 GB"
        case (nil, nil): return "put back macOS's own limit of 1 GB"
        }
    }

    /// The lines under the switch that warn: the patch on disk reaches no
    /// bottle any more, or the size shown does not fit on the disk.
    public func shaderCacheWarnings(for runner: Runner) -> [String] {
        guard let cache = runner.shaderCache else { return [] }
        if shaderCacheOnDisk(runner) != .off, let lost = cache.lostEffect { return [lost] }
        return [shaderCacheSizeShown(for: runner).flatMap(cache.lowSpace)].compactMap { $0 }
    }

    nonisolated public static let shaderCacheCrossOverOnly = "Only CrossOver's bottles can load Cuvee's library."
    nonisolated public static let shaderCacheNotFound = "Its ntdll.so was not found."
}
