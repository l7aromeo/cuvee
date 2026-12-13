import CryptoKit
import CuveeBackend
import Foundation
import Security

/// The private key of Cuvee's signing chain as one generic password item of
/// this Mac only: the copy development builds sign with. The release keeps
/// its key in its secrets vault and writes this copy (``VaultSigningKeyStore``);
/// a development build reads it (``SharedSigningKeyStore``) and never opens
/// the release's vault. The key never reaches a plain file, a log or an
/// error message.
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

    /// Saves `key` with its fingerprint, so the release can tell this copy
    /// is current from the item's attributes, which the Keychain gives
    /// without asking the user.
    func save(key: Data) throws {
        let fingerprint = Self.fingerprint(of: key)
        let update = keychain.update(
            query, [kSecValueData as String: key, kSecAttrGeneric as String: fingerprint])
        if update == errSecSuccess { return }
        guard update == errSecItemNotFound else { throw Self.failure(update) }
        var add = query
        add[kSecValueData as String] = key
        add[kSecAttrGeneric as String] = fingerprint
        add[kSecAttrLabel as String] = service
        add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = keychain.add(add)
        guard status == errSecSuccess else { throw Self.failure(status) }
    }

    /// The fingerprint the item carries, read from its attributes alone, or
    /// nil when there is no item. An item without one reads as an empty
    /// fingerprint, which matches no key.
    func fingerprint() throws -> Data? {
        var search = query
        search[kSecReturnAttributes as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let (status, attributes) = keychain.attributes(search)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let attributes else { throw Self.failure(status) }
        return attributes[kSecAttrGeneric as String] as? Data ?? Data()
    }

    /// Put before the key when it is hashed, so the fingerprint is of no
    /// use as a hash of the key anywhere else.
    static let fingerprintDomain = Data("Cuvee signing key copy, fingerprint 1".utf8)

    /// A SHA-256 of `key`: tells whether a copy holds the same key without
    /// reading the copy. The key is a full-size private key, so its hash
    /// tells nothing of it.
    static func fingerprint(of key: Data) -> Data {
        Data(SHA256.hash(data: fingerprintDomain + key))
    }

    /// The Keychain's own words for a status; never the key.
    static func failure(_ status: OSStatus) -> KeyStoreError {
        .Failed(message: keychainWords(status))
    }
}

/// The Keychain's own words for `status`, with the status: what an error
/// about an item says, never what the item holds.
func keychainWords(_ status: OSStatus) -> String {
    let message = SecCopyErrorMessageString(status, nil) as String? ?? "unknown error"
    return "Keychain: \(message) (\(status))"
}

/// The Keychain calls the stores and the vault make. Tests hand in their
/// own, so no test touches the real Keychain.
struct KeychainCalls: Sendable {
    /// The status of a search, and the item's data when it was found.
    var find: @Sendable ([String: Any]) -> (OSStatus, Data?)
    /// Changes the attributes of the item a query names.
    var update: @Sendable ([String: Any], [String: Any]) -> OSStatus
    /// Adds an item with these attributes.
    var add: @Sendable ([String: Any]) -> OSStatus
    /// Deletes the item a query names.
    var delete: @Sendable ([String: Any]) -> OSStatus = { _ in errSecUnimplemented }
    /// The status of a search for attributes only, and the attributes when
    /// the item was found. No data is asked for, so the Keychain answers
    /// without asking the user.
    var attributes: @Sendable ([String: Any]) -> (OSStatus, [String: Any]?) = { _ in (errSecUnimplemented, nil) }

    static let system = KeychainCalls(
        find: { query in
            var item: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &item)
            return (status, item as? Data)
        },
        update: { query, changes in
            SecItemUpdate(query as CFDictionary, changes as CFDictionary)
        },
        add: { attributes in SecItemAdd(attributes as CFDictionary, nil) },
        delete: { query in SecItemDelete(query as CFDictionary) },
        attributes: { query in
            var item: CFTypeRef?
            let status = SecItemCopyMatching(query as CFDictionary, &item)
            return (status, item as? [String: Any])
        })
}
