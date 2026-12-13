import Foundation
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

    init(_ session: AppleSession?, limit: Duration = .seconds(2)) {
        self.session = session
        self.limit = limit
    }

    /// True when the read ran on the main thread; nil before it started.
    var wasReadOnMain: Bool? { lock.withLock { readOnMain } }
    /// True once the read has given its answer.
    var hasAnswered: Bool { lock.withLock { answered } }

    func letThrough() { gate.signal() }

    func load() throws -> AppleSession? {
        let onMain = Thread.isMainThread
        lock.withLock { readOnMain = onMain }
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

@MainActor
private func eventually(within limit: Duration = .seconds(5), _ condition: () -> Bool) async -> Bool {
    let end = ContinuousClock.now + limit
    while !condition() {
        if ContinuousClock.now > end { return false }
        try? await Task.sleep(for: .milliseconds(5))
    }
    return true
}

@Test @MainActor func theWindowIsUsableWhileTheKeychainHoldsTheSession() async throws {
    let store = HeldSessionStore(PreviewEngine.madeUpSession)
    let model = model(store)
    // Made without waiting for the read, which runs off the main thread.
    #expect(!store.hasAnswered)
    #expect(model.sessionCheck == .checking)
    #expect(await eventually { store.wasReadOnMain != nil })
    #expect(store.wasReadOnMain == false)

    let check = Task { await model.refresh() }
    #expect(await eventually { model.detection.value != nil && !model.runners.isEmpty })
    // Nothing that needs the session acts, and no state is assumed.
    #expect(model.appleSession == nil)
    #expect(model.gptkVersions == .idle)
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

@Test @MainActor func aKeychainSlowerThanAMomentIsSaidToBeWaited() async {
    let store = HeldSessionStore(nil)
    let model = model(store, patience: .milliseconds(20))
    #expect(model.accountStatus == nil)
    #expect(await eventually { model.sessionCheck == .waitingForKeychain })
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

@Test @MainActor func signedOutShowsOnlyOnceTheKeychainSaysSo() async {
    let store = HeldSessionStore(nil)
    let model = model(store)
    #expect(model.accountStatus == nil)
    // The runners load while the Keychain still holds the read, so the
    // ticked CrossOver is one GPTK's install would ask Apple for.
    let check = Task { await model.refresh() }
    #expect(await eventually { !model.runners.isEmpty })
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
