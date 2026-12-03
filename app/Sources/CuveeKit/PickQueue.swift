import Foundation

/// The picks a row's change depends on, as they stood at one moment: the
/// runner's card for the GPU identity, the GPTK version, or the DXMT build
/// with Direct3D 12.
struct PickState: Equatable {
    var card: Card?
    var gptkVersion: String?
    var dxmtBuild: String?
    var d3d12: Bool?
}

/// A pick or a switch whose value differs from what is on disk queues its
/// change: the row is ticked, shown as queued and counted in the footer. A
/// pick that goes back unticks the row, but only when a pick ticked it.
extension AppModel {
    /// The runners a pick on `page`'s page ticks for `section`: the page's
    /// runner only, though the GPTK version, the DXMT build and Direct3D 12
    /// are one choice for every runner.
    ///
    /// Open decision: a shared pick could instead tick every runner whose
    /// installed version differs. This is the one place that decides it.
    func runnersAPickTicks(in section: PatchSection, onPageOf page: Runner) -> [Runner] {
        runners(in: section).filter { $0.path == page.path }
    }

    /// Picks the card `runner` reports and queues the change when it
    /// differs from what is on disk. Shared with ``pick(_:for:)``.
    func queueCardPick(for runner: Runner, from before: PickState) {
        queuePick(in: .wine, onPageOf: runner, from: [runner.path: before])
    }

    /// Picks the GPTK version from `page`'s page; nil is the latest.
    public func pickGPTKVersion(_ id: String?, onPageOf page: Runner) {
        guard !run.isRunning, id != chosenGPTKVersionID else { return }
        let before = pickStates(in: .gptk, onPageOf: page)
        chosenGPTKVersionID = id
        queuePick(in: .gptk, onPageOf: page, from: before)
    }

    /// Picks the DXMT build from `page`'s page, as the picker names it:
    /// nil is the default build.
    public func pickDXMTBuild(_ choice: String?, onPageOf page: Runner) {
        guard !run.isRunning, choice != dxmtPickerChoice else { return }
        let before = pickStates(in: .dxmt, onPageOf: page)
        dxmtPickerChoice = choice
        queuePick(in: .dxmt, onPageOf: page, from: before)
    }

    /// Turns Direct3D 12 on or off from `page`'s page. With no DXMT change
    /// queued, a switch away from the disk queues one on the page's runner.
    ///
    /// Open decision: what the switch does with nothing queued. This is
    /// the narrower choice, through ``runnersAPickTicks(in:onPageOf:)``.
    public func pickDXMTD3D12(_ on: Bool, onPageOf page: Runner) {
        guard canPickDXMTD3D12(onPageOf: page), on != dxmtD3D12Shown else { return }
        let before = pickStates(in: .dxmt, onPageOf: page)
        wantsDXMTD3D12 = on
        queuePick(in: .dxmt, onPageOf: page, from: before)
    }

    /// Chooses ``dxmtD3D12Build`` with Direct3D 12 on, from `page`'s page.
    public func chooseDXMTD3D12Build(onPageOf page: Runner) {
        guard !run.isRunning, dxmtD3D12Build != nil else { return }
        let before = pickStates(in: .dxmt, onPageOf: page)
        chooseDXMTD3D12Build()
        queuePick(in: .dxmt, onPageOf: page, from: before)
    }

    /// True when the Direct3D 12 switch on `page`'s page can be used: the
    /// chosen build can take it and the page's DXMT row can be ticked.
    public func canPickDXMTD3D12(onPageOf page: Runner) -> Bool {
        !run.isRunning && dxmtD3D12Eligibility.canTick && eligibility(of: page, in: .dxmt).canTick
    }

    /// What a ticked row's change does, as the row says it; nil when the
    /// row is not ticked.
    public func queuedNote(of target: URL, in section: PatchSection) -> String? {
        guard isSelected(target, in: section) else { return nil }
        let runner = runners.first { $0.path == target }
        let eligibility =
            if let runner {
                eligibility(of: runner, in: section)
            } else if let bottle = bottles.first(where: { $0.path == target }) {
                eligibility(of: bottle, in: section)
            } else {
                Eligibility.unavailable("")
            }
        switch eligibility {
        case .change(let phrase): return "Queued to \(phrase)."
        case .redo: return "Queued to do again from scratch."
        case .available, .unavailable:
            return runner.flatMap { firstChange(of: $0, in: section) }.map { "Queued to \($0)." } ?? "Queued."
        }
    }

    /// What a change to a runner that holds nothing of it yet does: the
    /// card it will report, or the version it will install.
    private func firstChange(of runner: Runner, in section: PatchSection) -> String? {
        switch section {
        case .wine: "report the \(card(for: runner).title)"
        case .gptk: chosenGPTKVersion.map { "install \($0.version)" }
        case .dxmt: chosenDXMTBuild.map { "install \($0.shortName)" + (installsDXMTD3D12 ? " with Direct3D 12" : "") }
        }
    }

    // MARK: - Ticking and unticking

    /// The picks each runner a pick on `page` reaches depends on, now.
    private func pickStates(in section: PatchSection, onPageOf page: Runner) -> [URL: PickState] {
        Dictionary(
            uniqueKeysWithValues: runnersAPickTicks(in: section, onPageOf: page).map {
                ($0.path, pickState(of: ResultKey(section, $0.path)))
            })
    }

    /// The picks the row at `key` depends on, now.
    func pickState(of key: ResultKey) -> PickState {
        switch key.section {
        case .wine:
            let runner = runners.first { $0.path == key.target }
            return PickState(card: runner.map(card(for:)))
        case .gptk: return PickState(gptkVersion: chosenGPTKVersion?.id)
        case .dxmt: return PickState(dxmtBuild: chosenDXMTBuild?.id, d3d12: installsDXMTD3D12)
        }
    }

    /// Ticks each runner the pick reaches whose change now differs from
    /// the disk, remembering the picks before it, then unticks what picks
    /// have led back.
    private func queuePick(in section: PatchSection, onPageOf page: Runner, from before: [URL: PickState]) {
        ticksChangedSinceRun = true
        for runner in runnersAPickTicks(in: section, onPageOf: page) {
            guard eligibility(of: runner, in: section).changesDisk, !isSelected(runner.path, in: section)
            else { continue }
            selection[section, default: []].insert(runner.path)
            pickTicks[ResultKey(section, runner.path)] = before[runner.path]
        }
        settlePickTicks()
    }

    /// Unticks each row a pick ticked once the picks are back where they
    /// were before it, or its change no longer differs from the disk.
    /// Rows that needed one of them lose their tick too.
    func settlePickTicks() {
        var unticked = false
        for (key, before) in pickTicks {
            guard isSelected(key.target, in: key.section) else {
                pickTicks[key] = nil
                continue
            }
            let runner = runners.first { $0.path == key.target }
            let changesDisk = runner.map { eligibility(of: $0, in: key.section).changesDisk } ?? false
            guard !changesDisk || pickState(of: key) == before else { continue }
            selection[key.section, default: []].remove(key.target)
            pickTicks[key] = nil
            unticked = true
        }
        guard unticked else { return }
        pruneSelection()
        forgetD3D12ChoiceUnlessQueued()
    }
}
