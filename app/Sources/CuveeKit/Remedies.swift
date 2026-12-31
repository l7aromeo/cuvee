import Foundation

// What the window does with a remedy the engine names for a disagreement:
// the row it ticks, on the runner whose page shows it, and its words.

extension AppModel {
    /// The row a remedy ticks on `runner`'s page; nil for a setting Cuvee
    /// does not change, and for another DXMT build until the DXMT row would
    /// install one, which only the user can choose otherwise. A bottle's
    /// identity follows its runner's GPU identity, which is the row ticked
    /// for it, as is a card picked.
    public func row(of remedy: Remedy, on runner: Runner) -> (section: PatchSection, target: URL)? {
        switch remedy {
        case .gpuIdentity, .bottleIdentity, .card: (.wine, runner.path)
        case .dxmt: (.dxmt, runner.path)
        case .bottleDXMT(let bottle): (.dxmt, bottle)
        case .bottleGPTK(let bottle): (.gptk, bottle)
        case .otherDXMTBuild: otherDXMTBuild(for: runner).map { _ in (.dxmt, runner.path) }
        case .setting: nil
        }
    }

    /// Whether the remedy's row can be ticked, with the row's own reason
    /// when it cannot; nil for a setting Cuvee does not change. Nothing
    /// can while a run goes, as with every other change in the window, and a
    /// bottle takes no card while its family's runners pick different ones.
    public func eligibility(of remedy: Remedy, on runner: Runner) -> Eligibility? {
        guard let row = row(of: remedy, on: runner) else { return nil }
        if run.isRunning { return .unavailable(busyNote ?? Self.remedyWaitsForRun) }
        if leavesBottle(remedy, on: runner) {
            return .unavailable("Needs the same card picked for every \(runner.kind.title) first.")
        }
        if row.target == runner.path { return eligibility(of: runner, in: row.section) }
        guard let bottle = bottles.first(where: { $0.path == row.target }) else {
            return .unavailable(Self.remedyBottleGone)
        }
        return eligibility(of: bottle, in: row.section, on: runner)
    }

    /// Why the remedy's row cannot be ticked, in the words its line shows:
    /// a runner's blocker briefly, since the page says its whole sentence
    /// once at the top, and any other reason in full. Nil when it can be,
    /// while a run goes or the page is queued to be put back, which it also
    /// says once at the top, and when the reason is a part left as shipped,
    /// which the card says once in its plain line.
    public func hold(of remedy: Remedy, on runner: Runner) -> String? {
        guard pageWaits(of: runner) == nil, case .unavailable(let reason)? = eligibility(of: remedy, on: runner) else {
            return nil
        }
        if let row = row(of: remedy, on: runner), row.target == runner.path,
            unavailableReason(row.section) == nil, let blocker = runner.blockers.first
        {
            return blocker.kind.need
        }
        if unsupportedParts(of: runner).contains(where: { $0.line == reason }) { return nil }
        return reason
    }

    /// Whether `remedy` gives a bottle its card while the runners that share
    /// it pick different ones: applying the GPU identity then leaves every
    /// bottle as it is.
    private func leavesBottle(_ remedy: Remedy, on runner: Runner) -> Bool {
        if case .bottleIdentity = remedy { cardConflict(of: runner.kind) != nil } else { false }
    }

    /// Whether the remedy's row is ticked, with its card picked, and does what
    /// the remedy says.
    public func isQueued(_ remedy: Remedy, on runner: Runner) -> Bool {
        if case .card(let card) = remedy, card != self.card(for: runner) { return false }
        if leavesBottle(remedy, on: runner) { return false }
        guard let row = row(of: remedy, on: runner) else { return false }
        return row.target == runner.path
            ? isSelected(row.target, in: row.section) : isSelected(row.target, in: row.section, on: runner.path)
    }

    /// Ticks the remedy's row, when it can be ticked, after picking its
    /// card.
    public func queue(_ remedy: Remedy, on runner: Runner) async {
        guard let row = row(of: remedy, on: runner), eligibility(of: remedy, on: runner)?.canTick == true else {
            return
        }
        if case .card(let card) = remedy { await pick(card, for: runner) }
        if row.target == runner.path {
            setSelected(true, row.target, in: row.section)
        } else {
            setSelected(true, row.target, in: row.section, on: runner.path)
        }
    }

    /// What fixes everything `games` leaves to do, as `runner`'s page lists it.
    /// Giving a bottle its card applies the whole GPU identity, so its line
    /// stands for the plain one too.
    public func remedies(of games: GamesSee, on runner: Runner) -> [Remedy] {
        let givesCard = games.remedies.contains {
            if case .bottleIdentity = $0 { !leavesBottle($0, on: runner) } else { false }
        }
        return givesCard ? games.remedies.filter { $0 != .gpuIdentity } : games.remedies
    }

    /// What the remedy does on `runner`'s page, naming the row it ticks, or
    /// the setting and file that cause the disagreement.
    public func title(of remedy: Remedy, on runner: Runner) -> String {
        switch remedy {
        case .gpuIdentity:
            "Apply the GPU identity."
        case .bottleIdentity(let bottle):
            "Apply the GPU identity, which sets the \(card(for: runner).title) in "
                + "\(Self.theBottle(bottleName(bottle)))."
        case .dxmt:
            "Install Cuvee's DXMT, whose NVAPI tells the runner's card."
        case .bottleDXMT(let bottle):
            bottleDXMTTitle(bottle)
        case .bottleGPTK(let bottle):
            "Add GPTK to \(Self.theBottle(bottleName(bottle))), which turns on its DLSS switch and copies nvngx.dll."
        case .setting(Self.dlssSwitch, let file):
            "This bottle turns DLSS off itself in \(file.lastPathComponent), so D3DMetal reports AMD. "
                + "Cuvee leaves it as it is, so change it there."
        case .setting(let setting, let file):
            "\(setting) in \(file.lastPathComponent) sets this. Cuvee leaves it as it is, so change it there."
        case .card(let card):
            "Pick the \(card.title), the card this NVAPI tells, and apply the GPU identity."
        case .otherDXMTBuild:
            if let build = otherDXMTBuild(for: runner) {
                "Install DXMT \(build.shortName), the build the DXMT row picks. Cuvee patches its NVAPI if it can."
            } else {
                "Install another DXMT build, one whose NVAPI Cuvee can patch, from the DXMT row's Build menu."
            }
        }
    }

    /// What adding DXMT to `url` does, as far as the bottle needs it: a
    /// bottle that has Cuvee's copies only needs DXMT's NVIDIA extension
    /// turned on; one without gets the copies too, and the extension only
    /// where it is off.
    private func bottleDXMTTitle(_ url: URL) -> String {
        let bottle = bottles.first { $0.path == url }
        let named = Self.theBottle(bottleName(url))
        if bottle?.dxmtFiles == .patched {
            return "Add DXMT to \(named) again, which turns on its NVIDIA extension."
        }
        if bottle?.nvidiaExtension == true {
            return "Add DXMT to \(named), which copies Cuvee's DLLs."
        }
        return "Add DXMT to \(named), which turns on its NVIDIA extension and copies Cuvee's DLLs."
    }

    /// The name a bottle shows, or its folder's when it is no longer listed.
    private func bottleName(_ url: URL) -> String {
        bottles.first { $0.path == url }?.name ?? url.lastPathComponent
    }

    public static let remedyBottleGone = "The bottle is no longer listed. Check again."

    /// The setting a bottle turns DLSS off with, which makes D3DMetal report
    /// AMD; the engine names it as the remedy only when the bottle sets it
    /// off itself.
    static let dlssSwitch = "D3DM_ENABLE_METALFX"
    /// Why a fix waits while a run goes, should the run name no target.
    public static let remedyWaitsForRun = "Cuvee is working. Changes wait until it is done."
}
