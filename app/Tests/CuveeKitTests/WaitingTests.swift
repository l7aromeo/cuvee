import Testing

// The waits the other tests use: one whose change never comes ends with its
// test's time limit, which cancels the test, rather than hold the whole run.

@Test(waitLimit) @MainActor func aWaitForAStateThatNeverComesEndsWhenCancelled() async {
    let wait = Task { try await until { false } }
    // Waiting by the time it is cancelled.
    await Task.yield()
    wait.cancel()
    await #expect(throws: CancellationError.self) { try await wait.value }
}

@Test(waitLimit) @MainActor func aWaitForACallThatNeverComesEndsWhenCancelled() async {
    let calls = Calls()
    let wait = Task { try await calls.reach(1) }
    await Task.yield()
    wait.cancel()
    await #expect(throws: CancellationError.self) { try await wait.value }
}

@Test(waitLimit) @MainActor func aWaitForCallsEndsAtTheLastOfThem() async throws {
    let calls = Calls()
    var ended = false
    let wait = Task {
        try await calls.reach(2)
        ended = true
    }
    await Task.yield()
    calls.add()
    // The wait would run before this goes on, had one call ended it.
    await Task.yield()
    #expect(!ended)
    // From another thread, as an engine's calls come.
    await Task.detached { calls.add() }.value
    try await wait.value
    #expect(ended)
    // Calls that came already are not waited for.
    try await calls.reach(2)
}
