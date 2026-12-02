import CuveeBackend
import Foundation
import Security

/// Keeps the private key of Cuvee's signing chain in the user's Keychain,
/// as one generic password item of this Mac only. The engine makes the key
/// the first time it signs and loads it every time after; it never reaches
/// a plain file, a log or an error message.
final class KeychainSigningKeyStore: KeyStore {
    /// Keychain service the item is filed under.
    let service: String
    /// Keychain account of the item; one key per Mac user.
    let account: String
    private let keychain: KeychainCalls

    init(
        service: String = AppIdentity.signingKeyService, account: String = "signing-root",
        keychain: KeychainCalls = .system
    ) {
        self.service = service
        self.account = account
        self.keychain = keychain
    }

    /// The item's attributes. `kSecAttrSynchronizable` false keeps it out
    /// of iCloud Keychain: the chain is trusted per Mac, so a key copied to
    /// another Mac would sign there for a root it never trusted.
    var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrSynchronizable as String: false,
        ]
    }

    func load() throws -> Data? {
        var search = query
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let (status, data) = keychain.find(search)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data else { throw Self.failure(status) }
        return data
    }

    func save(key: Data) throws {
        let update = keychain.update(query, key)
        if update == errSecSuccess { return }
        guard update == errSecItemNotFound else { throw Self.failure(update) }
        var add = query
        add[kSecValueData as String] = key
        add[kSecAttrLabel as String] = service
        add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = keychain.add(add)
        guard status == errSecSuccess else { throw Self.failure(status) }
    }

    /// The Keychain's own words for a status; never the key.
    static func failure(_ status: OSStatus) -> KeyStoreError {
        let message = SecCopyErrorMessageString(status, nil) as String? ?? "unknown error"
        return .Failed(message: "Keychain: \(message) (\(status))")
    }
}

/// The three Keychain calls the store makes. Tests hand in their own, so no
/// test touches the real Keychain.
struct KeychainCalls: Sendable {
    /// The status of a search, and the item's data when it was found.
    var find: @Sendable ([String: Any]) -> (OSStatus, Data?)
    /// Replaces the data of the item a query names.
    var update: @Sendable ([String: Any], Data) -> OSStatus
    /// Adds an item with these attributes.
    var add: @Sendable ([String: Any]) -> OSStatus

    static let system = KeychainCalls(
        find: { query in
            var item: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &item)
            return (status, item as? Data)
        },
        update: { query, data in
            SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        },
        add: { attributes in SecItemAdd(attributes as CFDictionary, nil) })
}
