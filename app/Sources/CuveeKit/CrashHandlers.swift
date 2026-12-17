import Foundation

/// Crash handlers closed games left running, by runner: what the last read
/// of running state found, and what the runner's page shows of it.
struct CrashHandlerReads: Sendable, Equatable {
    /// The handlers each runner's last read listed.
    var last: [URL: [LeftHandler]] = [:]
    /// The handlers each runner's page shows: those the last two reads in
    /// a row both listed, so one caught between two states never shows.
    var shown: [URL: [LeftHandler]] = [:]
    /// Whether the handlers, with Wine's own servers and services, were all
    /// that kept each runner running at its last read.
    var onlyHandlers: [URL: Bool] = [:]

    /// Takes in one read of whether a runner runs.
    mutating func take(_ read: RunningRead) {
        let runner = read.runner
        guard read.blockers != nil else {
            forget(runner)
            return
        }
        let before = last[runner] ?? []
        last[runner] = read.handlers
        shown[runner] = read.handlers.filter(before.contains)
        onlyHandlers[runner] = read.onlyHandlers
    }

    /// Drops the handlers with these pids from what `runner`'s page shows
    /// and from its last read, so each needs two reads again to come back.
    mutating func drop(_ pids: Set<UInt32>, on runner: URL) {
        last[runner]?.removeAll { pids.contains($0.pid) }
        shown[runner]?.removeAll { pids.contains($0.pid) }
    }

    mutating func forget(_ runner: URL) {
        last[runner] = nil
        shown[runner] = nil
        onlyHandlers[runner] = nil
    }
}

extension AppModel {
    /// The crash handlers `runner`'s page shows, each with Force Quit in
    /// reach.
    public func handlers(shownOn runner: Runner) -> [LeftHandler] {
        crashHandlers.shown[runner.path] ?? []
    }

    /// True when the handlers `runner`'s page shows, with Wine's own servers
    /// and services, are all that keeps it running: their note then stands
    /// in for the line saying it is in use.
    public func handlersAloneKeepRunning(_ runner: Runner) -> Bool {
        !handlers(shownOn: runner).isEmpty && crashHandlers.onlyHandlers[runner.path] == true
    }

    /// The note `runner`'s page shows for its crash handlers, beside a
    /// Force Quit button; nil when there are none.
    public func handlerNote(of runner: Runner) -> String? {
        let shown = handlers(shownOn: runner)
        return shown.isEmpty ? nil : Self.handlerNote(shown, runner: runner.name)
    }

    /// Why the last Force Quit could not end the handlers `runner`'s page
    /// shows.
    public func handlerFailures(of runner: Runner) -> [String] {
        handlers(shownOn: runner).compactMap { forceQuitFailures[$0.pid] }
    }

    /// Ends these crash handlers off the main thread, each only while it
    /// still is the handler of that closed game on `runner`, then reads the
    /// disk again. What did not simply end goes to the log; a failure also
    /// stays under the note until the next Force Quit of that handler. The
    /// rest leave the page until two reads in a row list them again.
    public func forceQuit(_ listed: [LeftHandler], on runner: Runner) async {
        guard !isForceQuitting, !run.isRunning, !listed.isEmpty else { return }
        isForceQuitting = true
        let results = await engine.forceQuitHandlers(runner: runner.path, listed)
        for handler in listed { forceQuitFailures[handler.pid] = nil }
        var settled: Set<UInt32> = []
        for result in results {
            switch result.outcome {
            case .quit: settled.insert(result.pid)
            case .gone(let sentence), .notLeftover(let sentence), .leftRunning(let sentence):
                appendLog(sentence)
                settled.insert(result.pid)
            case .failed(let sentence):
                appendLog(sentence)
                forceQuitFailures[result.pid] = sentence
            }
        }
        crashHandlers.drop(settled, on: runner.path)
        isForceQuitting = false
        await refresh()
    }

    /// The note for these handlers on the runner the page names `runner`.
    static func handlerNote(_ handlers: [LeftHandler], runner: String) -> String {
        if handlers.count == 1, let handler = handlers.first {
            return "\(handler.name) is still running, though \(handler.game) has closed. It keeps the game's "
                + "shader cache locked, so the next launch may compile its shaders again. Cuvee can't change "
                + "\(runner) until it ends. If the game crashed, it may still be sending a report."
        }
        let listed = handlers.map { "\($0.name) for \($0.game) (pid \($0.pid))" }.joined(separator: ", ")
        return "Crash handlers are still running, though their games have closed: \(listed). They keep the "
            + "games' shader caches locked, so the next launches may compile their shaders again. Cuvee can't "
            + "change \(runner) until they end. If a game crashed, it may still be sending a report."
    }
}
