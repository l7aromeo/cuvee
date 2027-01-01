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
        case .anotherVersion: "Another version's edit"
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
    /// family, and each of their pages shows them, so each counts them. A
    /// page put back whole is one change.
    public func queuedCount(of runner: Runner) -> Int {
        let ownRows = PatchSection.allCases.filter { isSelected(runner.path, in: $0) }.count
        let bottleRows = pageBottles(on: runner).reduce(0) { count, bottle in
            count + PatchSection.allCases.filter { isSelected(bottle.path, in: $0) }.count
        }
        let shown = Set([runner.path] + pageBottles(on: runner).map(\.path))
        let turnedOff = rowsTurnedOff.filter { shown.contains($0.target) }.count
        return ownRows + bottleRows + turnedOff + (isPutBackQueued(on: runner) ? 1 : 0)
    }

    /// Whether the runner's reading, or a bottle on its page as the runner
    /// runs it, tells games a card or driver other than the one picked.
    public func gamesAreToldAnotherCard(on runner: Runner) -> Bool {
        let readings =
            [gamesSee[runner.path]?.value]
            + pageBottles(on: runner).map { gamesSee(of: $0, on: runner)?.value }
        return readings.contains { $0?.tellsAnother ?? false }
    }

    /// Whether something Cuvee changed on `runner` leaves games told another
    /// card than the one picked: its Wine is patched as another, which holds
    /// before anything is read, or a reading says so. A runner Cuvee never
    /// changed tells the Apple GPU as shipped, which is no fault.
    func toldAnotherCard(on runner: Runner) -> Bool {
        guard Self.isChangedByCuvee(runner) else { return false }
        return patchedOtherCard(of: runner) != nil || gamesAreToldAnotherCard(on: runner)
    }

    /// Whether Cuvee has written to the runner: its identity in Wine, or a
    /// GPTK or DXMT it installed.
    nonisolated static func isChangedByCuvee(_ runner: Runner) -> Bool {
        switch runner.wine {
        case .patched, .partlyPatched, .patchedUnsigned: true
        case .original, .patchedEarlierIdentity, .unsupported, .anotherVersion, .missing:
            isCuveeInstall(runner.gptk) || isCuveeInstall(runner.dxmt)
        }
    }

    /// The runner's dot: queued changes first, then whatever needs the
    /// user, then whether Cuvee has changed it at all.
    public func status(of runner: Runner) -> RunnerStatus {
        if queuedCount(of: runner) > 0 { return .queued }
        if !runner.blockers.isEmpty || toldAnotherCard(on: runner) { return .needsAttention }
        switch runner.wine {
        case .patched: return .consistent
        case .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned, .unsupported, .anotherVersion, .missing:
            return .needsAttention
        case .original:
            return Self.isChangedByCuvee(runner) ? .consistent : .untouched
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

    /// What a runner's Wine state means for the user, where the badge
    /// alone is terse, and what the button beside it does. An earlier tool's
    /// identity names the card that moves it to: the one picked, or with none,
    /// the one it holds.
    public func wineNote(of runner: Runner) -> String? {
        switch runner.wine {
        case .patchedEarlierIdentity:
            "Patched by the earlier scripts (driver \(Self.earlierScriptsDriver)). \(Self.switchUpdateEarlier) moves it to the "
                + "\(card(for: runner).title) with driver \(Self.cuveeDriver)."
        case .partlyPatched:
            "Some of its files are patched and others not. \(Self.switchUpdatePartly) patches the rest."
        case .patchedUnsigned:
            "Patched, but not signed: CrossOver cannot load it. \(Self.switchUpdateUnsigned) makes it load."
        default: nil
        }
    }

    /// The driver the earlier scripts' identity reports, as the engine's
    /// table of earlier tools holds it.
    static let earlierScriptsDriver = "621.24"

    /// The driver Cuvee's identities report: 999.99, the highest number a
    /// driver's five digits hold, so no driver a game asks for is newer.
    static let cuveeDriver = "999.99"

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

    /// What each bottle `runner` can run holds of the GPU identity, for the
    /// row's info text; nil where there is no bottle.
    public func identityBottlesNote(of runner: Runner) -> String? {
        let held = runnableBottles(on: runner).map { bottle in
            switch bottle.identity {
            case .set, .notSet: "\(bottle.name) holds \(bottle.card.map { "the \($0.title)" } ?? "no card of Cuvee's")"
            case .ownValues(let keys): "\(bottle.name) keeps its own \(keys.joined(separator: ", "))"
            case .partial(let missing): "\(bottle.name) is partly set, missing \(missing.joined(separator: ", "))"
            case .notApplicable(let reason): "\(bottle.name): \(reason)"
            }
        }
        guard !held.isEmpty else { return nil }
        return "\(runner.kind.title) bottles follow this patch. " + held.joined(separator: "; ") + "."
    }

    /// The sections in which a runner has something to change: GPU
    /// identity always, GPTK and DXMT where it has a place for them, and
    /// the Fixes and features switches on CrossOver.
    public func sections(of runner: Runner) -> [PatchSection] {
        PatchSection.allCases.filter { section in runners(in: section).contains { $0.path == runner.path } }
    }

    /// A runner's sections in the order its Components card shows them:
    /// what games are told of the runner first, the graphics components
    /// after.
    public func componentRows(of runner: Runner) -> [PatchSection] {
        let sections = sections(of: runner)
        return Self.componentOrder.filter(sections.contains)
    }

    /// The Components card's order of rows. The launcher variables, CPU,
    /// video, shader cache and ray tracing switches sit in the Fixes and
    /// features row, which `.wineloader` stands for.
    static let componentOrder: [PatchSection] = [.wine, .wineloader, .gptk, .dxmt]

    /// The row on a runner's page that shows the running download: the
    /// runner's own row of the download's section when the job is for it;
    /// nil on any other page. A job's bottles take the build of a CrossOver
    /// of the job, whose page shows the download on its own row.
    public func downloadRow(onPageOf runner: Runner) -> ResultKey? {
        guard let download, download.targets.contains(runner.path) else { return nil }
        return ResultKey(download.section, runner.path)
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

    /// The bottles `runner`'s page shows: its family's, but for those it
    /// cannot run, which are Arm bottles where it has no Arm Wine.
    public func pageBottles(on runner: Runner) -> [Bottle] {
        pageBottles(of: runner.kind).filter(runner.runs)
    }

    /// The bottles of `runner`'s family it cannot run and so leaves off its
    /// page, though they have rows on others.
    public func hiddenArmBottles(on runner: Runner) -> [Bottle] {
        pageBottles(of: runner.kind).filter { !runner.runs($0) }
    }

    /// Every bottle of `runner`'s family it can run, with a row or not.
    public func runnableBottles(on runner: Runner) -> [Bottle] {
        bottles.filter(runner.runs)
    }

    /// Whether the bottle picker on `runner`'s page offers the folder at
    /// `url`: not an Arm bottle Cuvee has read where `runner` has no Arm
    /// Wine. A folder it has not read is offered, since reading one takes
    /// the engine, which the picker cannot wait for.
    public func canPickBottle(at url: URL, on runner: Runner) -> Bool {
        let folder = url.standardizedFileURL.pathComponents
        guard let bottle = bottles.first(where: { $0.path.standardizedFileURL.pathComponents == folder }) else {
            return true
        }
        return bottle.arch != .arm || runner.armBottles
    }
}
