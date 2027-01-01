import Foundation

@testable import CuveeKit

// What a user does with a row's switch, as steps of a test.

extension AppModel {
    /// The row of `target`, a runner's own or a bottle's on the page of
    /// `page`, or else on the first page that shows it.
    func row(of target: URL, on page: URL? = nil) -> RowOwner? {
        if let runner = runners.first(where: { $0.path == target }) { return .runner(runner) }
        guard let bottle = bottles.first(where: { $0.path == target }),
            let runner = runners.first(where: { $0.path == page ?? $0.path && $0.runs(bottle) })
        else { return nil }
        return .bottle(bottle, on: runner)
    }

    /// Turns the switch of `target`'s row in `section` off and applies that,
    /// which puts back what its vendor ships.
    func putBack(_ target: URL, in section: PatchSection, on page: URL? = nil) async {
        guard let owner = row(of: target, on: page) else { return }
        if Self.switchSections.contains(section), case .runner(let runner) = owner {
            setSwitchShown(false, section, for: runner)
        } else {
            setRowShown(false, section, of: owner)
        }
        await apply()
    }

    /// Whether the switch of the row can be turned off now.
    func canTurnOff(_ owner: RowOwner, in section: PatchSection) -> Bool {
        rowInPlace(section, of: owner) && rowHint(section, of: owner) == nil
    }
}
