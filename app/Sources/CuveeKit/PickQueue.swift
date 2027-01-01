import Foundation

/// Who a tick that the user did not make by hand belongs to: the card a
/// runner's GPU identity row depended on when a card pick ticked it, so a
/// pick back to it unticks the row; or the runner whose GPU identity tick
/// brought a DXMT row along, so that tick going unticks the row.
struct PickState: Equatable {
    var card: Card?
    var identityOf: URL?
}

/// A pick the user makes queues its change on that runner when it differs
/// from what is on disk: the row is ticked, shown as queued and counted in
/// the footer. A GPTK or DXMT picker resting on its default queues nothing,
/// whatever the runner has. A pick that goes back unticks the row, but only
/// when a pick ticked it: a card pick back to the card before it, a version
/// or build pick back to the default. A pick on a row turned off keeps it
/// after all, with what is picked.
extension AppModel {
    /// Picks the card `runner` reports and queues the change when it
    /// differs from what is on disk. Shared with ``pick(_:for:)``.
    func queueCardPick(for runner: Runner, from before: PickState) {
        takeBackTurnedOff(ResultKey(.wine, runner.path))
        queuePick(in: .wine, of: runner, from: before)
        queueDXMTForIdentity(of: runner)
    }

    /// Picks `runner`'s GPTK version, as its picker names it: nil is the
    /// default.
    public func pickGPTKVersion(_ id: String?, for runner: Runner) {
        guard pageWaits(of: runner) == nil, id != gptkPickerChoice(of: runner) else { return }
        let before = pickState(of: ResultKey(.gptk, runner.path))
        takeBackTurnedOff(ResultKey(.gptk, runner.path))
        setGPTKPick(id, for: runner)
        queuePick(in: .gptk, of: runner, from: before)
    }

    /// Picks `runner`'s DXMT build, as its picker names it: nil is the
    /// default.
    public func pickDXMTBuild(_ id: String?, for runner: Runner) {
        guard pageWaits(of: runner) == nil, id != dxmtPickerChoice(of: runner) else { return }
        let before = pickState(of: ResultKey(.dxmt, runner.path))
        takeBackTurnedOff(ResultKey(.dxmt, runner.path))
        setDXMTPick(id, for: runner)
        queuePick(in: .dxmt, of: runner, from: before)
    }

    /// Turns `runner`'s Direct3D 12 on or off. With no DXMT change queued
    /// for it, a switch away from its disk queues one with the build it
    /// holds, picked so the change is Direct3D 12 alone; the switch back
    /// drops that pick again.
    public func pickDXMTD3D12(_ on: Bool, for runner: Runner) {
        guard canPickDXMTD3D12(for: runner), on != dxmtD3D12Shown(for: runner) else { return }
        takeBackTurnedOff(ResultKey(.dxmt, runner.path))
        // With DXMT kept after all, its disk may hold what is asked for.
        guard on != dxmtD3D12Shown(for: runner) else { return }
        let before = pickState(of: ResultKey(.dxmt, runner.path))
        let held = heldDXMTBuild(of: runner)
        if dxmtPicks[runner.path] == nil, !isSelected(runner.path, in: .dxmt), let held {
            setDXMTPick(held.id, for: runner)
        } else if on == runner.dxmtHasD3D12, let held, dxmtPicks[runner.path] == held.id {
            dxmtPicks[runner.path] = nil
        }
        d3d12Choices[runner.path] = on
        queuePick(in: .dxmt, of: runner, from: before)
    }

    /// Picks ``dxmtD3D12Build(for:)`` for `runner` with Direct3D 12 on.
    public func chooseDXMTD3D12Build(for runner: Runner) {
        guard pageWaits(of: runner) == nil, dxmtD3D12Build(for: runner) != nil else { return }
        let before = pickState(of: ResultKey(.dxmt, runner.path))
        takeBackTurnedOff(ResultKey(.dxmt, runner.path))
        takeDXMTD3D12Build(for: runner)
        queuePick(in: .dxmt, of: runner, from: before)
    }

    /// True when `runner`'s Direct3D 12 switch can be used: no run holds
    /// it, its chosen build can take it and its DXMT row can be ticked.
    public func canPickDXMTD3D12(for runner: Runner) -> Bool {
        dxmtD3D12Hint(for: runner) == nil
    }

    /// Why `runner`'s Direct3D 12 switch cannot be used now, for VoiceOver
    /// to say with it; nil while it can. What holds the whole page comes
    /// first, as it passes; then the line under the switch; then its DXMT
    /// row's reason.
    public func dxmtD3D12Hint(for runner: Runner) -> String? {
        if let waits = pageWaits(of: runner) { return waits }
        if case .unavailable(let reason) = dxmtD3D12Eligibility(for: runner) { return reason }
        if case .unavailable(let reason) = eligibility(of: runner, in: .dxmt) { return reason }
        return nil
    }

    /// What a ticked row's change does, as the row says it; nil when the
    /// row is not ticked.
    public func queuedNote(of target: URL, in section: PatchSection) -> String? {
        guard isSelected(target, in: section) else { return nil }
        let runner = runners.first { $0.path == target }
        let eligibility =
            if let runner {
                queuedEligibility(of: runner, in: section)
            } else if let bottle = bottles.first(where: { $0.path == target }) {
                eligibility(of: bottle, in: section)
            } else {
                Eligibility.unavailable("")
            }
        switch eligibility {
        case .change(let phrase): return "Queued to \(phrase)."
        case .redo: return "Queued to do again from scratch."
        case .available, .unavailable, .keeps:
            return runner.flatMap { firstChange(of: $0, in: section) }.map { "Queued to \($0)." } ?? "Queued."
        }
    }

    /// What a change to a runner that holds nothing of it yet does: the
    /// card it will report, or the version it will install.
    func firstChange(of runner: Runner, in section: PatchSection) -> String? {
        switch section {
        case .wine: "report the \(card(for: runner).title)"
        case .gptk: chosenGPTKVersion(for: runner).map { "install \($0.version)" }
        case .dxmt:
            chosenDXMTBuild(for: runner).map {
                "install \($0.shortName)" + (installsDXMTD3D12(for: runner) ? " with Direct3D 12" : "")
            }
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            if case .change(let phrase) = switchEligibility(
                section, of: runner, to: switchTarget(section, of: runner))
            {
                phrase
            } else {
                nil
            }
        }
    }

    // MARK: - Ticking and unticking

    /// The card the row at `key` depends on, now; nothing for GPTK and
    /// DXMT rows, whose picks are measured against the default.
    func pickState(of key: ResultKey) -> PickState {
        guard key.section == .wine, let runner = runners.first(where: { $0.path == key.target }) else {
            return PickState()
        }
        return PickState(card: card(for: runner))
    }

    /// True when `runner`'s GPTK or DXMT picks rest where they start: the
    /// version or build on the default, and the Direct3D 12 switch on what
    /// the disk has. Never for the GPU identity, which has no default.
    func picksAtDefault(of runner: Runner, in section: PatchSection) -> Bool {
        switch section {
        case .wine, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            false
        case .gptk: gptkPicks[runner.path] == nil
        case .dxmt:
            dxmtPicks[runner.path] == nil && (d3d12Choices[runner.path].map { $0 == runner.dxmtHasD3D12 } ?? true)
        }
    }

    /// Ticks `runner`'s row when its change now differs from the disk,
    /// remembering the card before it, then unticks what picks have led
    /// back, which includes a pick onto the default.
    private func queuePick(in section: PatchSection, of runner: Runner, from before: PickState) {
        ticksChangedSinceRun = true
        if runners(in: section).contains(runner), eligibility(of: runner, in: section).changesDisk,
            !isSelected(runner.path, in: section)
        {
            selection[section, default: []].insert(runner.path)
            pickTicks[ResultKey(section, runner.path)] = before
        }
        settlePickTicks()
    }

    /// Unticks each row a pick ticked once its picks are back: the card
    /// where it was before the pick, a version or build on the default. A
    /// row whose change no longer differs from the disk is unticked too, as
    /// is a DXMT row whose GPU identity tick went, and so are rows that
    /// needed one of them.
    func settlePickTicks() {
        var unticked = false
        for (key, before) in pickTicks {
            guard isSelected(key.target, in: key.section) else {
                pickTicks[key] = nil
                continue
            }
            let runner = runners.first { $0.path == key.target }
            let changesDisk =
                if let runner {
                    queuedEligibility(of: runner, in: key.section).changesDisk
                } else if let bottle = bottles.first(where: { $0.path == key.target }) {
                    eligibility(of: bottle, in: key.section).changesDisk
                } else {
                    false
                }
            guard changesDisk else {
                untick(key)
                unticked = true
                continue
            }
            // A DXMT row a GPU identity tick brought along goes with that
            // tick, below, once every pick has settled.
            guard before.identityOf == nil, let runner else { continue }
            let back =
                key.section == .wine ? pickState(of: key) == before : picksAtDefault(of: runner, in: key.section)
            guard back else { continue }
            untick(key)
            unticked = true
        }
        for (key, before) in pickTicks {
            guard let owner = before.identityOf, !isSelected(owner, in: .wine) else { continue }
            untick(key)
            unticked = true
        }
        guard unticked else { return }
        pruneSelection()
        forgetD3D12ChoiceUnlessQueued()
    }

    private func untick(_ key: ResultKey) {
        selection[key.section, default: []].remove(key.target)
        // The build a GPU identity tick picked goes with its tick; one the
        // user picked stays.
        if key.section == .dxmt, pickTicks[key]?.identityOf != nil,
            let runner = runners.first(where: { $0.path == key.target }),
            dxmtPicks[key.target] == heldDXMTBuild(of: runner)?.id
        {
            dxmtPicks[key.target] = nil
        }
        pickTicks[key] = nil
    }
}
