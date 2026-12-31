import Foundation

/// Restore Originals, the button at the top of a runner's page: it puts back
/// at once everything of Cuvee's the page has, in the runner and in the
/// bottles it runs. Each bottle's files are a job of their own, after the
/// runner's: a job that names a bottle does nothing at all while that bottle
/// is in use or another CrossOver is open, and must hold up no other. GPU
/// identity stays one job, since a bottle's card goes with its Wine's.
///
/// A bottle's files stay while another CrossOver has the build they are
/// copies of, as with Put everything back (PutBack.swift). Its row then says
/// which one.
extension AppModel {
    /// Whether Restore Originals has something to put back on `runner`'s
    /// page, and nothing it has to wait for.
    public func canRestoreAll(of runner: Runner) -> Bool {
        !run.isRunning && restoreWaits(runner: runner) == nil && !rowsToRestore(on: runner).isEmpty
    }

    /// The rows it puts back, in the order it does. GPU identity is one of
    /// them where only bottles still hold the card, as after an update of
    /// their CrossOver.
    func rowsToRestore(on runner: Runner) -> [ResultKey] {
        var own = restorableSections(of: runner)
        if !own.contains(.wine), !bottlesLeftWithIdentity(by: runner).isEmpty { own.insert(.wine, at: 0) }
        return own.map { ResultKey($0, runner.path) }
            + bottleFiles(on: runner).filter(\.neededBy.isEmpty).map(\.row)
    }

    /// The rows it leaves alone, each with the reason its line gives.
    func rowsLeftAlone(on runner: Runner) -> [(row: ResultKey, why: String)] {
        bottleFiles(on: runner).filter { !$0.neededBy.isEmpty }.map { files in
            let names = Self.sentenceList(files.neededBy.map(\.name))
            let have = files.neededBy.count == 1 ? "has" : "have"
            return (files.row, "\(names) still \(have) Cuvee's \(files.row.section == .gptk ? "GPTK" : "DXMT").")
        }
    }

    /// Cuvee's files in each bottle `runner` runs, as the row they go back
    /// in on its page, with the other CrossOvers that need them.
    private func bottleFiles(on runner: Runner) -> [(row: ResultKey, neededBy: [Runner])] {
        sections(of: runner).flatMap { section in
            bottlesHoldingFiles(of: section, on: runner).map { bottle in
                (
                    ResultKey(section, bottle.path, page: runner.path),
                    crossOvers(needing: section, in: bottle, besides: runner)
                )
            }
        }
    }

    // MARK: - Words

    /// What Restore Originals does on `runner`'s page, or why it does not, as
    /// its button's help.
    public func restoreAllHelp(of runner: Runner) -> String {
        if let busyNote { return busyNote }
        let rows = rowsToRestore(on: runner)
        let kept = Set(rowsLeftAlone(on: runner).map(\.row.target))
        let stay = kept.isEmpty ? [] : ["The \(bottleNames(at: kept)) \(Self.keepFiles(kept.count))"]
        guard !rows.isEmpty else { return ([Self.nothingToPutBack] + stay).joined(separator: " ") }
        if let waits = restoreWaits(runner: runner) { return waits }
        var goingBack = Set(rows.map(\.target)).subtracting([runner.path])
        if rows.contains(ResultKey(.wine, runner.path)) {
            goingBack.formUnion(bottlesLeftWithIdentity(by: runner).map(\.path))
        }
        let places =
            (restorableSections(of: runner).isEmpty ? [] : [runner.name])
            + (goingBack.isEmpty ? [] : ["the " + bottleNames(at: goingBack)])
        let does =
            "Puts back the originals of everything Cuvee changed in \(places.joined(separator: " and ")), at once, "
            + "whatever was applied since."
        return ([does] + stay).joined(separator: " ")
    }

    /// "bottle Games", "bottles Games and Steam".
    private func bottleNames(at paths: Set<URL>) -> String {
        let names = bottles.filter { paths.contains($0.path) }.map(\.name)
        return "\(names.count == 1 ? "bottle" : "bottles") \(Self.sentenceList(names))"
    }

    private static func keepFiles(_ count: Int) -> String {
        "\(count == 1 ? "keeps" : "keep") Cuvee's files while another CrossOver has Cuvee's GPTK or DXMT."
    }
}
