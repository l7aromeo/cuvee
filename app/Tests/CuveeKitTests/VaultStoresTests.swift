import CuveeBackend
import Foundation
import Security
import Testing

@testable import CuveeKit

// The stores on the secrets vault: the release's signing key with the copy
// it keeps for development builds, and a development build's signing key.
// Over a Keychain in memory, in a scratch folder; keys are made up.

private let copyService = AppIdentity.signingKeyService
private let key = Data("made-up-signing-key".utf8)
private let otherKey = Data("made-up-other-key".utf8)

private final class Setup {
    let folder = scratchFolder().appending(path: "Secrets", directoryHint: .isDirectory)
    let keychain = ItemKeychain()

    deinit { try? FileManager.default.removeItem(at: folder.deletingLastPathComponent()) }

    func vault(_ kind: BuildKind = .release) -> SecretsVault {
        SecretsVault(folder: folder, kind: kind, keychain: keychain.keychain)
    }

    var copy: KeychainSigningKeyStore { KeychainSigningKeyStore(keychain: keychain.keychain) }

    func release() -> VaultSigningKeyStore { VaultSigningKeyStore(vault: vault(), copy: copy) }

    func development(chainKept: Bool) -> SharedSigningKeyStore {
        SharedSigningKeyStore(copy: copy, chainKept: { chainKept })
    }

    /// Keeps `key` as the copy, with its fingerprint.
    func keepCopy(_ key: Data) {
        keychain.put(key, service: copyService, generic: KeychainSigningKeyStore.fingerprint(of: key))
    }

    var copyCalls: [ItemKeychain.Call] { keychain.calls(on: copyService) }
}

@Test func aReleaseWithItsKeyOnlyLooksAtTheCopysAttributes() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    setup.keepCopy(key)
    #expect(try setup.release().load() == key)
    #expect(setup.copyCalls == [.attributes])
}

@Test func aReleaseWithItsKeyWritesAMissingCopy() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    #expect(try setup.release().load() == key)
    #expect(setup.keychain.items[copyService]?.data == key)
    #expect(setup.keychain.items[copyService]?.generic == KeychainSigningKeyStore.fingerprint(of: key))
    #expect(!setup.copyCalls.contains(.find))
}

@Test func aReleaseWithItsKeyReplacesACopyOfAnotherKey() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    setup.keepCopy(otherKey)
    #expect(try setup.release().load() == key)
    #expect(setup.keychain.items[copyService]?.data == key)
    #expect(!setup.copyCalls.contains(.find))
}

@Test func aCopyThatCannotBeWrittenLeavesTheReleaseSigning() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    setup.keychain.answer(.add, on: copyService, with: errSecAuthFailed)
    #expect(try setup.release().load() == key)
    setup.keychain.answer(.add, on: copyService, with: nil)
    #expect(try setup.release().load() == key)
    #expect(setup.keychain.items[copyService]?.data == key)
}

@Test func aReleaseWithoutAKeyTakesTheCopyOnce() throws {
    let setup = Setup()
    setup.keepCopy(key)
    #expect(try setup.release().load() == key)
    #expect(try setup.vault().signingKey() == key)
    #expect(try setup.release().load() == key)
    #expect(setup.copyCalls.filter { $0 == .find }.count == 1)
}

@Test func aDamagedVaultGetsItsKeyBackFromTheCopy() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    setup.keepCopy(key)
    let file = setup.folder.appending(path: "release.vault")
    var bytes = try Data(contentsOf: file)
    bytes[bytes.count - 1] ^= 1
    try bytes.write(to: file)
    #expect(try setup.release().load() == key)
    #expect(try setup.vault().status == .opened)
    #expect(try setup.vault().signingKey() == key)
}

@Test func withNeitherVaultKeyNorCopyTheEngineMakesAChain() throws {
    let setup = Setup()
    #expect(try setup.release().load() == nil)
}

@Test func aKeychainResetLeavesNoKeySoTheEngineMakesANewChain() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    setup.keychain.remove(service: AppIdentity.vaultKeyService(for: .release))
    #expect(try setup.release().load() == nil)
}

@Test func aNewKeyIsKeptInTheVaultAndCopied() throws {
    let setup = Setup()
    let release = setup.release()
    #expect(try release.load() == nil)
    try release.save(key: key)
    #expect(try setup.vault().signingKey() == key)
    #expect(setup.keychain.items[copyService]?.data == key)
}

@Test func aNewKeyIsRefusedWhenAnotherProcessKeptOneMeanwhile() throws {
    let setup = Setup()
    let release = setup.release()
    #expect(try release.load() == nil)
    try setup.vault().saveSigningKey(otherKey)
    #expect(throws: VaultSigningKeyStore.failure(.signingKeyChanged)) { try release.save(key: key) }
    #expect(try setup.vault().signingKey() == otherKey)
}

@Test func aVaultFromANewerCuveeStopsSigning() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    let file = setup.folder.appending(path: "release.vault")
    var bytes = try Data(contentsOf: file)
    bytes[8] = VaultFormat.version + 1
    try bytes.write(to: file)
    #expect(throws: VaultSigningKeyStore.failure(.newer(version: VaultFormat.version + 1))) {
        try setup.release().load()
    }
}

@Test func aDevelopmentBuildSignsWithTheCopy() throws {
    let setup = Setup()
    setup.keepCopy(key)
    #expect(try setup.development(chainKept: true).load() == key)
    #expect(setup.keychain.calls.allSatisfy { $0.1 == copyService })
}

@Test func aDevelopmentBuildMakesNoChainWhileTheReleasesIsKept() {
    let setup = Setup()
    #expect(throws: VaultSigningKeyStore.failure(.sharedKeyMissing)) {
        try setup.development(chainKept: true).load()
    }
}

@Test func aDevelopmentBuildOnAMacWithoutAChainMakesOneAndSharesIt() throws {
    let setup = Setup()
    let development = setup.development(chainKept: false)
    #expect(try development.load() == nil)
    try development.save(key: key)
    #expect(setup.keychain.items[copyService]?.data == key)
    #expect(setup.keychain.items[copyService]?.generic == KeychainSigningKeyStore.fingerprint(of: key))
}

@Test func aSessionGoesThroughTheVault() throws {
    let setup = Setup()
    let store = VaultSessionStore(setup.vault())
    let session = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: "made-up", domain: ".apple.com")], signedInAt: .now)
    #expect(try store.load() == nil)
    try store.save(session)
    #expect(try VaultSessionStore(setup.vault()).load() == session)
    try store.delete()
    #expect(try VaultSessionStore(setup.vault()).load() == nil)
}

// MARK: - A vault that cannot be read, as the session store tells it

private let madeUpSession = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "made-up", domain: ".apple.com")],
    signedInAt: Date(timeIntervalSince1970: 1_000))

/// Changes the byte at `index` of the release's vault file, or its last
/// byte when nil.
private func spoil(_ setup: Setup, at index: Int? = nil, to value: UInt8? = nil) throws {
    let file = setup.folder.appending(path: "release.vault")
    var bytes = try Data(contentsOf: file)
    let at = index ?? bytes.count - 1
    bytes[at] = value ?? bytes[at] ^ 1
    try bytes.write(to: file)
}

@Test func aSessionInAVaultWhoseKeyIsLostSaysWhy() throws {
    let setup = Setup()
    try setup.vault().saveSession(madeUpSession)
    setup.keychain.remove(service: AppIdentity.vaultKeyService(for: .release))
    #expect(throws: VaultError.keyLost) { try VaultSessionStore(setup.vault()).load() }
}

@Test func aSessionInADamagedVaultSaysWhy() throws {
    let setup = Setup()
    try setup.vault().saveSession(madeUpSession)
    try spoil(setup)
    #expect(throws: VaultError.damaged) { try VaultSessionStore(setup.vault()).load() }
}

@Test func aSessionInAVaultFromANewerCuveeSaysWhy() throws {
    let setup = Setup()
    try setup.vault().saveSession(madeUpSession)
    try spoil(setup, at: VaultFormat.magic.count, to: VaultFormat.version + 1)
    #expect(throws: VaultError.newer(version: VaultFormat.version + 1)) {
        try VaultSessionStore(setup.vault()).load()
    }
}

@Test func aSignInAfterAnUnreadableVaultIsKept() throws {
    let setup = Setup()
    try setup.vault().saveSession(madeUpSession)
    try spoil(setup)
    let store = VaultSessionStore(setup.vault())
    _ = try? store.load()
    let later = AppleSession(cookies: madeUpSession.cookies, signedInAt: Date(timeIntervalSince1970: 2_000))
    try store.save(later)
    #expect(try VaultSessionStore(setup.vault()).load() == later)
}

// MARK: - The key store each build signs with

@Test func aReleaseSignsWithTheKeyInItsVault() throws {
    let setup = Setup()
    try setup.vault().saveSigningKey(key)
    setup.keepCopy(otherKey)
    #expect(try setup.vault().signingKeyStore(chainKept: { true }).load() == key)
}

@Test func aDevelopmentBuildSignsWithTheReleasesCopy() throws {
    let setup = Setup()
    try setup.vault(.development).saveSigningKey(otherKey)
    setup.keepCopy(key)
    #expect(try setup.vault(.development).signingKeyStore(chainKept: { false }).load() == key)
}

@Test func aDevelopmentBuildsKeyStoreAsksWhetherAChainIsKept() {
    let setup = Setup()
    #expect(throws: VaultSigningKeyStore.failure(.sharedKeyMissing)) {
        try setup.vault(.development).signingKeyStore(chainKept: { true }).load()
    }
}

// MARK: - The engine and its key store

/// A made-up root certificate, its own and no vendor's: what a kept chain
/// leaves in the keep folder, read without its key.
private let madeUpRoot = Data(
    base64Encoded: """
        MIIBazCCARKgAwIBAgIUf7jAiudeE5MheYynzpsie0dJnR0wCgYIKoZIzj0EAwIwHDEaMBgGA1UEAwwRTWFkZS11cCB0ZXN0IHJv\
        b3QwHhcNMjYxMjEzMTYzNjM3WhcNMjYxMjE0MTYzNjM3WjAcMRowGAYDVQQDDBFNYWRlLXVwIHRlc3Qgcm9vdDBZMBMGByqGSM49\
        AgEGCCqGSM49AwEHA0IABDIKp32LDG7WQ21dSlQz8ej8r5Jxr5iCoe/wPZIZZtx623IwM6mR8pdIg/SF5VJrrBcZqtrSD1BhjFwh\
        f4jiOOejMjAwMB0GA1UdDgQWBBSHpRrGc1KsANt2mdarMBE6Xx0eATAPBgNVHRMBAf8EBTADAQH/MAoGCCqGSM49BAMCA0cAMEQC\
        IFymFKncipJcG9/A/ocE7BdAnftj+0sNIEVpONa6BM9PAiAm5rR93MJWnkD2sEbYHiQ6+lYYVnEdjYFgcXILFopX8A==
        """)!

@Test func aDevelopmentEngineTellsItsKeyStoreWhetherAChainIsKept() throws {
    let setup = Setup()
    let world = try MadeUpWorld()
    var made: (any KeyStore)?
    let engine = BackendEngine(vault: setup.vault(.development)) { store in
        made = store
        return CuveeEngine.inFolders(
            home: BackendEngine.path(of: world.home), applications: [BackendEngine.path(of: world.applications)],
            keyStore: store, macosMajor: world.macOSMajor)
    }
    let store = try #require(made)
    try withExtendedLifetime(engine) {
        #expect(try store.load() == nil)
        let signing = world.home.appending(path: "Library/Application Support/Cuvee/Signing")
        try FileManager.default.createDirectory(at: signing, withIntermediateDirectories: true)
        try madeUpRoot.write(to: signing.appending(path: "root.cer"))
        #expect(throws: VaultSigningKeyStore.failure(.sharedKeyMissing)) { try store.load() }
    }
}

private struct MadeUpRefusal: LocalizedError {
    var errorDescription: String? { "made-up refusal" }
}

@Test func anEngineThatCannotStartThrowsItsReasonOnEveryCall() async throws {
    let setup = Setup()
    let engine = BackendEngine(vault: setup.vault()) { _ in throw MadeUpRefusal() }
    await #expect(throws: CuveeKit.EngineError.failed("made-up refusal")) { try await engine.listRunners() }
}

@Test func anEngineThatCannotStartEndsNoProcess() async {
    let setup = Setup()
    let engine = BackendEngine(vault: setup.vault()) { _ in throw MadeUpRefusal() }
    let runner = URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory)
    let handler = CuveeKit.LeftHandler(pid: 2, name: "crashpad_handler.exe", game: "Game.exe")
    #expect(await engine.forceQuitLeftovers([1]) == [ForceQuitResult(pid: 1, .failed(cannotForceQuit))])
    #expect(
        await engine.forceQuitHandlers(runner: runner, [handler]) == [
            ForceQuitResult(pid: 2, .failed(cannotForceQuit))
        ])
}
