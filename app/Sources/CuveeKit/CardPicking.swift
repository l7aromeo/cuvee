import Foundation

extension AppModel {
    /// The card picked for `runner`, or the default card.
    public func card(for runner: Runner) -> Card {
        picks[runner.path] ?? .default
    }

    /// Picks the card `runner` is to report. A card other than the one on
    /// disk queues the GPU identity; what games see is read again, since
    /// its remedies lead toward the picked card.
    public func pick(_ card: Card, for runner: Runner) async {
        guard !run.isRunning, card != self.card(for: runner) else { return }
        let before = pickState(of: ResultKey(.wine, runner.path))
        var picks = self.picks
        picks[runner.path] = card == .default ? nil : card
        self.picks = picks
        cardStore.save(picks)
        queueCardPick(for: runner, from: before)
        await loadGamesSee()
    }

    /// Forgets the picks of runners no longer listed, so a runner removed
    /// and added again at the same place starts from the default card.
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

    /// The cards picked for the runners a job names; a runner left out
    /// reports the default card.
    func cards(of runners: [URL]) -> [URL: Card] {
        picks.filter { runners.contains($0.key) }
    }

    /// The listed runners of `kind` and the card each picks, when they do
    /// not all pick the same one. A bottle's identity holds one card and
    /// every runner of the family runs every bottle, so Cuvee then leaves
    /// bottles' identity as it is rather than let the last Apply win.
    public func cardConflict(of kind: RunnerKind) -> [(runner: Runner, card: Card)]? {
        guard kind.hasBottles else { return nil }
        let family = runners.filter { $0.kind == kind }.map { (runner: $0, card: card(for: $0)) }
        return Set(family.map(\.card)).count > 1 ? family : nil
    }

    /// The bottles a GPU identity job on `runner` gives the identity: every
    /// bottle of its family, or none while the family's runners pick
    /// different cards.
    func identityBottles(of runner: Runner) -> [URL] {
        cardConflict(of: runner.kind) == nil ? familyBottles(of: runner) : []
    }

    /// The sentence each page of the family shows while its runners pick
    /// different cards: who picks which, and what the bottles hold, as read
    /// from disk. A bottle whose settings cannot be read holds nothing known
    /// and says so on its own row.
    public func cardConflictNote(of kind: RunnerKind) -> String? {
        guard let conflict = cardConflict(of: kind) else { return nil }
        let picked = conflict.map { "\($0.runner.name) picks the \($0.card.title)" }
        return "Bottles are shared by every \(kind.title) and hold one card. "
            + Self.sentenceList(picked) + ", so Apply leaves the bottles' identity as it is. "
            + Self.holding(bottles.filter { $0.runner == kind && $0.unreadable == nil }.map(\.card))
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
