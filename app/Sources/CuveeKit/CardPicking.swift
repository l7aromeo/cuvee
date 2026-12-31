import CuveeBackend
import Foundation

extension AppModel {
    /// The card picked for `runner`, or, with none picked, its unpicked
    /// card.
    public func card(for runner: Runner) -> Card {
        picks[runner.path] ?? unpickedCard(of: runner)
    }

    /// The card a runner with no pick of its own reports: the one its Wine
    /// is patched as, by Cuvee or by an earlier tool, so a runner patched
    /// before it had a pick keeps what it holds; the default card while
    /// Wine is not patched or holds no card Cuvee knows.
    func unpickedCard(of runner: Runner) -> Card {
        heldCard(of: runner) ?? .default
    }

    /// The card `runner`'s Wine is patched as, by Cuvee or by an earlier
    /// tool, when it is one Cuvee knows.
    func heldCard(of runner: Runner) -> Card? {
        switch runner.wine {
        case .patched: runner.card
        case .patchedEarlierIdentity: runner.earlierCard
        default: nil
        }
    }

    /// Picks the card `runner` is to report. A card other than the one on
    /// disk queues the GPU identity; what games see is read again, since
    /// its remedies lead toward the picked card.
    public func pick(_ card: Card, for runner: Runner) async {
        guard pageWaits(of: runner) == nil, card != self.card(for: runner) else { return }
        let before = pickState(of: ResultKey(.wine, runner.path))
        var picks = self.picks
        // A pick of what the runner reports unpicked is no pick, so it
        // follows the disk again.
        picks[runner.path] = card == unpickedCard(of: runner) ? nil : card
        self.picks = picks
        cardStore.save(picks)
        queueCardPick(for: runner, from: before)
        await loadGamesSee()
    }

    /// Forgets the picks of runners no longer listed, so a runner removed
    /// and added again at the same place starts from what its Wine holds.
    func prunePicks() {
        let listed = Set(runners.map(\.path))
        let kept = picks.filter { listed.contains($0.key) }
        guard kept != picks else { return }
        picks = kept
        cardStore.save(kept)
    }

    /// The card `runner`'s Wine is patched as, when that is not the one
    /// picked for it; nil when it is, or when Wine is not patched.
    public func patchedOtherCard(of runner: Runner) -> Card? {
        guard case .patched = runner.wine, let held = runner.card, held != card(for: runner) else { return nil }
        return held
    }

    /// The card each runner a job names reports, picked or unpicked; a
    /// runner left out reports the default card.
    func cards(of runners: [URL]) -> [URL: Card] {
        let named = self.runners.filter { runners.contains($0.path) }
        return Dictionary(
            named.map { ($0.path, card(for: $0)) }.filter { $0.1 != .default },
            uniquingKeysWith: { first, _ in first })
    }

    /// The listed runners of `kind` and the card each reports, picked or
    /// unpicked, when they do not all report the same one. A bottle's identity holds one card and
    /// every runner of the family runs every bottle, so Cuvee then leaves
    /// bottles' identity as it is rather than let the last Apply win.
    public func cardConflict(of kind: RunnerKind) -> [(runner: Runner, card: Card)]? {
        guard kind.hasBottles else { return nil }
        let family = runners.filter { $0.kind == kind }.map { (runner: $0, card: card(for: $0)) }
        return Set(family.map(\.card)).count > 1 ? family : nil
    }

    /// Whether `bottle` takes the GPU identity from `runner`: its backend
    /// takes one and `runner`'s page shows it. A bottle on another backend, as
    /// on CrossOver's Auto, or an Arm bottle `runner` cannot run has no switch
    /// there, so a job that named it would warn of a bottle left alone that
    /// nobody can turn on.
    private func takesIdentity(_ bottle: Bottle, from runner: Runner) -> Bool {
        bottle.backend.takesIdentity && runner.runs(bottle)
    }

    /// The bottles a GPU identity job on `runner` gives the identity, none
    /// while the family's runners pick different cards.
    func identityBottles(of runner: Runner) -> [URL] {
        cardConflict(of: runner.kind) == nil
            ? familyBottles(of: runner.kind).filter { takesIdentity($0, from: runner) }.map(\.path) : []
    }

    /// What the Log says as `job` starts of the bottles an Apply of the GPU
    /// identity leaves out: each once, with why its runner cannot run it, or
    /// the engine's reason why its backend takes none. Nothing while the
    /// family's runners pick different cards, since the job then leaves every
    /// bottle as it is.
    func leftOutLines(of job: Job) -> [String] {
        guard case .applyWineIdentity(let path, _, _) = job,
            let runner = runners.first(where: { $0.path == path }), cardConflict(of: runner.kind) == nil
        else { return [] }
        return familyBottles(of: runner.kind).compactMap { bottle in
            guard runner.runs(bottle) else {
                return bottleLeftAlone(name: bottle.name, reason: runner.cannotRunArmBottles)
            }
            guard !bottle.backend.takesIdentity, case .notApplicable(let reason) = bottle.identity else { return nil }
            return bottleLeftAlone(name: bottle.name, reason: reason)
        }
    }

    /// The bottles a GPU identity Restore of `runner` concerns: those its
    /// Apply would name, and any other that holds some of the identity, as
    /// from a backend it used before. Bottles keep it while Wine of another
    /// CrossOver reports it, so the others are named only once none does:
    /// before, the job could only say that it left them alone. `restored` are
    /// the runners the same run restores before.
    func identityRestoreBottles(of runner: Runner, after restored: Set<URL> = []) -> [URL] {
        let left = Set(bottlesLeftWithIdentity(by: runner, after: restored).map(\.path))
        return familyBottles(of: runner.kind).filter {
            takesIdentity($0, from: runner) || left.contains($0.path)
        }.map(\.path)
    }

    /// The bottles that hold some of the identity though no Wine reports it
    /// once `runner` and `restored` are put back; none while another
    /// CrossOver's does.
    func bottlesLeftWithIdentity(by runner: Runner, after restored: Set<URL> = []) -> [Bottle] {
        let stillReported = runners.contains {
            $0.kind == runner.kind && $0.path != runner.path && !restored.contains($0.path)
                && hasRestore(runner: $0, in: .wine)
        }
        return stillReported ? [] : familyBottles(of: runner.kind).filter(\.identityRestorable)
    }

    /// The sentence `runner`'s page shows while its family's runners pick
    /// different cards: who picks which, or with no pick, what its Wine is
    /// patched as, and what the bottles on the page hold, as read from disk.
    /// A bottle whose settings cannot be read holds nothing known and says so
    /// on its own row; one whose backend takes no identity holds no card.
    public func cardConflictNote(on runner: Runner) -> String? {
        guard let conflict = cardConflict(of: runner.kind) else { return nil }
        let picked = conflict.map { runner, card in
            picks[runner.path] == nil && heldCard(of: runner) == card
                ? "\(runner.name) is patched as the \(card.title)" : "\(runner.name) picks the \(card.title)"
        }
        return "Bottles are shared by every \(runner.kind.title) and hold one card. "
            + Self.sentenceList(picked) + ", so Apply leaves the bottles' identity as it is. "
            + Self.holding(familyBottles(of: runner.kind).filter { takesIdentity($0, from: runner) }.map(\.card))
    }

    /// What bottles holding `cards` hold, in one sentence; nil is a bottle
    /// that holds no card of Cuvee's whole.
    nonisolated static func holding(_ cards: [Card?]) -> String {
        let held = Set(cards)
        return switch (held.count, held.first) {
        case (1, .some(.some(let card))): "They hold the \(card.title)."
        case (1, .some(.none)), (0, _): "They hold no card of Cuvee's."
        default: "Each keeps the card it holds."
        }
    }

    /// "a", "a and b", "a, b and c".
    nonisolated static func sentenceList(_ items: [String]) -> String {
        guard let last = items.last else { return "" }
        let rest = items.dropLast()
        return rest.isEmpty ? last : rest.joined(separator: ", ") + " and " + last
    }
}
