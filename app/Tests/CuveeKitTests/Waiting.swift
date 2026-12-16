import Observation
import Synchronization
import Testing

// How a test waits for what a background task does: for the change itself,
// never for a timer or a count of turns, so a slow machine only makes it
// wait longer. Each test that waits carries `waitLimit`, which ends a wait
// whose change never comes.

/// How long a test may wait for a change before it fails: far beyond any
/// machine's slowness, short enough to end a run whose change never comes.
let waitLimit = TimeLimitTrait.timeLimit(.minutes(1))

/// Returns once `condition` holds, checking it again each time a model
/// property it reads changes. It may read only what the main actor sets, as
/// it does all of `AppModel`: no change can then come between the check and
/// the subscription. A test engine's own state is waited for with `Calls`.
///
/// - Throws: `CancellationError` when the test's time limit ends the wait.
@MainActor
func until(_ condition: @escaping @MainActor () -> Bool) async throws {
    while !condition() {
        let (changes, changed) = AsyncStream.makeStream(of: Void.self)
        withObservationTracking {
            _ = condition()
        } onChange: {
            changed.finish()
        }
        // Ends at the change, or when the test is cancelled.
        for await _ in changes {}
        try Task.checkCancellation()
    }
}

/// Counts the calls a test's own engine or store gets, from any thread, and
/// lets the test wait for them.
final class Calls: Sendable {
    private struct State {
        var count = 0
        var waiting: [(count: Int, test: AsyncStream<Void>.Continuation)] = []
    }

    private let state = Mutex(State())

    /// Counts one more call, whose effects a test that waited for it may
    /// read at once: call it after they are in place.
    func add() {
        let reached = state.withLock { state in
            state.count += 1
            defer { state.waiting.removeAll { $0.count <= state.count } }
            return state.waiting.filter { $0.count <= state.count }
        }
        for wait in reached { wait.test.finish() }
    }

    /// Returns once there have been `count` calls in all.
    ///
    /// - Throws: `CancellationError` when the test's time limit ends the wait.
    func reach(_ count: Int) async throws {
        let (calls, reached) = AsyncStream.makeStream(of: Void.self)
        state.withLock { state in
            if state.count >= count { reached.finish() } else { state.waiting.append((count, reached)) }
        }
        // Ends at the call, or when the test is cancelled.
        for await _ in calls {}
        try Task.checkCancellation()
    }
}
