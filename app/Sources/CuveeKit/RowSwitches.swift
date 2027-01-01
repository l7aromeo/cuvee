import Foundation

/// A row of a runner's page with a switch of its own beside those of Fixes
/// and features: a runner's GPU identity, GPTK or DXMT, or a bottle's GPTK or
/// DXMT on the page of a CrossOver that runs it.
public enum RowOwner: Sendable {
    case runner(Runner)
    case bottle(Bottle, on: Runner)

    /// The runner whose page shows the row.
    var page: Runner {
        switch self {
        case .runner(let runner): runner
        case .bottle(_, let page): page
        }
    }

    var path: URL {
        switch self {
        case .runner(let runner): runner.path
        case .bottle(let bottle, _): bottle.path
        }
    }
}

/// The button in a row's info that does the row again from scratch.
public struct RowAgain: Sendable, Hashable {
    public let title: String
    /// What the row has already, and what the button does.
    public let says: String
}

/// The switches of those rows. A row reads on while any of Cuvee's change is
/// in place, since games use what is there. Turned on, it is ticked as a
/// queued change; turned off, it is queued to go back to what the vendor
/// ships. Turned back to what the disk holds, it is queued for nothing.
/// Nothing changes before Apply, which puts rows back first.
///
/// A row is ticked or turned off, never both, and a bottle's is queued on one
/// page at a time. The page's other rows wait on what a row will be: none is
/// ticked that needs GPTK or DXMT of one turned off.
extension AppModel {
    // MARK: - What it shows

    /// Where the change queued on `owner`'s row is kept, as its outcome is.
    public func rowKey(_ section: PatchSection, of owner: RowOwner) -> ResultKey {
        switch owner {
        case .runner(let runner): ResultKey(section, runner.path)
        case .bottle(let bottle, let page): resultKey(of: bottle.path, in: section, on: page.path)
        }
    }

    /// Whether any of Cuvee's change is in `owner`'s row, whole or not.
    func rowInPlace(_ section: PatchSection, of owner: RowOwner) -> Bool {
        switch (section, owner) {
        case (.wine, .runner(let runner)): return runner.wine.isInPlace
        case (.gptk, .runner(let runner)): return Self.isCuveeInstall(runner.gptk)
        case (.dxmt, .runner(let runner)): return Self.isCuveeInstall(runner.dxmt)
        case (_, .bottle(let bottle, _)):
            guard let copier = section.copier else { return false }
            return bottle.files(of: copier)?.isInPlace
                ?? Self.isCuveeInstall(copier == .gptk ? bottle.gptk : bottle.dxmt)
        default: return false
        }
    }

    /// The switch's position: what is queued on the row's page, otherwise
    /// what the disk holds. While the whole page is queued to go back, a row
    /// that goes with it reads off.
    public func rowShown(_ section: PatchSection, of owner: RowOwner) -> Bool {
        if isPutBackQueued(on: owner.page) { return rowInPlace(section, of: owner) && !goesWithPage(section, owner) }
        if isTicked(section, owner) { return true }
        if rowsTurnedOff.contains(rowKey(section, of: owner)) { return false }
        if case .keeps = eligibility(section, owner) { return true }
        return rowInPlace(section, of: owner)
    }

    /// Why the switch cannot be turned now; nil when it can. What is queued
    /// can be taken back while its runner is held.
    public func rowHint(_ section: PatchSection, of owner: RowOwner) -> String? {
        if run.isRunning { return busyNote ?? Self.remedyWaitsForRun }
        if rowsTurnedOff.contains(rowKey(section, of: owner)) { return nil }
        guard rowInPlace(section, of: owner) else {
            if isTicked(section, owner) { return nil }
            // As it is now, with what holds the runner.
            let now =
                if case .runner(let runner) = owner { eligibility(of: runner, in: section) } else {
                    eligibility(section, owner)
                }
            switch now {
            case .unavailable(let reason), .keeps(let reason): return reason
            case .available, .change, .redo: return nil
            }
        }
        return whyItStays(section, owner)
    }

    /// Why a row that is on cannot be turned off now: something holds the
    /// runner, or there is no original to put back.
    private func whyItStays(_ section: PatchSection, _ owner: RowOwner) -> String? {
        if let reason = unavailableReason(section) { return reason }
        switch owner {
        case .runner(let runner): return restoreWaits(runner: runner) ?? rowStays(section, of: runner)
        case .bottle(let bottle, let page):
            if let reason = waitsForPutBack(on: page) ?? bottle.unreadableNote { return reason }
            return canRestore(bottle: bottle, in: section) ? nil : Self.nothingToPutBackInBottle
        }
    }

    /// Why `runner`'s GPTK or DXMT stays for good, with the way to get its
    /// own back: the original was never kept. Nil where it can go back.
    private func rowStays(_ section: PatchSection, of runner: Runner) -> String? {
        switch section {
        case .gptk where Self.isCuveeInstall(runner.gptk): Self.gptkCannotKeep(runner)
        case .dxmt where Self.isCuveeInstall(runner.dxmt): Self.dxmtCannotKeep(runner)
        default: nil
        }
    }

    /// What the row's line says of a switch that cannot be turned on, or of a
    /// row that is on but cannot be made whole; nil where nothing is wanting.
    public func rowReason(_ section: PatchSection, of owner: RowOwner) -> String? {
        guard case .unavailable(let reason) = eligibility(section, owner), !isWhole(section, owner) else { return nil }
        return reason
    }

    /// What the row's line says of a switch that is fine as it stands but
    /// cannot be turned: it keeps the vendor's own, or there is no original
    /// to go back to.
    public func rowKeeps(_ section: PatchSection, of owner: RowOwner) -> String? {
        if case .keeps(let state) = eligibility(section, owner) { return state }
        guard case .runner(let runner) = owner else { return nil }
        return rowStays(section, of: runner)
    }

    /// Whether all of Cuvee's change is in the row.
    private func isWhole(_ section: PatchSection, _ owner: RowOwner) -> Bool {
        switch owner {
        case .runner(let runner): section == .wine ? runner.wine == .patched : rowInPlace(section, of: owner)
        case .bottle(let bottle, _):
            section.copier.flatMap(bottle.files(of:)).map { $0 == .patched } ?? rowInPlace(section, of: owner)
        }
    }

    // MARK: - Turning it

    /// Turns the row's switch to `on`.
    public func setRowShown(_ on: Bool, _ section: PatchSection, of owner: RowOwner) {
        guard on != rowShown(section, of: owner), rowHint(section, of: owner) == nil else { return }
        let key = rowKey(section, of: owner)
        guard on else {
            guard rowInPlace(section, of: owner) else { return tick(false, section, owner) }
            return turnOff(key, on: owner.page)
        }
        if rowsTurnedOff.contains(key) { takeBackTurnedOff(key) } else { tick(true, section, owner) }
    }

    /// Queues the row at `key` of `page`'s page to go back, in place of any
    /// change queued on it, on whichever page.
    private func turnOff(_ key: ResultKey, on page: Runner) {
        // What was ticked goes first, and with it what it brought along.
        if isSelected(key.target, in: key.section) { setSelected(false, key.target, in: key.section) }
        rowsTurnedOff = rowsTurnedOff.filter { $0.section != key.section || $0.target != key.target }
        rowsTurnedOff.insert(key)
        pagesTurnedOn.subtract([page.path])
        ticksChangedSinceRun = true
        // A row that needed this one loses its tick, as a bottle's GPTK does.
        pruneSelection()
    }

    /// Keeps the row at `key` as it is after all.
    func takeBackTurnedOff(_ key: ResultKey) {
        guard rowsTurnedOff.remove(key) != nil else { return }
        ticksChangedSinceRun = true
    }

    private func tick(_ on: Bool, _ section: PatchSection, _ owner: RowOwner) {
        switch owner {
        case .runner(let runner): setSelected(on, runner.path, in: section)
        case .bottle(let bottle, let page): setSelected(on, bottle.path, in: section, on: page.path)
        }
    }

    /// Whether the row is ticked on its own page.
    private func isTicked(_ section: PatchSection, _ owner: RowOwner) -> Bool {
        switch owner {
        case .runner(let runner): isSelected(runner.path, in: section)
        case .bottle(let bottle, let page): isSelected(bottle.path, in: section, on: page.path)
        }
    }

    /// What ticking the row does, once what holds its runner is cleared.
    private func eligibility(_ section: PatchSection, _ owner: RowOwner) -> Eligibility {
        switch owner {
        case .runner(let runner): eligibility(of: runner.cleared, in: section)
        case .bottle(let bottle, let page): eligibility(of: bottle, in: section, on: page)
        }
    }

    // MARK: - The button beside its badge

    /// The button that brings a row that is on up to date, puts it right or
    /// moves it to the version picked; nil where it is whole and as picked,
    /// where no build is chosen yet, and where it is off. Once the row is
    /// ticked it takes that back.
    public func rowUpdate(_ section: PatchSection, of owner: RowOwner) -> SwitchUpdate? {
        guard rowInPlace(section, of: owner), !isPutBackQueued(on: owner.page), rowShown(section, of: owner) else {
            return nil
        }
        if isTicked(section, owner) { return SwitchUpdate(title: Self.switchUpdateUndo, hint: busyNote) }
        let does = eligibility(section, owner)
        guard let title = updateTitle(section, owner, does) else { return nil }
        let holds: String? = if case .runner(let runner) = owner { runner.blockers.first?.message } else { nil }
        var phrase: String? = nil
        if case .change(let change) = does { phrase = Self.sentence(change) }
        return SwitchUpdate(title: title, hint: busyNote ?? holds, does: phrase)
    }

    private func updateTitle(_ section: PatchSection, _ owner: RowOwner, _ does: Eligibility) -> String? {
        switch does {
        case .unavailable, .keeps: return nil
        case .redo:
            return rowsLeftToDo(on: owner.page).contains(ResultKey(section, owner.path)) ? Self.switchUpdatePartly : nil
        case .available:
            // Which version would come is not known yet.
            guard !isWhole(section, owner) else { return nil }
            guard case .runner(let runner) = owner else { return Self.switchUpdatePartly }
            return switch runner.wine {
            case .patchedEarlierIdentity: Self.switchUpdateEarlier
            case .patchedUnsigned: Self.switchUpdateUnsigned
            default: Self.switchUpdatePartly
            }
        case .change:
            guard case .runner(let runner) = owner else { return Self.switchUpdateEarlier }
            if section == .wine { return "Patch as \(card(for: runner).title)" }
            // The Build picker asks for one first: none is chosen that a
            // button could install.
            if section == .dxmt, awaitsDXMTBuild(for: runner) { return nil }
            guard case .other(_, let chosen, let order, _)? = heldBesidePicker(section, runner), order != .older else {
                return Self.switchUpdateEarlier
            }
            return "Install \(chosen)"
        }
    }

    /// Queues what the button beside the row's badge says, or takes it back.
    public func toggleRowUpdate(_ section: PatchSection, of owner: RowOwner) {
        guard let update = rowUpdate(section, of: owner), update.hint == nil else { return }
        tick(!isTicked(section, owner), section, owner)
    }

    /// The button in the row's info that does it again from scratch, which a
    /// whole and current row needs next to never; nil where it cannot, and
    /// once something is queued on it.
    public func rowAgain(_ section: PatchSection, of owner: RowOwner) -> RowAgain? {
        guard rowInPlace(section, of: owner), rowShown(section, of: owner), !isTicked(section, owner),
            rowUpdate(section, of: owner) == nil, rowBlocked(owner) == nil,
            case .redo(let has) = eligibility(section, owner)
        else { return nil }
        let title =
            switch (section, owner) {
            case (.wine, _): "Patch Again"
            case (_, .runner): "Install Again"
            case (_, .bottle): "Copy Again"
            }
        return RowAgain(
            title: title, says: "\(has) \(title) does it from scratch; the kept originals stay as they are.")
    }

    /// Why nothing can be queued on the row now.
    private func rowBlocked(_ owner: RowOwner) -> String? {
        if run.isRunning { return busyNote ?? Self.remedyWaitsForRun }
        if case .runner(let runner) = owner { return restoreWaits(runner: runner) }
        return waitsForPutBack(on: owner.page)
    }

    public func doRowAgain(_ section: PatchSection, of owner: RowOwner) {
        guard rowAgain(section, of: owner) != nil else { return }
        tick(true, section, owner)
    }

    // MARK: - What the rows that hang on it see

    /// Whether the row of `target` in `section` goes back in the next Apply,
    /// on whichever page it was turned off: not while the switch for
    /// everything asks what would be with it on.
    func goesBack(_ section: PatchSection, _ target: URL) -> Bool {
        rowsTurnedOff.contains { $0.section == section && $0.target == target }
            && !AlsoTicked.rows.contains(ResultKey(section, target))
    }

    /// Whether the row goes back with its page, which is queued to go back
    /// whole: a bottle another CrossOver needs does not.
    private func goesWithPage(_ section: PatchSection, _ owner: RowOwner) -> Bool {
        putBackSteps(on: owner.page).contains { step in
            guard step.section == section else { return false }
            if case .runner = owner { return step.ofRunner }
            return step.bottles.contains(owner.path)
        }
    }

    /// The rows turned off on `runner`'s page: its own and its bottles'.
    func rowsTurnedOff(on runner: Runner) -> [ResultKey] {
        rowsTurnedOff.filter { ($0.page ?? $0.target) == runner.path }
    }

    // MARK: - Reads of the disk

    /// Drops each row turned off that has nothing of Cuvee's left to take
    /// out, or that its page no longer shows or can no longer change.
    func settleTurnedOff() {
        rowsTurnedOff = rowsTurnedOff.filter { key in
            guard let owner = rowOwner(of: key), rowInPlace(key.section, of: owner) else { return false }
            switch owner {
            case .runner(let runner):
                return runner.blockers.allSatisfy(\.kind.holdsTick)
                    && whyItStays(key.section, .runner(runner.cleared)) == nil
            case .bottle(let bottle, _):
                return bottles(in: key.section).contains { $0.path == bottle.path }
                    && whyItStays(key.section, owner) == nil
            }
        }
    }

    /// The row at `key` as the last read left it; nil once its runner or
    /// bottle, or the page it is on, is gone.
    private func rowOwner(of key: ResultKey) -> RowOwner? {
        guard let page = key.page else { return runners.first { $0.path == key.target }.map { .runner($0) } }
        guard let runner = runners.first(where: { $0.path == page }),
            let bottle = bottles.first(where: { $0.path == key.target }),
            runner.runs(bottle)
        else { return nil }
        return .bottle(bottle, on: runner)
    }

    // MARK: - In Apply

    /// The jobs that put the rows turned off back, in the page's order, each
    /// bottle's alone so that one in use holds up no other. What a page put
    /// back whole takes along is left to it.
    var plannedTurnedOff: [(row: ResultKey, job: Job)] {
        let withPages = Set(
            plannedPutBacks.flatMap { _, job in job.targets.map { ResultKey(Self.section(of: job), $0) } })
        // The runners whose card is gone by then: bottles keep theirs while a
        // CrossOver still reports it.
        var restored = Set(runners.filter(isPutBackQueued(on:)).map(\.path))
        return rowsTurnedOffInOrder.compactMap { key in
            guard !withPages.contains(ResultKey(key.section, key.target)) else { return nil }
            let own = key.page == nil ? [key.target] : []
            let bottle = key.page == nil ? [] : [key.target]
            switch key.section {
            case .gptk: return (key, .restoreGPTK(runners: own, bottles: bottle))
            case .dxmt: return (key, .restoreDXMT(runners: own, bottles: bottle))
            case .wine:
                guard let runner = runners.first(where: { $0.path == key.target }) else { return nil }
                defer { restored.insert(runner.path) }
                return (
                    key,
                    .restoreWineIdentity(
                        runner: runner.path, bottles: identityRestoreBottles(of: runner, after: restored))
                )
            case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
                .framePacing:
                return nil
            }
        }
    }

    /// The rows turned off as Review and Apply take them: by section, runners
    /// before bottles, each in the order the engine lists them.
    var rowsTurnedOffInOrder: [ResultKey] {
        let places = (runners.map(\.path) + bottles.map(\.path)).enumerated()
        let place = Dictionary(places.map { ($1, $0) }, uniquingKeysWith: { first, _ in first })
        return PatchSection.allCases.flatMap { section in
            rowsTurnedOff.filter { $0.section == section }
                .sorted { place[$0.target, default: 0] < place[$1.target, default: 0] }
        }
    }

    // MARK: - Words

    /// What the row's line says of its queued change: on a bottle's row also
    /// that it is queued on another CrossOver's page.
    public func rowQueuedNote(_ section: PatchSection, of owner: RowOwner) -> String? {
        if rowsTurnedOff.contains(rowKey(section, of: owner)) { return "Queued to \(goingBack(section, owner))." }
        switch owner {
        case .runner(let runner): return queuedNote(of: runner.path, in: section)
        case .bottle(let bottle, let page):
            let other = rowsTurnedOff.first {
                $0.section == section && $0.target == bottle.path && $0.page != page.path
            }
            if let crossOver = runners.first(where: { $0.path == other?.page }) {
                return Self.turnedOffOnAnotherPage(crossOver.name)
            }
            return queuedNote(of: bottle.path, in: section, on: page.path)
        }
    }

    /// What turning the row off does, as a phrase.
    func goingBack(_ section: PatchSection, _ owner: RowOwner) -> String {
        guard case .runner(let runner) = owner else {
            return "take \(section.copier?.title ?? section.title)'s files out of this bottle, putting back its own"
        }
        let vendor = runner.kind.title
        guard let copier = section.copier else {
            return "report the Apple GPU again, putting back \(vendor)'s own files"
        }
        return "take Cuvee's \(copier.title) out, putting back what \(vendor) ships"
    }

    static func turnedOffOnAnotherPage(_ crossOver: String) -> String { "Queued to go back, on \(crossOver)'s page." }
    static let nothingToPutBackInBottle = "Cuvee kept no files of this bottle that it could put back."
}
