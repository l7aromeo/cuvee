import Foundation

/// Re-reads of what changed while the window is open, each through the
/// engine and as small as the change allows: whether runners run, one
/// runner, one bottle, or the lists of runners and bottles. ``LiveState``
/// decides which one an event calls for. None runs during a run, whose own
/// check of the disk follows it, or during a full check.
extension AppModel {
    /// True when a re-read may go now.
    var canReadAgain: Bool {
        !run.isRunning && !detection.isLoading
    }

    /// Reads again whether each runner runs, and nothing else of it but the
    /// crash handlers closed games left on it; the leftover processes too
    /// while a page lists them, so the note goes once they end. A runner no
    /// longer there makes the runners and bottles listed again. Returns the
    /// runners that ran before and do not now.
    @discardableResult
    func rereadRunning() async -> Set<URL> {
        guard canReadAgain, !runners.isEmpty else { return [] }
        let read = await engine.running(runners.map(\.path))
        guard canReadAgain else { return [] }
        var stopped: Set<URL> = []
        var gone = false
        for found in read {
            crashHandlers.take(found)
            guard let index = runners.firstIndex(where: { $0.path == found.runner }) else { continue }
            guard let blockers = found.blockers else {
                gone = true
                continue
            }
            let wasRunning = runners[index].isRunning
            // The engine lists running first, then the rest.
            runners[index].blockers = blockers + runners[index].blockers.filter { !$0.kind.isAboutRunning }
            if wasRunning, !runners[index].isRunning { stopped.insert(found.runner) }
        }
        settleQueue()
        if gone { await relist() }
        if !leftoverProcesses.isEmpty { await loadLeftovers() }
        return stopped
    }

    /// Reads the runner at `url` again, whole. One the engine no longer
    /// finds makes the lists read again, which drops it with a note.
    func reread(runner url: URL) async {
        guard canReadAgain, let before = runners.first(where: { $0.path == url }) else { return }
        do {
            var runner = try await engine.inspectRunner(at: url)
            runner.pickedByHand = before.pickedByHand
            guard canReadAgain, let index = runners.firstIndex(where: { $0.path == url }) else { return }
            runners[index] = runner
            settleQueue()
            await loadGamesSee()
        } catch {
            await relist()
        }
    }

    /// Reads the bottle at `url` again, whole, as ``reread(runner:)`` does
    /// a runner.
    func reread(bottle url: URL) async {
        guard canReadAgain, let before = bottles.first(where: { $0.path == url }) else { return }
        do {
            var bottle = try await engine.inspectBottle(at: url)
            bottle.pickedByHand = before.pickedByHand
            guard canReadAgain, let index = bottles.firstIndex(where: { $0.path == url }) else { return }
            bottles[index] = bottle
            settleQueue()
            await loadGamesSee()
        } catch {
            await relist()
        }
    }

    /// Lists runners and bottles again without the window showing a check:
    /// what appeared is added and what went is dropped with a note, as a
    /// full check does.
    func relist() async {
        guard canReadAgain else { return }
        await refresh(quietly: true)
    }

    // MARK: - Changes held while the user clears a blocker

    /// True when `runner`'s row in `section` is ticked and waits only for
    /// blockers the user clears outside Cuvee (``Blocker/Kind/holdsTick``):
    /// the tick stays, and Apply waits.
    func isHeld(_ runner: Runner, in section: PatchSection) -> Bool {
        guard isSelected(runner.path, in: section), !runner.blockers.isEmpty,
            runner.blockers.allSatisfy(\.kind.holdsTick)
        else { return false }
        return eligibility(of: runner.cleared, in: section).canTick
    }

    /// What `runner`'s ticked row in `section` changes: its eligibility once
    /// what holds it is cleared, or its own when nothing holds it.
    func queuedEligibility(of runner: Runner, in section: PatchSection) -> Eligibility {
        eligibility(of: isHeld(runner, in: section) ? runner.cleared : runner, in: section)
    }

    /// Why Apply waits: a runner with a change queued is held, in the
    /// engine's words. Nil when none is.
    var heldReason: String? {
        for section in PatchSection.allCases {
            for runner in runners(in: section) where isHeld(runner, in: section) {
                return runner.blockers.first?.message
            }
        }
        let goBack = runners.filter { runner in
            isPutBackQueued(on: runner) || rowsTurnedOff.contains { $0.target == runner.path }
        }
        return goBack.compactMap(\.blockers.first?.message).first
    }

    // MARK: - The network and the lists

    /// What the GPTK and DXMT lists say while the Mac is offline.
    static let offlineNote = "The Mac is offline. The list is fetched again once it is back online."

    /// The Mac went offline or came back. Offline, a list not in yet says
    /// so; back online, each list not in is fetched again.
    func networkChanged(online: Bool) async {
        guard online == isOffline else { return }
        isOffline = !online
        guard online else {
            if dxmtBuilds.value == nil { dxmtBuilds = .failed(Self.offlineNote) }
            sayGPTKListOffline()
            return
        }
        guard canReadAgain else { return }
        if unavailableReason(.dxmt) == nil, dxmtBuilds.value == nil { await loadDXMTBuilds() }
        if unavailableReason(.gptk) == nil, appleSession != nil, gptkVersions.value == nil {
            await loadGPTKVersions(asksForSignIn: false)
        }
    }

    /// While offline, a GPTK list not in yet for a signed-in account says
    /// so. Called again once the Keychain gives back a kept session, which
    /// may come after the Mac went offline.
    func sayGPTKListOffline() {
        guard isOffline, appleSession != nil else { return }
        switch gptkVersions {
        case .idle, .loading, .failed: gptkVersions = .failed(Self.offlineNote)
        case .loaded, .signInNeeded, .notEntitled, .noneListed: break
        }
    }

    /// Fetches DXMT's builds again, so a release out since shows.
    func fetchDXMTBuildsAgain() async {
        guard canReadAgain, !isOffline, unavailableReason(.dxmt) == nil else { return }
        await loadDXMTBuilds()
    }

    /// Asks Apple again, which is the only way to learn whether it still
    /// takes the session; a session it no longer takes shows on the GPTK
    /// rows, without opening the sign-in sheet unasked.
    func checkAppleSession() async {
        guard canReadAgain, !isOffline, appleSession != nil, unavailableReason(.gptk) == nil else { return }
        await loadGPTKVersions(asksForSignIn: false)
    }
}

extension Runner {
    /// True when the last read found its app, launcher or Wine running, or
    /// could not tell.
    public var isRunning: Bool {
        blockers.contains { $0.kind.isAboutRunning }
    }

    /// The runner as it reads once nothing blocks it.
    var cleared: Runner {
        var cleared = self
        cleared.blockers = []
        return cleared
    }
}
