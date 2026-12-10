import Foundation

/// The switch that hides WINELOADER from a CrossOver's games. It reads on
/// only when every file is hidden (the badge reads Patched); turning it
/// away from what the disk holds queues the change as a row is ticked, and
/// turning it back drops it. Partly hidden and Not signed read off, so
/// turning it on completes or signs again.
extension AppModel {
    /// Whether every file of `runner` hides WINELOADER now.
    func wineloaderHiddenOnDisk(_ runner: Runner) -> Bool {
        runner.wineloader == .patched
    }

    /// The switch's position: the queued change while one is, otherwise
    /// what the disk holds.
    public func wineloaderShown(for runner: Runner) -> Bool {
        let onDisk = wineloaderHiddenOnDisk(runner)
        return isSelected(runner.path, in: .wineloader) ? !onDisk : onDisk
    }

    /// Why the switch cannot be turned now; nil when it can.
    public func wineloaderHint(for runner: Runner) -> String? {
        if run.isRunning { return busyNote }
        if case .unavailable(let reason) = eligibility(of: runner, in: .wineloader) { return reason }
        return nil
    }

    /// Turns the switch to `on`: a change from the disk is queued, and a
    /// turn back to the disk drops it.
    public func setWineloaderShown(_ on: Bool, for runner: Runner) {
        guard on != wineloaderShown(for: runner) else { return }
        let queues = on != wineloaderHiddenOnDisk(runner)
        // A queued change can always be dropped, as a ticked row can be
        // unticked while its runner is held.
        guard !run.isRunning, !queues || wineloaderHint(for: runner) == nil else { return }
        setSelected(queues, runner.path, in: .wineloader)
    }

    /// What turning the switch does to `runner`, as its queued line says
    /// it; nil where the switch is unavailable.
    func wineloaderEligibility(of runner: Runner) -> Eligibility {
        switch runner.wineloader {
        case nil: .unavailable(Self.wineloaderCrossOverOnly)
        case .original?: .change("hide WINELOADER from games")
        case .patched?: .change("show WINELOADER to games again, putting back CrossOver's own files")
        case .partlyPatched?, .patchedUnsigned?, .patchedEarlierIdentity?:
            .change("hide WINELOADER from games in every file")
        case .unsupported(let reason)?: .unavailable(reason)
        case .missing?: .unavailable(Self.wineloaderNotFound)
        }
    }

    /// The job the queued switch runs on `runner`.
    func wineloaderJob(of runner: Runner) -> Job {
        .setWineloaderHidden(runner: runner.path, hidden: !wineloaderHiddenOnDisk(runner))
    }

    /// True when some file of `runner` hides WINELOADER, so Restore
    /// Originals puts CrossOver's own files back.
    func wineloaderRestorable(_ runner: Runner) -> Bool {
        switch runner.wineloader {
        case .patched?, .partlyPatched?, .patchedUnsigned?, .patchedEarlierIdentity?: true
        case .original?, .unsupported?, .missing?, nil: false
        }
    }

    public static let wineloaderCrossOverOnly = "Only CrossOver's Wine can hide WINELOADER."
    public static let wineloaderNotFound = "Its ntdll.so and launcher were not found."
}
