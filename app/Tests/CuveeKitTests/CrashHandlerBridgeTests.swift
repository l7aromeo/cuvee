import CuveeBackend
import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// Crash handlers as the bridge hands them over: listed with whether each
// runner runs, and ended with the engine's sentence for each.

/// Lists one handler on every runner asked about, and answers a Force Quit
/// of handlers with one result of each kind, recording what it was asked.
private final class HandlerBridge: CuveeEngine, @unchecked Sendable {
    let asked = Mutex<[(runner: String, handlers: [CuveeBackend.LeftHandler])]>([])

    init() { super.init(noHandle: NoHandle()) }

    required init(unsafeFromHandle handle: UInt64) { super.init(unsafeFromHandle: handle) }

    override func running(paths: [String]) -> [RunnerRunning] {
        paths.map { path in
            RunnerRunning(
                path: path, blockers: [],
                handlers: [CuveeBackend.LeftHandler(pid: 10, name: "crashpad_handler.exe", game: "Game.exe")],
                onlyHandlers: true)
        }
    }

    override func forceQuitHandlers(runner: String, handlers: [CuveeBackend.LeftHandler]) -> [QuitResult] {
        asked.withLock { $0.append((runner, handlers)) }
        return [
            QuitResult(
                pid: 10, name: "crashpad_handler.exe", outcome: .quit,
                message: "crashpad_handler.exe (pid 10) has ended."),
            QuitResult(pid: 11, name: nil, outcome: .gone, message: "pid 11 had already ended."),
            QuitResult(
                pid: 12, name: "crashpad_handler.exe", outcome: .leftRunning(why: "Game.exe is running"),
                message: "crashpad_handler.exe (pid 12) was left running: Game.exe is running."),
            QuitResult(
                pid: 13, name: "UnityCrashHandler64.exe", outcome: .failed(why: "operation not permitted"),
                message: "UnityCrashHandler64.exe (pid 13) could not be force quit: operation not permitted"),
        ]
    }
}

private let runner = URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory)

@Test func theBridgesHandlersComeAcrossWithTheirRunner() async {
    let read = await BackendEngine(engine: HandlerBridge()).running([runner])
    #expect(
        read == [
            RunningRead(
                runner: runner, blockers: [],
                handlers: [CuveeKit.LeftHandler(pid: 10, name: "crashpad_handler.exe", game: "Game.exe")],
                onlyHandlers: true)
        ])
}

@Test func theBridgeEndsTheHandlersOnTheRunnerTheyWereListedFor() async throws {
    let bridge = HandlerBridge()
    let listed = [
        CuveeKit.LeftHandler(pid: 10, name: "crashpad_handler.exe", game: "Game.exe"),
        CuveeKit.LeftHandler(pid: 13, name: "UnityCrashHandler64.exe", game: "Other.exe"),
    ]
    _ = await BackendEngine(engine: bridge).forceQuitHandlers(runner: runner, listed)
    let asked = try #require(bridge.asked.withLock { $0 }.first)
    #expect(asked.runner == "/Applications/CrossOver.app")
    #expect(asked.handlers.map(\.pid) == [10, 13])
    #expect(asked.handlers.map(\.name) == ["crashpad_handler.exe", "UnityCrashHandler64.exe"])
    #expect(asked.handlers.map(\.game) == ["Game.exe", "Other.exe"])
}

@Test func theBridgesHandlerResultsKeepTheEnginesSentences() async {
    let results = await BackendEngine(engine: HandlerBridge()).forceQuitHandlers(
        runner: runner, [CuveeKit.LeftHandler(pid: 10, name: "crashpad_handler.exe", game: "Game.exe")])
    #expect(
        results == [
            ForceQuitResult(pid: 10, .quit),
            ForceQuitResult(pid: 11, .gone("pid 11 had already ended.")),
            ForceQuitResult(
                pid: 12, .leftRunning("crashpad_handler.exe (pid 12) was left running: Game.exe is running.")),
            ForceQuitResult(
                pid: 13, .failed("UnityCrashHandler64.exe (pid 13) could not be force quit: operation not permitted")),
        ])
}
