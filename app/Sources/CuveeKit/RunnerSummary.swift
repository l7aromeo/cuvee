import Foundation

extension RunnerKind {
    /// The card Cuvee's identity patch makes a runner of this family report:
    /// the RTX 5090 for CrossOver, the RTX 4090 for every Yaagl edition.
    public var patchedCard: String {
        switch self {
        case .crossover: "RTX 5090"
        case .yaagl: "RTX 4090"
        }
    }
}

extension Runner {
    /// What games on this runner see as their graphics card, as far as the
    /// engine's reading of its Wine tells: one short line for the sidebar.
    public var reportedCard: String {
        switch wine {
        case .original: "Apple GPU"
        case .patched: kind.patchedCard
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
    /// Patched by Cuvee and in the state Cuvee leaves it.
    case consistent
    /// Nothing of Cuvee's is on it.
    case untouched
    /// Something stops it from being patched, or it is half done.
    case needsAttention
}

extension AppModel {
    /// How many of a runner's own rows are ticked. Its bottles are counted
    /// apart: CrossOver's bottles are shared by every CrossOver install.
    public func queuedCount(of runner: Runner) -> Int {
        PatchSection.allCases.filter { isSelected(runner.path, in: $0) }.count
    }

    /// The runner's dot: queued changes first, then whatever needs the
    /// user, then whether Cuvee has changed it at all.
    public func status(of runner: Runner) -> RunnerStatus {
        if queuedCount(of: runner) > 0 { return .queued }
        if !runner.blockers.isEmpty { return .needsAttention }
        switch runner.wine {
        case .patched: return .consistent
        case .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned, .unsupported, .missing:
            return .needsAttention
        case .original:
            return Self.isCuveeInstall(runner.gptk) || Self.isCuveeInstall(runner.dxmt) ? .consistent : .untouched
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
