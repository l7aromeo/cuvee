import Foundation

extension Runner {
    /// What games on this runner see as their graphics card, as far as the
    /// engine's reading of its Wine tells: one short line for the sidebar.
    public var reportedCard: String {
        switch wine {
        case .original: "Apple GPU"
        case .patched: card?.title ?? "NVIDIA card"
        case .patchedEarlierIdentity: "Earlier RTX identity"
        case .partlyPatched: "Partly patched"
        case .patchedUnsigned: "Patch not signed"
        case .unsupported: "Build not supported"
        case .missing: "Wine not found"
        }
    }
}

/// How a runner stands at a glance, for the dot beside it in the sidebar.
public enum RunnerStatus: Sendable, Equatable {
    /// Something of it is ticked and waits for Apply.
    case queued
    /// Cuvee's change is in and consistent: Wine patched, or Cuvee's GPTK
    /// or DXMT installed.
    case consistent
    /// Nothing of Cuvee's is on it.
    case untouched
    /// Something stops it from being patched, it is half done, or games on
    /// it are told another card than the one picked.
    case needsAttention
}

extension AppModel {
    /// How many rows on a runner's page are ticked: its own and its
    /// family's bottles'. The bottles are shared by every install of the
    /// family, and each of their pages shows them, so each counts them.
    public func queuedCount(of runner: Runner) -> Int {
        let ownRows = PatchSection.allCases.filter { isSelected(runner.path, in: $0) }.count
        let bottleRows = pageBottles(of: runner.kind).reduce(0) { count, bottle in
            count + PatchSection.allCases.filter { isSelected(bottle.path, in: $0) }.count
        }
        return ownRows + bottleRows
    }

    /// Whether the runner's reading, or a bottle on its page as the runner
    /// runs it, tells games a card or driver other than the one picked.
    public func gamesAreToldAnotherCard(on runner: Runner) -> Bool {
        let readings =
            [gamesSee[runner.path]?.value]
            + pageBottles(of: runner.kind).map { gamesSee(of: $0, on: runner)?.value }
        return readings.contains { $0?.tellsAnother ?? false }
    }

    /// Whether games on `runner` are told another card than the one picked:
    /// its Wine is patched as another, which holds before anything is read,
    /// or a reading says so.
    func toldAnotherCard(on runner: Runner) -> Bool {
        patchedOtherCard(of: runner) != nil || gamesAreToldAnotherCard(on: runner)
    }

    /// The runner's dot: queued changes first, then whatever needs the
    /// user, then whether Cuvee has changed it at all.
    public func status(of runner: Runner) -> RunnerStatus {
        if queuedCount(of: runner) > 0 { return .queued }
        if !runner.blockers.isEmpty || toldAnotherCard(on: runner) { return .needsAttention }
        switch runner.wine {
        case .patched: return .consistent
        case .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned, .unsupported, .missing:
            return .needsAttention
        case .original:
            return Self.isCuveeInstall(runner.gptk) || Self.isCuveeInstall(runner.dxmt) ? .consistent : .untouched
        }
    }

    /// What the runner's dot means, in words: for VoiceOver and the sidebar's
    /// help. "Patched" only when Wine is; otherwise what of Cuvee's is there.
    public func statusLabel(of runner: Runner) -> String {
        switch status(of: runner) {
        case .queued: "Changes queued"
        case .needsAttention:
            toldAnotherCard(on: runner)
                ? "Needs attention: games are told another card" : "Needs attention"
        case .untouched: "Not changed by Cuvee"
        case .consistent:
            if case .patched = runner.wine {
                "Patched"
            } else {
                "\(Self.cuveeParts(of: runner)) installed, Wine not patched"
            }
        }
    }

    /// The line under a runner's name in the sidebar: the card Wine reports,
    /// what of Cuvee's is there besides when Wine is not patched, and how
    /// many changes are queued.
    public func subtitle(of runner: Runner) -> String {
        var parts = [runner.reportedCard]
        if case .original = runner.wine, Self.isCuveeInstall(runner.gptk) || Self.isCuveeInstall(runner.dxmt) {
            parts.append(Self.cuveeParts(of: runner))
        }
        let queued = queuedCount(of: runner)
        if queued > 0 { parts.append("\(queued) queued") }
        return parts.joined(separator: " · ")
    }

    /// The components Cuvee installed on a runner, as "Cuvee's GPTK",
    /// "Cuvee's DXMT" or "Cuvee's GPTK and DXMT".
    static func cuveeParts(of runner: Runner) -> String {
        let parts = [
            isCuveeInstall(runner.gptk) ? "GPTK" : nil,
            isCuveeInstall(runner.dxmt) ? "DXMT" : nil,
        ].compactMap { $0 }
        return "Cuvee's " + parts.joined(separator: " and ")
    }

    /// The bottles the runner's own GPU identity job failed on or left
    /// alone in its last run, each as one line. A bottle another install's
    /// job changed is that install's to tell.
    public func identityBottleProblems(of runner: Runner) -> [String] {
        bottles.filter { $0.runner == runner.kind }.compactMap { bottle in
            let key = ResultKey(.wine, bottle.path)
            guard resultRunners[key]?.contains(runner.path) == true else { return nil }
            switch results[key] {
            case .failed(let why): return "\(bottle.name): failed: \(why)"
            case .refused(let why): return "\(bottle.name): left alone: \(why)"
            default: return nil
            }
        }
    }

    /// The sections in which a runner has a row: GPU identity always, GPTK
    /// and DXMT where it has a place for them.
    public func sections(of runner: Runner) -> [PatchSection] {
        PatchSection.allCases.filter { section in runners(in: section).contains { $0.path == runner.path } }
    }

    /// The row on a runner's page that shows the running download: the
    /// runner's own row of the download's section when the job is for it,
    /// otherwise the first of the job's bottles the page shows. One row at
    /// most, so a page never shows the same download twice; nil when
    /// nothing on the page is what downloads.
    public func downloadRow(onPageOf runner: Runner) -> ResultKey? {
        guard let download else { return nil }
        if download.targets.contains(runner.path) { return ResultKey(download.section, runner.path) }
        let shown = Set(pageBottles(of: runner.kind).map(\.path))
        return download.targets.first { shown.contains($0) }.map { ResultKey(download.section, $0) }
    }

    /// The bottles shown on a page of a runner family: each of its bottles
    /// that has a row in some section or whose settings cannot be read, so
    /// the page says why, once, in the engine's order. A Yaagl
    /// edition has none; its prefix is part of it.
    public func pageBottles(of kind: RunnerKind) -> [Bottle] {
        bottles.filter { bottle in
            bottle.runner == kind
                && (bottle.unreadable != nil || PatchSection.allCases.contains { bottles(in: $0).contains(bottle) })
        }
    }
}
