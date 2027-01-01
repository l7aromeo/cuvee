import Foundation

/// Rows taken as ticked beside the queued ones while the model is asked what
/// ticking them would make possible: a bottle's row waits on its CrossOver's
/// GPTK or DXMT, and the switches in front of D3DMetal on its GPTK.
enum AlsoTicked {
    @TaskLocal static var rows: Set<ResultKey> = []
}

/// How a row of a runner's page stands for the switch that turns everything
/// on, the one with the most to do first: a bottle with several rows stands
/// as the first of these any of them has.
private enum Standing: CaseIterable {
    /// Off, and it can be turned on.
    case off
    /// On, but from an earlier version, not whole, or with something left to
    /// do.
    case behind
    /// Its change is queued on this page.
    case queued
    /// On and current, or queued on another page.
    case on
    /// The page greys it out and says why.
    case greyedOut
}

/// A part of a runner's page as the switch's line counts it: a row of
/// Components, a Fixes and features switch, or a bottle, however many rows
/// it has.
enum PagePart: Hashable {
    case section(PatchSection)
    case bottle(URL)
}

/// The switch at the top of a runner's page that turns on everything the
/// page has and updates what is behind. It ticks the rows and turns the
/// switches the user could by hand, and no more: nothing changes before
/// Apply, and a card, a version or a setting they picked stays. A row the
/// page greys out stays too, and its line says how many there are.
///
/// It reads on once nothing that can be on is off or behind, what is queued
/// counted, so a row turned off turns it off too. Turned off itself, it takes
/// back what is queued on its page; with everything applied there is nothing
/// to take back, and it queues putting everything back (PutBack.swift).
extension AppModel {
    // MARK: - What it shows

    /// The switch's position on `runner`'s page.
    public func everythingShown(on runner: Runner) -> Bool {
        guard !isPutBackQueued(on: runner) else { return false }
        let found = Set(standings(on: runner).values)
        return found.isDisjoint(with: [.off, .behind]) && !found.isDisjoint(with: [.queued, .on])
    }

    /// Why the switch cannot be turned now; nil when it can. What is queued
    /// can be taken back while its runner is held, as a ticked row can be
    /// unticked.
    public func everythingHint(on runner: Runner) -> String? {
        if run.isRunning { return busyNote ?? Self.remedyWaitsForRun }
        let shown = everythingShown(on: runner)
        if isPutBackQueued(on: runner) || (shown && !queuedRows(on: runner).isEmpty) { return nil }
        if let blocker = runner.blockers.first { return blocker.message }
        if shown { return putBackSteps(on: runner).isEmpty ? Self.nothingToPutBack : nil }
        return rowsToTurnOn(on: runner).isEmpty ? Self.nothingToTurnOn : nil
    }

    public func canChangeEverything(on runner: Runner) -> Bool {
        everythingHint(on: runner) == nil
    }

    /// The line under the switch: the parts it turns on or updates, those
    /// queued, and how many it leaves.
    public func everythingLine(on runner: Runner) -> String {
        if isPutBackQueued(on: runner) {
            return "Queued to take out: \(putBackNames(on: runner)). \(Self.keepsEverything)"
        }
        let standings = standings(on: runner)
        func parts(_ standing: Standing) -> [PagePart] { standings.filter { $0.value == standing }.map(\.key) }
        func names(_ standing: Standing) -> String? {
            let parts = parts(standing)
            return parts.isEmpty ? nil : Self.names(of: parts)
        }
        // GPTK can be ticked signed out, but only a sign-in installs it, and
        // with it the switches that lack nothing else.
        let gptkWaits =
            appleSession == nil && sessionCheck == .done
            && [.off, .queued].contains(standings[.section(.gptk)])
        let switchesWaiting = gptkWaits ? Self.switchSections.filter { lacksOnlyGPTK($0, runner) }.count : 0
        let greyedOut = parts(.greyedOut).count - switchesWaiting
        let newer = [PatchSection.gptk, .dxmt].filter { shipsNewer($0, runner) }
        var lines: [String] = []
        if let off = names(.off) {
            let nothingIsOn = Set(standings.values).isDisjoint(with: [.behind, .queued, .on])
            lines.append(nothingIsOn ? "Turns on \(off)." : "Still off: \(off).")
        }
        if let behind = names(.behind) { lines.append("Needs an update: \(behind).") }
        if lines.isEmpty {
            if let queued = names(.queued) {
                lines.append("Queued: \(queued). Apply makes the changes.")
            } else if parts(.on).isEmpty {
                return Self.nothingToTurnOn
            } else {
                let current = versionsAreCurrent(of: runner) ? " and up to date" : ""
                lines.append("Everything \(greyedOut == 0 && newer.isEmpty ? "here" : "else") is on\(current).")
            }
        }
        if !newer.isEmpty {
            // Its row reads off, so the page says why it stays so.
            let (own, stay) = newer.count == 1 ? ("is", "it stays") : ("are", "they stay")
            lines.append(
                "\(runner.kind.title)'s own \(Self.sentenceList(newer.map(\.title))) \(own) newer than what Cuvee would "
                    + "install, so \(stay).")
        }
        if greyedOut > 0 {
            lines.append("\(greyedOut) can't be turned on; \(greyedOut == 1 ? "it says" : "each says") why.")
        }
        if gptkWaits {
            let more = Self.counted(switchesWaiting, "more switch needs it", "more switches need it")
            lines.append("Sign in to Apple for the Game Porting Toolkit\(more.map { "; \($0)" } ?? "").")
        }
        return lines.joined(separator: " ")
    }

    // MARK: - Turning it

    /// Turns the switch to `on`: what is off or behind on `runner`'s page is
    /// queued, or what is queued there is taken back.
    public func setEverythingShown(_ on: Bool, on runner: Runner) {
        guard on != everythingShown(on: runner), canChangeEverything(on: runner) else { return }
        guard on else { return turnEverythingOff(on: runner) }
        pagesPutBack.remove(runner.path)
        queueEverything(on: runner)
        pagesTurnedOn.insert(runner.path)
    }

    /// Queues what became possible on each page whose switch was turned on,
    /// as the switches that wait on GPTK do once a sign-in tells its
    /// versions. A page with nothing queued any more is done: what comes up
    /// there later is the user's to turn on.
    func queueWhatBecamePossible() {
        for runner in runners where pagesTurnedOn.contains(runner.path) {
            if queuedRows(on: runner).isEmpty {
                pagesTurnedOn.remove(runner.path)
            } else {
                queueEverything(on: runner)
            }
        }
    }

    /// Takes GPTK back where CrossOver's own turns out to be newer than the
    /// picker's, on each page whose switch was turned on before Apple's list
    /// could tell. The bottles' rows that waited on it go with it.
    func keepNewerGPTK() {
        let pages = runners.filter { pagesTurnedOn.contains($0.path) && shipsNewer(.gptk, $0) }
        guard !pages.isEmpty else { return }
        selection[.gptk, default: []].subtract(pages.map(\.path))
        pruneSelection()
    }

    /// Keeps each row of `runner`'s page that was turned off, and ticks each
    /// that is off or behind. GPTK and DXMT come first, since bottles and
    /// switches wait on them, and GPU identity last: a DXMT row not ticked by
    /// then keeps its build and only changes its card along with it.
    private func queueEverything(on runner: Runner) {
        guard runner.blockers.isEmpty else { return }
        for row in rowsTurnedOff(on: runner) { takeBackTurnedOff(row) }
        let rows = rowsToTurnOn(on: runner)
        for section in Self.pagedSections where rows.contains(ResultKey(section, runner.path)) {
            setSelected(true, runner.path, in: section)
        }
        for section in Self.switchSections where rows.contains(ResultKey(section, runner.path)) {
            setSwitchShown(true, section, for: runner)
            // One that is on but behind is put right by its button.
            if !isSelected(runner.path, in: section) { toggleSwitchUpdate(section, for: runner) }
        }
        for row in rows where row.target != runner.path {
            setSelected(true, row.target, in: row.section, on: runner.path)
        }
        if rows.contains(ResultKey(.wine, runner.path)) { setSelected(true, runner.path, in: .wine) }
    }

    /// Takes back what is queued on `runner`'s page. Where the page is on
    /// without it, everything is applied, and putting it back is queued.
    private func turnEverythingOff(on runner: Runner) {
        // GPU identity comes first, so the DXMT rows it brought go with it.
        for row in queuedRows(on: runner) {
            if row.target == runner.path {
                setSelected(false, row.target, in: row.section)
            } else {
                setSelected(false, row.target, in: row.section, on: runner.path)
            }
        }
        if everythingShown(on: runner), canChangeEverything(on: runner) { queuePutBack(on: runner) }
    }

    /// The rows queued on `runner`'s page: its own, and those of the bottles
    /// that take its GPTK or DXMT.
    private func queuedRows(on runner: Runner) -> [ResultKey] {
        PatchSection.allCases.flatMap { section in
            let bottles = bottles(in: section).map(\.path)
            return
                ([runner.path].filter { isSelected($0, in: section) }
                + bottles.filter { isSelected($0, in: section, on: runner.path) }).map { ResultKey(section, $0) }
        }
    }

    // MARK: - How the page stands

    /// How each part of `runner`'s page stands once what holds the runner is
    /// cleared.
    private func standings(on runner: Runner) -> [PagePart: Standing] {
        let rows = rowStandings(on: runner)
        var parts: [PagePart: Standing] = [:]
        for (row, standing) in rows where row.target == runner.path { parts[.section(row.section)] = standing }
        for bottle in pageBottles(on: runner) {
            let found = rows.filter { $0.key.target == bottle.path }.values
            // A bottle without a row is one whose settings cannot be read.
            parts[.bottle(bottle.path)] = Standing.allCases.first(where: found.contains) ?? .greyedOut
        }
        return parts
    }

    /// The rows of `runner`'s page that are off or behind.
    private func rowsToTurnOn(on runner: Runner) -> Set<ResultKey> {
        Set(rowStandings(on: runner).filter { $0.value == .off || $0.value == .behind }.keys)
    }

    private func rowStandings(on runner: Runner) -> [ResultKey: Standing] {
        let runner = runner.cleared
        let leftToDo = rowsLeftToDo(on: runner)
        let sections = sections(of: runner)
        var rows: [ResultKey: Standing] = [:]
        for section in sections where Self.pagedSections.contains(section) {
            let row = ResultKey(section, runner.path)
            rows[row] = componentStanding(section, of: runner, leftToDo: leftToDo.contains(row))
        }
        // The rest as it is once GPTK and DXMT are ticked: by the switch
        // itself, or DXMT along with GPU identity.
        var ticked = Set(rows.filter { $0.value == .off || $0.value == .behind }.keys)
        let bringsDXMT = bringsDXMTAlong(runner)
        if bringsDXMT { ticked.insert(ResultKey(.dxmt, runner.path)) }
        AlsoTicked.$rows.withValue(ticked) {
            let identity = ResultKey(.wine, runner.path)
            rows[identity] = identityStanding(of: runner, leftToDo: bringsDXMT || leftToDo.contains(identity))
            for section in sections where Self.switchSections.contains(section) {
                rows[ResultKey(section, runner.path)] = switchStanding(section, of: runner)
            }
            for section in Self.pagedSections {
                for bottle in bottles(in: section) where runner.runs(bottle) && section == Self.ownRow(of: bottle) {
                    let row = ResultKey(section, bottle.path)
                    rows[row] = standing(of: bottle, in: section, on: runner, leftToDo: leftToDo.contains(row))
                }
            }
        }
        return rows
    }

    /// GPU identity's: behind also where it is whole but has something left
    /// to do.
    private func identityStanding(of runner: Runner, leftToDo: Bool) -> Standing {
        if isSelected(runner.path, in: .wine) { return .queued }
        if rowsTurnedOff.contains(ResultKey(.wine, runner.path)) { return .off }
        switch eligibility(of: runner, in: .wine) {
        case .unavailable, .keeps: return .greyedOut
        case .available: return runner.wine == .original ? .off : .behind
        case .change: return .behind
        case .redo: return leftToDo ? .behind : .on
        }
    }

    /// True when `runner`'s DXMT tells another card than the one picked and
    /// its own row would change its build as well: a GPU identity tick
    /// brings it along with the build it has.
    private func bringsDXMTAlong(_ runner: Runner) -> Bool {
        guard dxmtPicks[runner.path] == nil, !isSelected(runner.path, in: .dxmt), !goesBack(.dxmt, runner.path),
            let told = runner.dxmtCard, let held = heldDXMTBuild(of: runner)
        else { return false }
        return told != card(for: runner) && held.id != chosenDXMTBuild(for: runner)?.id
    }

    /// GPTK's or DXMT's. One of Cuvee's is behind only where the listing says
    /// that the picker's is newer: the switch never goes back a version, and
    /// never takes DXMT's Direct3D 12 away. CrossOver's own that is newer
    /// than the picker's has no standing, since the page would go back too.
    private func componentStanding(_ section: PatchSection, of runner: Runner, leftToDo: Bool) -> Standing? {
        if isSelected(runner.path, in: section) { return .queued }
        if rowsTurnedOff.contains(ResultKey(section, runner.path)) { return .off }
        let eligibility = eligibility(of: runner, in: section)
        guard eligibility.canTick else { return .greyedOut }
        guard Self.isCuveeInstall(section == .gptk ? runner.gptk : runner.dxmt) else {
            return shipsNewer(section, runner) ? nil : .off
        }
        switch heldBesidePicker(section, runner) {
        case .other(_, _, .older?, _)?: return takesDirect3D12Away(section, from: runner) ? .on : .behind
        case .other?: return .on
        case .chosen?, nil:
            // The very build its row installs: the card it tells may differ.
            if case .change = eligibility { return .behind }
            return leftToDo ? .behind : .on
        }
    }

    /// The GPTK or DXMT `runner` has beside the picker's; nil where its
    /// version is not known.
    func heldBesidePicker(_ section: PatchSection, _ runner: Runner) -> InstalledVersion? {
        Self.heldVersion(section == .gptk ? runner.gptk : runner.dxmt)
            .map { installedVersion($0, in: section, of: runner.path, queued: false) }
    }

    /// Whether CrossOver's own GPTK or DXMT in `runner` is newer than the
    /// picker's.
    private func shipsNewer(_ section: PatchSection, _ runner: Runner) -> Bool {
        guard !Self.isCuveeInstall(section == .gptk ? runner.gptk : runner.dxmt),
            case .other(_, _, .newer?, _)? = heldBesidePicker(section, runner)
        else { return false }
        return true
    }

    /// Whether the lists tell that Cuvee's GPTK and DXMT in `runner` are no
    /// older than the pickers' versions: not while Apple or DXMT was not asked,
    /// or where a build is not listed or stays though it is older.
    private func versionsAreCurrent(of runner: Runner) -> Bool {
        [
            (PatchSection.gptk, runner.gptk, chosenGPTKVersion(for: runner)?.version),
            (.dxmt, runner.dxmt, chosenDXMTBuild(for: runner)?.shortName),
        ].allSatisfy { section, state, chosen in
            guard case .installed(let version) = state else { return true }
            return switch installedVersion(version, in: section, of: runner.path, queued: false) {
            case .chosen: chosen != nil
            case .other(_, _, let order, _): order == .newer || order == .sameCode
            }
        }
    }

    /// True when ticking `runner`'s DXMT row would take out the Direct3D 12
    /// it has, which the picker's build does not carry.
    private func takesDirect3D12Away(_ section: PatchSection, from runner: Runner) -> Bool {
        guard section == .dxmt, runner.dxmtHasD3D12 else { return false }
        return AlsoTicked.$rows.withValue([ResultKey(.dxmt, runner.path)]) { !installsDXMTD3D12(for: runner) }
    }

    /// A Fixes and features switch's, by what it shows: one queued to go off
    /// is off. The pacing switch has none while the page does not show it.
    private func switchStanding(_ section: PatchSection, of runner: Runner) -> Standing? {
        if section == .framePacing, !framePacingShown(for: runner) { return nil }
        let isShownOn = switchShown(section, for: runner)
        if isShownOn, isSelected(runner.path, in: section) { return .queued }
        if isShownOn, !switchIsBehind(section, runner) { return .on }
        let on = switchChoice(on: true, section, for: runner)
        guard eligibility(of: runner, in: section, to: on).canTick else { return .greyedOut }
        return isShownOn ? .behind : .off
    }

    /// Whether `section`'s switch is greyed out for want of a newer GPTK
    /// alone, not by what keeps it off with every version.
    private func lacksOnlyGPTK(_ section: PatchSection, _ runner: Runner) -> Bool {
        guard waitsOnGPTK(section, runner), let reason = frontSwitch(section, of: runner)?.unavailable,
            !switchShown(section, for: runner)
        else { return false }
        let on = switchChoice(on: true, section, for: runner)
        return eligibility(of: runner.cleared, in: section, to: on) == .unavailable(reason)
    }

    /// The row that counts for `bottle`. One picked by hand has a row for each
    /// backend, but both put their DLLs in the same place, so the other's
    /// would take out those of the backend it uses.
    private static func ownRow(of bottle: Bottle) -> PatchSection {
        bottle.backend == .dxmt ? .dxmt : .gptk
    }

    /// A bottle's row's. One queued on another CrossOver's page is that
    /// page's to change, and a shared bottle that tells another CrossOver's
    /// card is not behind while the two pick different ones. One that has
    /// Cuvee's files from another CrossOver is on also where this one has
    /// none to copy.
    private func standing(
        of bottle: Bottle, in section: PatchSection, on runner: Runner, leftToDo: Bool
    ) -> Standing {
        if let page = page(of: bottle.path, in: section) { return page.path == runner.path ? .queued : .on }
        if let off = rowsTurnedOff.first(where: { $0.section == section && $0.target == bottle.path }) {
            return off.page == runner.path ? .off : .on
        }
        let files = section.copier.flatMap(bottle.files(of:))
        switch eligibility(of: bottle, in: section, on: runner) {
        case .unavailable: return files == .patched ? .on : .greyedOut
        case .keeps: return .on
        case .available: return files == .partlyPatched ? .behind : .off
        case .change: return cardConflict(of: runner.kind) == nil ? .behind : .on
        case .redo: return leftToDo ? .behind : .on
        }
    }

    /// The rows that What games are told lists under Left to do on `runner`'s
    /// page: their files read whole, but the engine found something their
    /// Apply still does, such as a new bottle's card. A card, another DXMT
    /// build and a bottle's own setting are the user's, so they are left out,
    /// and so is what another page's queued GPU identity does.
    func rowsLeftToDo(on runner: Runner) -> Set<ResultKey> {
        var remedies = gamesSee[runner.path]?.value?.remedies ?? []
        // While runners pick different cards, a bottle they share cannot be
        // right for each.
        if cardConflict(of: runner.kind) == nil {
            remedies += pageBottles(on: runner).flatMap { gamesSee(of: $0, on: runner)?.value?.remedies ?? [] }
        }
        let others = runners.filter { $0.path != runner.path && isSelected($0.path, in: .wine) }
        let givenElsewhere = Set(others.flatMap(identityBottles(of:)))
        let rows = remedies.filter { remedy in
            switch remedy {
            case .gpuIdentity, .dxmt, .bottleDXMT, .bottleGPTK: true
            case .bottleIdentity(let bottle): !givenElsewhere.contains(bottle)
            case .card, .otherDXMTBuild, .setting: false
            }
        }
        return Set(rows.compactMap { row(of: $0, on: runner) }.map { ResultKey($0.section, $0.target) })
    }

    // MARK: - Words

    /// `parts` as a sentence names them, in the page's order: "GPU identity,
    /// 2 switches, DXMT and 1 bottle", with `inBottles` before the bottles.
    static func names(of parts: [PagePart], inBottles: String = "") -> String {
        let sections = parts.compactMap { part in
            if case .section(let section) = part { section } else { nil }
        }
        let switches = sections.filter(switchSections.contains).count
        let bottles = parts.count - sections.count
        let rows: [String?] = componentOrder.map { section in
            // The switches sit in the row this section stands for.
            if section == .wineloader { return counted(switches, "switch", "switches") }
            return sections.contains(section) ? section.title : nil
        }
        return sentenceList((rows + [counted(bottles, "bottle", "bottles").map { inBottles + $0 }]).compactMap { $0 })
    }

    static func counted(_ count: Int, _ one: String, _ many: String) -> String? {
        count == 0 ? nil : "\(count) \(count == 1 ? one : many)"
    }

    /// The switch's title, for VoiceOver too.
    nonisolated public static let everythingTitle = "Turn everything on"
    static let nothingToTurnOn = "Nothing here can be turned on; each row says why."
}
