import Foundation
import Security
import Testing

@testable import CuveeKit

// The secrets vault and the signing key's copy on a real Keychain: CI's
// throwaway runner only, where CUVEE_KEYCHAIN_ROUND_TRIP is set. On a Mac
// someone uses these tests skip, saying so: they would write to that
// user's login keychain. Every item has a made-up service of its own and is
// deleted at the end.

/// Set in CI's Check job, never on a Mac someone uses.
private let roundTripVariable = "CUVEE_KEYCHAIN_ROUND_TRIP"

private let onCI = ProcessInfo.processInfo.environment[roundTripVariable] == "1"

/// What the tests say when they skip.
private let skipped =
    "\(roundTripVariable) is not set: these tests write to the login keychain, which only CI's runner may"

/// A made-up service for one test's item.
private func service(_ name: String) -> String { "com.cuvee.test.\(UUID().uuidString).\(name)" }

/// Deletes every item filed under `service`.
private func forget(_ service: String) {
    SecItemDelete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service] as CFDictionary)
}

@Test(.enabled(if: onCI, Comment(rawValue: skipped)), .timeLimit(.minutes(1)))
func theVaultKeepsAndReadsBackItsSecretsOnARealKeychain() throws {
    let services = (key: service("secrets"), legacy: service("session"))
    let folder = scratchFolder().appending(path: "Secrets", directoryHint: .isDirectory)
    defer {
        forget(services.key)
        forget(services.legacy)
        try? FileManager.default.removeItem(at: folder.deletingLastPathComponent())
    }
    func vault() -> SecretsVault {
        SecretsVault(folder: folder, kind: .release, keychain: .system, services: services)
    }
    let old = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: "made-up-old", domain: ".apple.com")],
        signedInAt: Date(timeIntervalSince1970: 1_000))
    try KeychainSessionStore(service: services.legacy).save(old)
    #expect(try vault().session() == old)
    #expect(try KeychainSessionStore(service: services.legacy).load() == nil)
    let signedIn = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: "made-up-new", domain: ".apple.com")],
        signedInAt: Date(timeIntervalSince1970: 2_000))
    try vault().saveSession(signedIn)
    try vault().saveSigningKey(Data("made-up-signing-key".utf8))
    #expect(try vault().session() == signedIn)
    #expect(try vault().signingKey() == Data("made-up-signing-key".utf8))
    let reading = vault()
    _ = try reading.session()
    try reading.deleteSession()
    #expect(try vault().session() == nil)
}

@Test(.enabled(if: onCI, Comment(rawValue: skipped)), .timeLimit(.minutes(1)))
func theSigningKeysCopyKeepsItsFingerprintOnARealKeychain() throws {
    let copy = KeychainSigningKeyStore(service: service("signing-key"))
    defer { forget(copy.service) }
    let key = Data("made-up-signing-key".utf8)
    #expect(try copy.fingerprint() == nil)
    try copy.save(key: key)
    #expect(try copy.fingerprint() == KeychainSigningKeyStore.fingerprint(of: key))
    #expect(try copy.load() == key)
    try copy.save(key: Data("made-up-other".utf8))
    #expect(try copy.fingerprint() == KeychainSigningKeyStore.fingerprint(of: Data("made-up-other".utf8)))
}

/// The release tells whether the copy is current from the item's attributes
/// alone, on every read of its key; that must never ask the user. An item
/// whose access list trusts only another program stands for a copy written
/// by an earlier build: reading its data would ask, reading its attributes
/// must not. A dialog on the runner would hang the test until its time
/// limit and fail it.
@Test(.enabled(if: onCI, Comment(rawValue: skipped)), .timeLimit(.minutes(1)))
func anItemsAttributesAreReadWithoutAskingTheUser() throws {
    let probe = service("probe")
    defer { forget(probe) }
    let security = Process()
    security.executableURL = URL(filePath: "/usr/bin/security")
    security.arguments = [
        "add-generic-password", "-s", probe, "-a", "signing-root", "-w", "made-up", "-T", "/usr/bin/true",
    ]
    try security.run()
    security.waitUntilExit()
    #expect(security.terminationStatus == 0)
    let copy = KeychainSigningKeyStore(service: probe, account: "signing-root")
    #expect(try copy.fingerprint() == Data())
}

@Test(.enabled(if: onCI, Comment(rawValue: skipped)), .timeLimit(.minutes(1)))
func theSessionStoreKeepsChangesAndDeletesOnARealKeychain() throws {
    let store = KeychainSessionStore(service: service("session"))
    defer { forget(store.service) }
    let signedIn = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: "made-up", domain: ".apple.com")],
        signedInAt: Date(timeIntervalSince1970: 1_000))
    #expect(try store.load() == nil)
    try store.save(signedIn)
    #expect(try store.load() == signedIn)
    let changed = AppleSession(cookies: [], signedInAt: .distantFuture)
    try store.save(changed)
    #expect(try store.load() == changed)
    try store.delete()
    #expect(try store.load() == nil)
    #expect(throws: Never.self) { try store.delete() }
}
