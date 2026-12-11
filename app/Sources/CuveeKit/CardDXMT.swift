import Foundation

/// A runner's GPU identity, ticked by hand or by a card pick, brings Cuvee's
/// DXMT NVAPI along in the same Apply when it tells another card: the
/// runner's, with the build it holds, so only the card changes, and each
/// DXMT bottle's copy of it. Any other DXMT keeps its remedy, and a bottle
/// without Cuvee's copies is not set up by it.
extension AppModel {
    /// What installing the build `runner` holds again does to its NVAPI
    /// when Cuvee's DXMT there tells another card than the one picked: the
    /// phrase its row gives. Nil when it tells the picked card, when Cuvee
    /// left its NVAPI as DXMT ships it, or when it is not Cuvee's.
    func nvapiCardChange(of runner: Runner) -> String? {
        guard Self.isCuveeInstall(runner.dxmt), let told = runner.dxmtCard,
            let held = heldDXMTBuild(of: runner), chosenDXMTBuild(for: runner)?.id == held.id
        else { return nil }
        let wanted = card(for: runner)
        guard wanted != told else { return nil }
        return "install \(held.shortName) again so its NVAPI tells the \(wanted.title) instead of the \(told.title)"
    }

    /// What copying Cuvee's DXMT into `bottle` again does to its NVAPI when
    /// its copy tells another card than the CrossOver it copies from will
    /// once the queued changes are made; nil when they agree, or when its
    /// copy is not Cuvee's.
    func bottleNVAPICardChange(of bottle: Bottle) -> String? {
        guard let told = bottle.dxmtCard, let source = dxmtSource(), let wanted = nvapiCardAfterApply(of: source),
            wanted != told
        else { return nil }
        return "copy Cuvee's DXMT into it again so its NVAPI tells the \(wanted.title) instead of the \(told.title)"
    }

    /// The CrossOver whose DXMT a bottle's copies come from in the next
    /// Apply, as the engine takes them: the first ticked for DXMT, else the
    /// only one with Cuvee's DXMT. Nil when more than one has it and none is
    /// ticked, since which one the engine takes is not the window's to say.
    func dxmtSource() -> Runner? {
        if let ticked = firstTickedCrossOver(in: .dxmt) { return ticked }
        let cuvees = runners.filter { $0.kind == .crossover && Self.isCuveeInstall($0.dxmt) }
        return cuvees.count == 1 ? cuvees.first : nil
    }

    /// The card `runner`'s DXMT NVAPI tells once the queued changes are
    /// made: the picked card when its DXMT row is ticked, else the card it
    /// tells now.
    private func nvapiCardAfterApply(of runner: Runner) -> Card? {
        isSelected(runner.path, in: .dxmt) ? card(for: runner) : runner.dxmtCard
    }

    /// Ticks what brings Cuvee's DXMT along to the card `runner`'s ticked
    /// GPU identity applies: its DXMT row, with the build it holds picked
    /// when no build is, and each DXMT bottle of its family whose copy would
    /// then tell another card. Each tick belongs to that GPU identity tick
    /// and goes with it, or once its card no longer changes. Rows the user
    /// ticked, and a build they picked, stay as they are.
    func queueDXMTForIdentity(of runner: Runner) {
        guard isSelected(runner.path, in: .wine) else { return }
        let owned = PickState(identityOf: runner.path)
        if dxmtPicks[runner.path] == nil, !isSelected(runner.path, in: .dxmt), let held = heldDXMTBuild(of: runner) {
            setDXMTPick(held.id, for: runner)
            if nvapiCardChange(of: runner) != nil, eligibility(of: runner, in: .dxmt).changesDisk {
                selection[.dxmt, default: []].insert(runner.path)
                pickTicks[ResultKey(.dxmt, runner.path)] = owned
            } else {
                dxmtPicks[runner.path] = nil
            }
        }
        for bottle in bottles(in: .dxmt)
        where bottle.runner == runner.kind && !isSelected(bottle.path, in: .dxmt)
            && bottleNVAPICardChange(of: bottle) != nil && eligibility(of: bottle, in: .dxmt).changesDisk
        {
            selection[.dxmt, default: []].insert(bottle.path)
            pickTicks[ResultKey(.dxmt, bottle.path)] = owned
        }
        settlePickTicks()
    }

    /// For each runner whose GPU identity is queued while its Cuvee DXMT
    /// keeps telling another card, what Review says and why: its DXMT row
    /// is not ticked, and nothing else brings that NVAPI along.
    public var dxmtKeepsEarlierCard: [String] {
        runners.compactMap { runner in
            guard isSelected(runner.path, in: .wine), !isSelected(runner.path, in: .dxmt),
                Self.isCuveeInstall(runner.dxmt), let told = runner.dxmtCard, told != card(for: runner)
            else { return nil }
            let why =
                unavailableReason(.dxmt) ?? dxmtBuilds.failure ?? runner.blockers.first?.message
                ?? (heldDXMTBuild(of: runner) == nil
                    ? "DXMT's builds do not list the build it holds."
                    : "its DXMT row is not ticked.")
            return "\(runner.name)'s DXMT NVAPI keeps telling the \(told.title): \(why)"
        }
    }

    // MARK: - Activity

    /// What a job is about to do, as Activity says it before the job's own
    /// lines: its section, then each target with what its row said it
    /// would do. Read before the job runs, while the rows still say it.
    func jobHeader(_ job: Job, in section: PatchSection) -> String {
        let parts = job.targets.map { target in
            let isRunner = runners.contains { $0.path == target }
            let name = isRunner ? name(of: target) : Self.theBottle(name(of: target))
            return "for \(name): \(whatItDoes(target, in: section, job: job))"
        }
        return "\(section.title) " + parts.joined(separator: "; ") + "."
    }

    private func whatItDoes(_ target: URL, in section: PatchSection, job: Job) -> String {
        switch job {
        case .restoreWineIdentity, .restoreGPTK, .restoreDXMT, .setWineloaderHidden(_, false),
            .setLauncherEnv(_, false):
            return "put back what Cuvee replaced"
        default: break
        }
        let eligibility: Eligibility
        if let runner = runners.first(where: { $0.path == target }) {
            eligibility = self.eligibility(of: runner, in: section)
            if case .available = eligibility, let first = firstChange(of: runner, in: section) { return first }
        } else if let bottle = bottles.first(where: { $0.path == target }) {
            eligibility = self.eligibility(of: bottle, in: section)
        } else {
            return "apply"
        }
        return switch eligibility {
        case .change(let phrase): phrase
        case .redo: "do it again from scratch"
        case .available, .unavailable, .keeps: "apply"
        }
    }

    // MARK: - Words

    /// How the window names a bottle in a sentence, so one named like a
    /// component, such as "DXMT", reads as a bottle.
    nonisolated static func theBottle(_ name: String) -> String {
        "the bottle “\(name)”"
    }
}
