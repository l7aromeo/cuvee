import Foundation

/// Every CrossOver runs the same bottles, and each runner's page shows them
/// as its own CrossOver runs them. A bottle's GPTK or DXMT row takes the
/// build of the CrossOver whose page it is on, so its tick, its eligibility
/// and its last run's line belong to that page. The tick is on one page at
/// a time, since a bottle holds one copy: ticking it on another page moves
/// it there, and the first page says where it went. What the bottle holds
/// is read from disk and is the same on every page.
extension AppModel {
    /// The sections whose bottle rows copy a build from a CrossOver, and so
    /// belong to the page they are ticked on.
    static let pagedSections = Set(PatchSection.allCases.filter { $0.copier != nil })

    /// The CrossOver page `bottle` was ticked on in `section`; nil when it
    /// is not ticked there, or `section` has no pages.
    func page(of bottle: URL, in section: PatchSection) -> Runner? {
        guard isSelected(bottle, in: section), let page = bottlePages[section]?[bottle] else { return nil }
        return runners.first { $0.path == page }
    }

    /// Whether `bottle`'s row in `section` is ticked on the page of the
    /// CrossOver at `page`.
    public func isSelected(_ bottle: URL, in section: PatchSection, on page: URL) -> Bool {
        guard isSelected(bottle, in: section) else { return false }
        return !Self.pagedSections.contains(section) || bottlePages[section]?[bottle] == page
    }

    /// Ticks or unticks `bottle`'s row in `section` on the page of the
    /// CrossOver at `page`. A GPTK or DXMT tick the page's row cannot take
    /// is not made, and unticking a box the page shows off changes nothing.
    public func setSelected(_ selected: Bool, _ bottle: URL, in section: PatchSection, on page: URL) {
        guard Self.pagedSections.contains(section) else { return setSelected(selected, bottle, in: section) }
        guard selected else {
            if isSelected(bottle, in: section, on: page) { setSelected(false, bottle, in: section) }
            return
        }
        guard let runner = runners.first(where: { $0.path == page }),
            let row = bottles.first(where: { $0.path == bottle }),
            eligibility(of: row, in: section, on: runner).canTick
        else { return }
        bottlePages[section, default: [:]][bottle] = page
        setSelected(true, bottle, in: section)
    }

    /// What `bottle`'s row in `section` says of its queued change on the
    /// page of the CrossOver at `page`: the change when ticked there; on
    /// another page, which one it is ticked on and so whose build it takes.
    public func queuedNote(of bottle: URL, in section: PatchSection, on page: URL) -> String? {
        if let copier = section.copier, let other = self.page(of: bottle, in: section), other.path != page {
            return Self.queuedOnAnotherPage(other.name, copier)
        }
        return isSelected(bottle, in: section, on: page) ? queuedNote(of: bottle, in: section) : nil
    }

    /// The line of a bottle's GPTK or DXMT row on a page other than the one
    /// it was ticked on.
    public static func queuedOnAnotherPage(_ crossOver: String, _ copier: DLLCopier) -> String {
        "Queued on \(crossOver)'s page, with its \(copier.title)."
    }

    /// Where the last run's outcome of `bottle`'s row in `section` is kept
    /// for the page of the CrossOver at `page`: a GPTK or DXMT row's is that
    /// page's own.
    public func resultKey(of bottle: URL, in section: PatchSection, on page: URL) -> ResultKey {
        ResultKey(section, bottle, page: Self.pagedSections.contains(section) ? page : nil)
    }

    /// The card of `bottle`'s DXMT copies once copied from `source`,
    /// against the one they have now: the phrase its row gives when the two
    /// differ; nil when they agree, or when its copy is not Cuvee's. Games
    /// are told the card of `source`'s own DXMT either way.
    func bottleNVAPICardChange(of bottle: Bottle, from source: Runner) -> String? {
        guard let told = bottle.dxmtCard, let wanted = nvapiCardAfterApply(of: source), wanted != told else {
            return nil
        }
        return "copy Cuvee's DXMT into it again, for the \(wanted.title) instead of the \(told.title)"
    }

    /// The build a bottle's DXMT copies from `source` would be: the one
    /// ticked to go into it, else the one it holds.
    func bottleDXMTBuildName(from source: Runner) -> String? {
        if isSelected(source.path, in: .dxmt) { return chosenDXMTBuild(for: source)?.shortName }
        return Self.isCuveeInstall(source.dxmt) ? Self.heldVersion(source.dxmt) : nil
    }

    /// The version a bottle's GPTK copies from `source` would be: the one
    /// ticked to go into it, else the one it holds.
    func bottleGPTKVersion(from source: Runner) -> String? {
        if isSelected(source.path, in: .gptk) { return chosenGPTKVersion(for: source)?.version }
        return Self.isCuveeInstall(source.gptk) ? Self.heldVersion(source.gptk) : nil
    }
}
