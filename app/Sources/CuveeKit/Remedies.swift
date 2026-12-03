import Foundation

// What the window does with a remedy the engine names for a disagreement:
// the row it ticks, on the runner whose page shows it, and its words.

extension AppModel {
    /// The row a remedy ticks on `runner`'s page; nil for a setting Cuvee
    /// does not change. A bottle's identity follows its runner's GPU
    /// identity, which is the row ticked for it.
    public func row(of remedy: Remedy, on runner: Runner) -> (section: PatchSection, target: URL)? {
        switch remedy {
        case .gpuIdentity, .bottleIdentity: (.wine, runner.path)
        case .dxmt: (.dxmt, runner.path)
        case .bottleDXMT(let bottle): (.dxmt, bottle)
        case .setting: nil
        }
    }

    /// Whether the remedy's row can be ticked, with the row's own reason
    /// when it cannot; nil for a setting Cuvee does not change.
    public func eligibility(of remedy: Remedy, on runner: Runner) -> Eligibility? {
        guard let row = row(of: remedy, on: runner) else { return nil }
        if row.target == runner.path { return eligibility(of: runner, in: row.section) }
        guard let bottle = bottles.first(where: { $0.path == row.target }) else {
            return .unavailable(Self.remedyBottleGone)
        }
        return eligibility(of: bottle, in: row.section)
    }

    /// Whether the remedy's row is ticked.
    public func isQueued(_ remedy: Remedy, on runner: Runner) -> Bool {
        row(of: remedy, on: runner).map { isSelected($0.target, in: $0.section) } ?? false
    }

    /// Ticks the remedy's row, when it can be ticked.
    public func queue(_ remedy: Remedy, on runner: Runner) {
        guard let row = row(of: remedy, on: runner), eligibility(of: remedy, on: runner)?.canTick == true else {
            return
        }
        setSelected(true, row.target, in: row.section)
    }

    /// What the remedy does, naming the row it ticks, or the setting and
    /// file that cause the disagreement.
    public func title(of remedy: Remedy) -> String {
        switch remedy {
        case .gpuIdentity:
            "Apply the GPU identity."
        case .bottleIdentity(let bottle):
            "Apply the GPU identity, which sets \(bottleName(bottle))'s DXMT_CONFIG."
        case .dxmt:
            "Install Cuvee's DXMT, whose NVAPI tells the runner's card."
        case .bottleDXMT(let bottle):
            "Add DXMT to \(bottleName(bottle)), which turns on its NVIDIA extension and copies Cuvee's DLLs."
        case .setting(let setting, let file):
            "\(setting) in \(file.lastPathComponent) sets this. Cuvee leaves it as it is, so change it there."
        }
    }

    /// The name a bottle shows, or its folder's when it is no longer listed.
    private func bottleName(_ url: URL) -> String {
        bottles.first { $0.path == url }?.name ?? url.lastPathComponent
    }

    public static let remedyBottleGone = "The bottle is no longer listed. Check again."
}
