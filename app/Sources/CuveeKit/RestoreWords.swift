import Foundation

/// What Restore Original puts back, in words: beside its button before it
/// runs, and in the row's line after. It always goes back to what the vendor
/// ships, never to what an earlier Apply left, and it runs at once.
extension AppModel {
    /// What Restore Original does to a row of `runner`, as its button's help.
    nonisolated public static func restoreDoes(_ runner: Runner) -> String {
        "Puts back what \(runner.kind.title) ships here, at once, whatever was applied since. The other rows stay as "
            + "they are."
    }

    /// The same for a bottle's row.
    nonisolated public static let restoreDoesInBottle =
        "Puts back this bottle's own files, at once, whatever was applied since. The other rows stay as they are."

    /// What the line under the row at `key` says of its last run beside the
    /// outcome: what a Restore put back or did not get to, then what the
    /// engine noted.
    public func rowNotes(at key: ResultKey) -> [String] {
        [restoredLine(at: key), notPutBackLine(at: key)].compactMap { $0 } + (resultNotes[key] ?? [])
    }

    /// The line where Cancel came before a Restore of the row at `key`; nil
    /// for any other outcome. A change stopped like this is still queued for
    /// Apply, and so is a page's Put everything back, but a Restore is not.
    private func notPutBackLine(at key: ResultKey) -> String? {
        guard results[key] == .cancelled, restoredRows.contains(key), !pagesPutBack.contains(key.page ?? key.target)
        else { return nil }
        return "Cancelled; not put back"
    }

    /// What is back in the row at `key`, where its last run put the original
    /// back and finished; nil for any other run. It goes by what the disk
    /// held at the check that followed, so it names nothing else.
    func restoredLine(at key: ResultKey) -> String? {
        guard restoredRows.contains(key), results[key] == .done else { return nil }
        if let runner = runners.first(where: { $0.path == key.target }) {
            return Self.restoredWords(key.section, of: runner)
        }
        guard let bottle = bottles.first(where: { $0.path == key.target }),
            !canRestore(bottle: bottle, in: key.section)
        else { return nil }
        return Self.restoredInBottle
    }

    /// What `runner`'s row in `section` holds of its vendor's; nil where it
    /// holds something else.
    nonisolated static func restoredWords(_ section: PatchSection, of runner: Runner) -> String? {
        let vendor = runner.kind.title
        switch section {
        case .wine: return runner.wine == .original ? "\(vendor)'s own Wine files are back." : nil
        case .gptk: return restoredWords("GPTK", runner.gptk, of: vendor)
        case .dxmt: return restoredWords("DXMT", runner.dxmt, of: vendor)
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration:
            return switchState(section, in: runner) == .original ? "Off again, as \(vendor) ships it." : nil
        case .framePacing: return switchState(section, in: runner) == .original ? restoredPacing : nil
        }
    }

    nonisolated private static func restoredWords(
        _ component: String, _ state: ComponentState, of vendor: String
    ) -> String? {
        switch state {
        case .stock(let version):
            "\(vendor)'s own \(component)\(version.map { " \($0)" } ?? "") is back."
        case .absent: "\(component) is gone again: this \(vendor) ships without it."
        case .notApplicable, .installed, .unsupported, .present, .unknown: nil
        }
    }

    nonisolated static let restoredInBottle = "This bottle's own files are back."
    nonisolated static let restoredPacing = "Paced to the display again, the default."
}
