import Foundation
import Observation
import Testing

@testable import CuveeKit

// The Apple session kept in the Keychain is read after launch, off the
// main thread: a Keychain prompt that is slow, hidden or stuck never holds
// the window, and until the read ends the account is neither signed in nor
// signed out.

/// A store whose read waits until the test lets it through, as the
/// Keychain does while it asks the user, and that notes where it was
/// called from. A read on the main thread gives up after `limit`, so a
/// model that reads it there fails its test rather than hangs it; a read
/// off it waits however long the test takes, so a slow machine never lets
/// it through early. Every test using it lets the read through.
final class HeldSessionStore: SessionStore, @unchecked Sendable {
    private let session: AppleSession?
    private let limit: Duration
    private let gate = DispatchSemaphore(value: 0)
    private let lock = NSLock()
    private var readOnMain: Bool?
    private var answered = false
    private var waitingForRead: [CheckedContinuation<Void, Never>] = []

    init(_ session: AppleSession?, limit: Duration = .seconds(2)) {
        self.session = session
        self.limit = limit
    }

    /// True when the read ran on the main thread; nil before it started.
    var wasReadOnMain: Bool? { lock.withLock { readOnMain } }
    /// True once the read has given its answer.
    var hasAnswered: Bool { lock.withLock { answered } }

    func letThrough() { gate.signal() }

    /// Returns once the read has started, however long that takes.
    func readStarted() async {
        await withCheckedContinuation { (started: CheckedContinuation<Void, Never>) in
            let already = lock.withLock {
                if readOnMain != nil { return true }
                waitingForRead.append(started)
                return false
            }
            if already { started.resume() }
        }
    }

    func load() throws -> AppleSession? {
        let onMain = Thread.isMainThread
        let waiting = lock.withLock {
            readOnMain = onMain
            defer { waitingForRead = [] }
            return waitingForRead
        }
        for started in waiting { started.resume() }
        if onMain {
            let seconds = Double(limit.components.seconds) + Double(limit.components.attoseconds) / 1e18
            _ = gate.wait(timeout: .now() + seconds)
        } else {
            gate.wait()
        }
        lock.withLock { answered = true }
        return session
    }

    func save(_ session: AppleSession) throws {}
    func delete() throws {}
}

@MainActor
private func model(_ store: any SessionStore, patience: Duration = AppModel.keychainPatience) -> AppModel {
    AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: store,
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true, keychainPatience: patience)
}

/// Returns once `condition` holds, checking it again each time a model
/// property it reads changes. A background task that is slow only makes it
/// wait longer; a state that never comes is caught by the test's
/// `waitLimit`.
@MainActor
private func until(_ condition: @escaping @MainActor () -> Bool) async {
    while !condition() {
        await withCheckedContinuation { (changed: CheckedContinuation<Void, Never>) in
            withObservationTracking {
                _ = condition()
            } onChange: {
                changed.resume()
            }
        }
    }
}

/// How long a test may wait for a state before it fails: far beyond any
/// machine's slowness, short enough to end a run whose state never comes.
private let waitLimit = TimeLimitTrait.timeLimit(.minutes(1))

@Test(waitLimit) @MainActor func theWindowIsUsableWhileTheKeychainHoldsTheSession() async throws {
    let store = HeldSessionStore(PreviewEngine.madeUpSession)
    let model = model(store)
    // Made without waiting for the read, which runs off the main thread.
    #expect(!store.hasAnswered)
    #expect(model.sessionCheck == .checking)
    await store.readStarted()
    #expect(store.wasReadOnMain == false)

    let check = Task { await model.refresh() }
    // refresh() lists the runners and marks detection loaded in one step.
    await until { model.detection.value != nil && !model.runners.isEmpty }
    // Nothing that needs the session acts, and no state is assumed.
    #expect(model.appleSession == nil)
    #expect(model.gptkVersions == .idle)
    // Asked before the Keychain answers, a sign-in opens nothing.
    model.requestSignIn()
    #expect(!model.isSignInRequested)
    #expect(!store.hasAnswered)

    store.letThrough()
    await check.value
    #expect(model.sessionCheck == .done)
    // The listing that followed renewed the session's cookies.
    #expect(model.appleSession != nil)
    #expect(model.accountStatus == "Signed in")
    #expect(model.gptkVersions.value != nil)
}

@Test(waitLimit) @MainActor func aKeychainSlowerThanAMomentIsSaidToBeWaited() async {
    let store = HeldSessionStore(nil)
    let model = model(store, patience: .milliseconds(20))
    #expect(model.accountStatus == nil)
    await until { model.sessionCheck == .waitingForKeychain }
    #expect(model.accountStatus == "Waiting for Keychain access…")
    store.letThrough()
    await model.sessionLoaded()
    #expect(model.sessionCheck == .done)
    #expect(model.accountStatus == "Signed out")
}

@Test @MainActor func aQuickKeychainNeverSaysItWaits() async throws {
    let patience = Duration.milliseconds(50)
    let model = model(MemorySessionStore(PreviewEngine.madeUpSession), patience: patience)
    await model.sessionLoaded()
    #expect(model.sessionCheck == .done)
    // Past the patience, the read that ended first is still what shows.
    try await Task.sleep(for: patience * 3)
    #expect(model.sessionCheck == .done)
    #expect(model.accountStatus == "Signed in")
}

@Test(waitLimit) @MainActor func signedOutShowsOnlyOnceTheKeychainSaysSo() async {
    let store = HeldSessionStore(nil)
    let model = model(store)
    #expect(model.accountStatus == nil)
    // The runners load while the Keychain still holds the read, so the
    // ticked CrossOver is one GPTK's install would ask Apple for.
    let check = Task { await model.refresh() }
    await until { !model.runners.isEmpty }
    model.setSelected(true, Sample.crossOverPreview, in: .gptk)
    #expect(model.applyBlockedReason == AppModel.waitingForKeychain)
    store.letThrough()
    await check.value
    await model.sessionLoaded()
    #expect(model.accountStatus == "Signed out")
    #expect(model.applyBlockedReason == "Sign in with Apple to install GPTK.")
    model.requestSignIn()
    #expect(model.isSignInRequested)
}

@Test @MainActor func aSessionSignedInWhileTheKeychainReadsIsKept() async throws {
    let store = HeldSessionStore(PreviewEngine.madeUpSession)
    let model = model(store)
    await model.signedIn(with: [
        SessionCookie(name: AppleSession.accountCookieName, value: "newer", domain: ".apple.com")
    ])
    store.letThrough()
    await model.sessionLoaded()
    // The sign-in's session, which its listing renewed, not the older one
    // kept in the Keychain.
    let values = try #require(model.appleSession).cookies.map(\.value)
    #expect(values != PreviewEngine.madeUpSession.cookies.map(\.value))
    #expect(model.log.contains { $0.text.hasPrefix("Signed in to Apple Developer") })
}

/// A store whose kept session cannot be read, as a damaged vault's.
private struct UnreadableSessionStore: SessionStore {
    func load() throws -> AppleSession? { throw VaultError.damaged }
    func save(_ session: AppleSession) throws {}
    func delete() throws {}
}

@Test @MainActor func aSessionThatCannotBeReadIsSignedOutWithTheReasonInTheLog() async {
    let model = model(UnreadableSessionStore())
    await model.sessionLoaded()
    #expect(model.accountStatus == "Signed out")
    #expect(
        model.log.map(\.text).contains(
            "Not signed in to Apple Developer: Cuvee's secrets file is damaged and can't be read."))
}
