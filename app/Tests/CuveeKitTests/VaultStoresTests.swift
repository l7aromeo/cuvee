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

    func vault() -> SecretsVault {
        SecretsVault(folder: folder, kind: .release, keychain: keychain.keychain)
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
