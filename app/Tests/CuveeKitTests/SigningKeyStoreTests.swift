import CuveeBackend
import Foundation
import Security
import Synchronization
import Testing

@testable import CuveeKit

// The Keychain store of the signing key, over a fake Keychain: no test
// touches the real one.

/// Answers the store's Keychain calls with set statuses and records each
/// call with its attributes, as text.
private final class FakeKeychain: Sendable {
    struct Answers {
        var find: (OSStatus, Data?) = (errSecItemNotFound, nil)
        var update: OSStatus = errSecItemNotFound
        var add: OSStatus = errSecSuccess
    }

    private let answers: Mutex<Answers>
    private let asked = Mutex<[(call: String, attributes: [String: String])]>([])

    init(_ answers: Answers = Answers()) {
        self.answers = Mutex(answers)
    }

    var calls: [(call: String, attributes: [String: String])] { asked.withLock { $0 } }

    var keychain: KeychainCalls {
        KeychainCalls(
            find: { query in
                self.record("find", query)
                return self.answers.withLock { $0.find }
            },
            update: { query, changes in
                self.record("update", query.merging(changes) { old, _ in old })
                return self.answers.withLock { $0.update }
            },
            add: { attributes in
                self.record("add", attributes)
                return self.answers.withLock { $0.add }
            })
    }

    private func record(_ call: String, _ attributes: [String: Any]) {
        let text = Dictionary(uniqueKeysWithValues: attributes.map { ($0.key, "\($0.value)") })
        asked.withLock { $0.append((call, text)) }
    }
}

private let key = Data("made-up-key".utf8)
private let fingerprint = KeychainSigningKeyStore.fingerprint(of: key)

private func store(_ keychain: FakeKeychain) -> KeychainSigningKeyStore {
    KeychainSigningKeyStore(service: "test.service", account: "test.account", keychain: keychain.keychain)
}

/// The attributes every call names the item by.
private let item: [String: String] = [
    kSecClass as String: "\(kSecClassGenericPassword)",
    kSecAttrService as String: "test.service",
    kSecAttrAccount as String: "test.account",
    kSecAttrSynchronizable as String: "false",
]

@Test func noKeyYetLoadsAsNone() throws {
    let keychain = FakeKeychain()
    #expect(try store(keychain).load() == nil)
    #expect(
        keychain.calls.map(\.attributes) == [
            item.merging([
                kSecReturnData as String: "true", kSecMatchLimit as String: "\(kSecMatchLimitOne)",
            ]) { old, _ in old }
        ])
}

@Test func aKeptKeyLoadsAsKept() throws {
    let keychain = FakeKeychain(.init(find: (errSecSuccess, key)))
    #expect(try store(keychain).load() == key)
}

@Test(arguments: [
    (errSecAuthFailed, Data?.none),
    (errSecAuthFailed, key),
    (errSecSuccess, nil),
])
func aKeychainThatCannotGiveTheKeyFailsWithItsOwnWords(_ status: OSStatus, _ data: Data?) {
    let keychain = FakeKeychain(.init(find: (status, data)))
    #expect(throws: KeychainSigningKeyStore.failure(status)) { try store(keychain).load() }
}

@Test func aKeptKeyIsReplacedInPlace() throws {
    let keychain = FakeKeychain(.init(update: errSecSuccess))
    try store(keychain).save(key: key)
    #expect(keychain.calls.map(\.call) == ["update"])
    #expect(
        keychain.calls.first?.attributes
            == item.merging([kSecValueData as String: "\(key)", kSecAttrGeneric as String: "\(fingerprint)"]) {
                old, _ in old
            })
}

@Test func aFirstKeyIsAddedForThisMacOnly() throws {
    let keychain = FakeKeychain()
    try store(keychain).save(key: key)
    #expect(keychain.calls.map(\.call) == ["update", "add"])
    #expect(
        keychain.calls.last?.attributes
            == item.merging([
                kSecValueData as String: "\(key)",
                kSecAttrGeneric as String: "\(fingerprint)",
                kSecAttrLabel as String: "test.service",
                kSecAttrAccessible as String: "\(kSecAttrAccessibleWhenUnlockedThisDeviceOnly)",
            ]) { old, _ in old })
}

@Test func aKeychainThatRefusesTheUpdateIsNotAskedToAdd() {
    let keychain = FakeKeychain(.init(update: errSecAuthFailed))
    #expect(throws: KeychainSigningKeyStore.failure(errSecAuthFailed)) { try store(keychain).save(key: key) }
    #expect(keychain.calls.map(\.call) == ["update"])
}

@Test func aKeychainThatRefusesTheAddFailsWithItsOwnWords() {
    let keychain = FakeKeychain(.init(add: errSecDuplicateItem))
    #expect(throws: KeychainSigningKeyStore.failure(errSecDuplicateItem)) { try store(keychain).save(key: key) }
}

@Test func theSigningKeyIsFiledApartFromTheAppleSession() {
    let store = KeychainSigningKeyStore()
    #expect(store.service == AppIdentity.signingKeyService)
    #expect(store.service != AppIdentity.keychainService)
}
