import CuveeBackend
import Foundation

/// The Apple session in a build's secrets vault.
public struct VaultSessionStore: SessionStore {
    let vault: SecretsVault

    public init(_ vault: SecretsVault) {
        self.vault = vault
    }

    /// The session kept, or nil when none is. A vault that cannot be read
    /// throws its reason, so the window can say why it is signed out; a
    /// sign-in still keeps a new session.
    public func load() throws -> AppleSession? {
        if let session = try vault.session() { return session }
        if let reason = try vault.status.error { throw reason }
        return nil
    }

    public func save(_ session: AppleSession) throws { try vault.saveSession(session) }
    public func delete() throws { try vault.deleteSession() }
}

extension SecretsVault {
    /// The key store a build of this vault's kind signs with: the release
    /// keeps its key in the vault, a development build reads the release's
    /// copy (``SharedSigningKeyStore``), in the vault's Keychain.
    /// `chainKept` tells whether a chain is kept on this Mac.
    func signingKeyStore(chainKept: @escaping @Sendable () -> Bool) -> any KeyStore {
        let copy = KeychainSigningKeyStore(keychain: keychain)
        return switch kind {
        case .release: VaultSigningKeyStore(vault: self, copy: copy)
        case .development: SharedSigningKeyStore(copy: copy, chainKept: chainKept)
        }
    }
}

/// The release's signing key: kept in its secrets vault, with a copy in the
/// Keychain for development builds (``KeychainSigningKeyStore``).
///
/// A vault without a key takes the copy when there is one: the first time
/// after the key moved into the vault, or after the vault's file was
/// damaged while the Keychain kept the copy. With neither, the engine makes
/// a new chain, as on a first run, and moves every bottle that trusted the
/// earlier one to it.
final class VaultSigningKeyStore: KeyStore {
    private let vault: SecretsVault
    private let copy: KeychainSigningKeyStore

    init(vault: SecretsVault, copy: KeychainSigningKeyStore) {
        self.vault = vault
        self.copy = copy
    }

    func load() throws -> Data? {
        do {
            if let key = try vault.signingKey() {
                share(key)
                return key
            }
            guard let key = try copy.load() else { return nil }
            try vault.saveSigningKey(key)
            return key
        } catch let error as VaultError {
            throw Self.failure(error)
        }
    }

    func save(key: Data) throws {
        do {
            try vault.saveSigningKey(key)
        } catch let error as VaultError {
            throw Self.failure(error)
        }
        share(key)
    }

    /// Writes the copy when it is missing or holds another key, telling so
    /// from its attributes alone, which the Keychain gives without asking.
    /// A copy that cannot be written is tried again at the next read: the
    /// release signs with the vault's key whatever the copy holds.
    private func share(_ key: Data) {
        guard (try? copy.fingerprint()) != KeychainSigningKeyStore.fingerprint(of: key) else { return }
        try? copy.save(key: key)
    }

    static func failure(_ error: VaultError) -> KeyStoreError {
        .Failed(message: error.localizedDescription)
    }
}

/// A development build's signing key: the release's, read from the copy the
/// release keeps in the Keychain, never from the release's vault, which
/// holds the user's Apple session. It is read every time, so a build never
/// signs with a key the release has replaced since.
final class SharedSigningKeyStore: KeyStore {
    private let copy: KeychainSigningKeyStore
    private let chainKept: @Sendable () -> Bool

    /// `chainKept` tells whether a signing chain is kept on this Mac; while
    /// one is, this build makes none of its own.
    init(copy: KeychainSigningKeyStore, chainKept: @escaping @Sendable () -> Bool) {
        self.copy = copy
        self.chainKept = chainKept
    }

    func load() throws -> Data? {
        if let key = try copy.load() { return key }
        guard !chainKept() else { throw VaultSigningKeyStore.failure(.sharedKeyMissing) }
        return nil
    }

    func save(key: Data) throws {
        try copy.save(key: key)
    }
}
