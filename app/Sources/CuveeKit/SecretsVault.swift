import CryptoKit
import Foundation
import Security
import Synchronization

/// What a secrets vault keeps.
struct VaultContents: Codable, Sendable, Equatable {
    /// The Apple Developer session.
    var session: AppleSession?
    /// The private key of Cuvee's signing chain, as PKCS#8 DER.
    var signingKey: Data?
    /// How far carrying over the session item Cuvee kept before the vault
    /// has come; nil when there was none to carry.
    var migration: Migration?

    enum Migration: String, Codable, Sendable {
        /// The vault holds the old item's session; the item is still there.
        case pending
        /// The old item is deleted.
        case done
        /// The old item could not be deleted and is left in the Keychain;
        /// it is not tried again.
        case leftBehind
    }
}

/// Why the vault could not do what was asked. No case holds a secret.
enum VaultError: Error, LocalizedError, Equatable {
    /// The vault file is there but the key that sealed it is not.
    case keyLost
    /// The key is there but the file does not open with it.
    case damaged
    /// The file was written in a format version this build does not know.
    case newer(version: UInt8)
    /// The Keychain refused or failed, with its status.
    case keychain(OSStatus)
    /// The file could not be read or written, with the system's words.
    case file(String)
    /// The file written did not read back as written.
    case notVerified
    /// Another process stored a different signing key since this one read
    /// it.
    case signingKeyChanged
    /// A development build found no copy of the signing key while the
    /// release's chain is kept.
    case sharedKeyMissing

    var errorDescription: String? {
        switch self {
        case .keyLost: "Cuvee's secrets can't be read: the Keychain was reset or its item deleted."
        case .damaged: "Cuvee's secrets file is damaged and can't be read."
        case .newer: "The secrets file was written by a newer Cuvee. Update Cuvee to use it."
        case .keychain(let status): keychainWords(status)
        case .file(let words): "Cuvee's secrets file could not be kept: \(words)"
        case .notVerified: "Cuvee couldn't keep its secrets: the file it wrote did not read back."
        case .signingKeyChanged: "Another Cuvee changed the signing key at the same moment. Try again."
        case .sharedKeyMissing:
            "The signing key belongs to the release Cuvee: open it once so it shares the key again."
        }
    }
}

/// The bytes of a vault file: a magic, a format version, then the contents
/// sealed with AES-GCM under the vault key. The version, the bundle
/// identifier and the build kind are authenticated with it, so a file of
/// another app, of the other build kind or of a version it does not name
/// does not open.
enum VaultFormat {
    /// What every vault file starts with.
    static let magic = Data("CUVEEVLT".utf8)
    /// The format this build writes.
    static let version: UInt8 = 1
    /// The largest file read. A vault holds a session and a key, a few
    /// kilobytes; anything near this is not one.
    static let largest = 1 << 20
    /// Bytes of AES-GCM's nonce and tag in a sealed box's combined form.
    static let nonceSize = 12
    static let tagSize = 16
    /// Bytes before the sealed box: the magic and the version.
    static var headerSize: Int { magic.count + 1 }

    enum Opened: Equatable {
        case contents(VaultContents)
        case newer(UInt8)
        case damaged
    }

    static func seal(_ contents: VaultContents, key: SymmetricKey, kind: BuildKind) throws -> Data {
        let encoder = PropertyListEncoder()
        encoder.outputFormat = .binary
        let plain = try encoder.encode(contents)
        let box = try AES.GCM.seal(plain, using: key, authenticating: associatedData(version: version, kind: kind))
        // A box sealed with the default 12-byte nonce always has a combined
        // form.
        guard let sealed = box.combined else { throw VaultError.notVerified }
        return magic + [version] + sealed
    }

    /// What `data` holds when opened with `key` for a build of `kind`;
    /// never contents it does not prove.
    static func open(_ data: Data, key: SymmetricKey, kind: BuildKind) -> Opened {
        let data = Data(data)
        guard data.count >= headerSize + nonceSize + tagSize, data.count <= largest,
            data.prefix(magic.count) == magic
        else { return .damaged }
        let version = data[magic.count]
        if version > Self.version { return .newer(version) }
        guard version == Self.version,
            let box = try? AES.GCM.SealedBox(combined: data.dropFirst(headerSize)),
            let plain = try? AES.GCM.open(
                box, using: key, authenticating: associatedData(version: version, kind: kind)),
            let contents = try? PropertyListDecoder().decode(VaultContents.self, from: plain)
        else { return .damaged }
        return .contents(contents)
    }

    static func associatedData(version: UInt8, kind: BuildKind) -> Data {
        magic + [version] + Data(AppIdentity.bundleIdentifier.utf8) + [0] + Data(kind.vaultName.utf8)
    }
}

extension BuildKind {
    /// The kind as the vault's associated data names it.
    fileprivate var vaultName: String {
        switch self {
        case .release: "release"
        case .development: "development"
        }
    }
}

/// The Keychain item holding the key that seals a vault: 32 random bytes,
/// of this Mac only.
struct VaultKeyItem: Sendable {
    let service: String
    let account: String
    let keychain: KeychainCalls

    /// Bytes of the key: AES-256.
    static let keyBytes = 32

    private var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecAttrSynchronizable as String: false,
        ]
    }

    /// The key, or nil when there is no item or it does not hold a key.
    /// Every other answer of the Keychain, a refusal included, is thrown and
    /// changes nothing.
    func read() throws -> SymmetricKey? {
        var search = query
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let (status, data) = keychain.find(search)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess else { throw VaultError.keychain(status) }
        guard let data, data.count == Self.keyBytes else { return nil }
        return SymmetricKey(data: data)
    }

    /// The key kept, or a new one kept now. An item that holds no key is
    /// replaced.
    func readOrAdd() throws -> SymmetricKey {
        if let key = try read() { return key }
        let key = SymmetricKey(size: .bits256)
        let data = key.withUnsafeBytes { Data($0) }
        var add = query
        add[kSecValueData as String] = data
        add[kSecAttrLabel as String] = service
        add[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = keychain.add(add)
        if status == errSecSuccess { return key }
        guard status == errSecDuplicateItem else { throw VaultError.keychain(status) }
        // Another process added one since the read, or the item holds no
        // key.
        if let kept = try read() { return kept }
        let update = keychain.update(query, [kSecValueData as String: data])
        guard update == errSecSuccess else { throw VaultError.keychain(update) }
        return key
    }
}

/// The system calls the vault writes its folder through. Tests make one
/// fail, as a full disk or an interrupted wait would; the app uses
/// ``system``.
struct VaultFileCalls: Sendable {
    var open: @Sendable (_ path: String, _ flags: Int32, _ mode: mode_t) -> Int32 = { Darwin.open($0, $1, $2) }
    var write: @Sendable (_ descriptor: Int32, _ bytes: UnsafeRawPointer, _ count: Int) -> Int = {
        Darwin.write($0, $1, $2)
    }
    var fsync: @Sendable (_ descriptor: Int32) -> Int32 = { Darwin.fsync($0) }
    var rename: @Sendable (_ from: String, _ to: String) -> Int32 = { Darwin.rename($0, $1) }
    var flock: @Sendable (_ descriptor: Int32, _ operation: Int32) -> Int32 = systemFlock

    static let system = VaultFileCalls()
}

/// flock(2); inside ``VaultFileCalls`` its name means the property, and
/// `Darwin.flock` the struct.
private func systemFlock(_ descriptor: Int32, _ operation: Int32) -> Int32 {
    flock(descriptor, operation)
}

/// A build's secrets in one file sealed with a key that only the Keychain
/// holds: the Apple session and the signing key. It is opened once, at the
/// first read, and kept in memory until quit, so a launch after an update
/// asks the Keychain once.
///
/// Every write reads the file again, changes one field and renames a new
/// file over it, holding a lock that every Cuvee process takes, so two
/// processes never tear the file or undo each other's other field.
public final class SecretsVault: Sendable {
    let file: URL
    let kind: BuildKind
    private let key: VaultKeyItem
    private let legacy: KeychainSessionStore
    private let now: @Sendable () -> Date
    private let files: VaultFileCalls
    private let state = Mutex<Loaded?>(nil)

    /// How the vault stood when it was last read.
    enum Status: Equatable {
        /// No file: nothing was ever kept.
        case absent
        case opened
        case keyLost
        case damaged
        case newer(UInt8)

        /// The error a read of a secret answers with, nil when it may read.
        var error: VaultError? {
            switch self {
            case .absent, .opened: nil
            case .keyLost: .keyLost
            case .damaged: .damaged
            case .newer(let version): .newer(version: version)
            }
        }
    }

    private struct Loaded {
        var status: Status
        var key: SymmetricKey?
        var contents = VaultContents()
        var stamp: Stamp?
        /// When the session this process last read or kept was signed in.
        var knownSignIn: Date?
        /// The signing key this process last read or kept.
        var knownSigningKey: Data?
    }

    /// The vault of a build of `kind` for this Mac user.
    public convenience init(for kind: BuildKind) {
        self.init(folder: AppIdentity.secretsFolder(), kind: kind, keychain: .system)
    }

    /// The vault of a build of `kind` in `folder`, through `keychain`.
    /// `services`, the vault key's and the old session item's, replace the
    /// app's own for a test on a real Keychain.
    init(
        folder: URL, kind: BuildKind, keychain: KeychainCalls, services: (key: String, legacy: String)? = nil,
        files: VaultFileCalls = .system, now: @escaping @Sendable () -> Date = { .now }
    ) {
        file = folder.appending(path: AppIdentity.vaultFileName(for: kind))
        self.kind = kind
        let services =
            services ?? (key: AppIdentity.vaultKeyService(for: kind), legacy: AppIdentity.keychainService(for: kind))
        key = VaultKeyItem(service: services.key, account: AppIdentity.vaultKeyAccount, keychain: keychain)
        legacy = KeychainSessionStore(service: services.legacy, keychain: keychain)
        self.now = now
        self.files = files
    }

    var folder: URL { file.deletingLastPathComponent() }

    /// The Keychain the vault's key is kept in, where the signing key's
    /// copy is kept too.
    var keychain: KeychainCalls { key.keychain }

    /// The status of the vault, read if it was not yet.
    var status: Status {
        get throws { try state.withLock { try current(&$0).status } }
    }

    // MARK: - The session

    /// The session kept, or nil when none is or the vault cannot be read.
    func session() throws -> AppleSession? {
        try state.withLock { held in
            let loaded = try current(&held)
            if case .newer = loaded.status { return nil }
            let session = loaded.status == .opened ? loaded.contents.session : nil
            held?.knownSignIn = session?.signedInAt
            return session
        }
    }

    /// Keeps `session`, unless the one kept comes from a later sign-in,
    /// which stays. A vault that cannot be read is set aside and a new one
    /// begun; one from a newer Cuvee is never written.
    func saveSession(_ session: AppleSession) throws {
        try write { contents, held in
            if let kept = contents.session, kept.signedInAt > session.signedInAt {
                held.knownSignIn = kept.signedInAt
                return
            }
            contents.session = session
            held.knownSignIn = session.signedInAt
        }
    }

    /// Forgets the session this process knew; a later sign-in kept by
    /// another process stays. A vault with nothing in it is left as it is.
    func deleteSession() throws {
        let opened = try state.withLock { try current(&$0).status == .opened }
        guard opened else { return }
        try write { contents, held in
            guard let kept = contents.session, kept.signedInAt == held.knownSignIn else { return }
            contents.session = nil
            held.knownSignIn = nil
        }
    }

    // MARK: - The signing key

    /// The signing key kept, or nil when none is or the vault cannot be read
    /// for want of its key or because it is damaged. A vault from a newer
    /// Cuvee throws, so no new key is made over it.
    func signingKey() throws -> Data? {
        try state.withLock { held in
            let loaded = try current(&held)
            if case .newer(let version) = loaded.status { throw VaultError.newer(version: version) }
            let key = loaded.status == .opened ? loaded.contents.signingKey : nil
            held?.knownSigningKey = key
            return key
        }
    }

    /// Keeps `key` when the key kept is still the one this process read;
    /// otherwise another process changed it, and this one is refused.
    func saveSigningKey(_ key: Data) throws {
        try write { contents, held in
            guard contents.signingKey == held.knownSigningKey else { throw VaultError.signingKeyChanged }
            contents.signingKey = key
            held.knownSigningKey = key
        }
    }

    // MARK: - Reading

    /// The vault as it is now: read the first time, and read again when
    /// another process replaced the file since.
    private func current(_ held: inout Loaded?) throws -> Loaded {
        if var loaded = held {
            if loaded.status == .opened, let key = loaded.key, stamp() != loaded.stamp {
                try reread(&loaded, key: key)
                held = loaded
            }
            return loaded
        }
        let loaded = try load()
        held = loaded
        return loaded
    }

    private func reread(_ loaded: inout Loaded, key: SymmetricKey) throws {
        let stamp = stamp()
        do {
            let (key, contents) = try onDiskWithKey(key)
            loaded.key = key
            loaded.contents = contents ?? VaultContents()
            loaded.stamp = stamp
        } catch VaultError.newer(let version) {
            loaded.status = .newer(version)
        } catch VaultError.damaged {
            loaded.status = .damaged
        }
    }

    /// Reads the vault the first time: carries over the old session item
    /// when there is no file, else opens the file with the key the Keychain
    /// holds.
    private func load() throws -> Loaded {
        guard let bytes = try readFile() else { return try migrate() }
        let stamp = stamp()
        guard let key = try key.read() else { return Loaded(status: .keyLost) }
        var loaded = Loaded(status: .opened, key: key, stamp: stamp)
        switch VaultFormat.open(bytes, key: key, kind: kind) {
        case .contents(let contents): loaded.contents = contents
        case .newer(let version): return Loaded(status: .newer(version))
        case .damaged: return Loaded(status: .damaged)
        }
        if loaded.contents.migration == .pending { try finishMigration(&loaded) }
        return loaded
    }

    /// Carries the session item Cuvee kept before the vault into a new
    /// vault: read it, keep a key, write and verify the vault, then delete
    /// the item. Each step leaves a state the next launch carries on from,
    /// and the item is never deleted before the vault holding its session
    /// reads back.
    private func migrate() throws -> Loaded {
        guard let old = try carried() else { return Loaded(status: .absent) }
        let key = try key.readOrAdd()
        let contents = VaultContents(session: old, migration: .pending)
        let began = try withFileLock {
            // Another process may have begun the vault since this one found
            // no file; its vault is read, never written over.
            guard try readFile() == nil else { return false }
            try writeFile(contents, key: key)
            try verify(contents)
            return true
        }
        guard began else { return try load() }
        var loaded = Loaded(status: .opened, key: key, contents: contents, stamp: stamp())
        try finishMigration(&loaded)
        return loaded
    }

    /// The session the old item holds. An item that does not decode holds
    /// no session worth carrying: it is left in the Keychain, and the next
    /// sign-in begins the vault.
    private func carried() throws -> AppleSession? {
        do {
            return try legacy.load()
        } catch is DecodingError {
            return nil
        }
    }

    /// Reads the key and the file back and checks they give `contents`; if
    /// they do not, the file goes, and the old item with it stays. Runs
    /// under the lock.
    private func verify(_ contents: VaultContents) throws {
        let kept = try key.read()
        let bytes = try readFile()
        guard let kept, let bytes, VaultFormat.open(bytes, key: kept, kind: kind) == .contents(contents) else {
            try? FileManager.default.removeItem(at: file)
            throw VaultError.notVerified
        }
    }

    /// Deletes the old session item and notes how that went. It is tried
    /// once: an item that stays is left in the Keychain, never in a file.
    private func finishMigration(_ loaded: inout Loaded) throws {
        guard let key = loaded.key else { return }
        let outcome: VaultContents.Migration = (try? legacy.delete()) != nil ? .done : .leftBehind
        try withFileLock {
            var contents = try onDisk(key: key) ?? loaded.contents
            contents.migration = outcome
            try writeFile(contents, key: key)
            loaded.contents = contents
        }
        loaded.stamp = stamp()
    }

    // MARK: - Writing

    /// Changes the vault with `change`, under the lock, on the contents as
    /// they are on disk now.
    private func write(_ change: (inout VaultContents, inout Loaded) throws -> Void) throws {
        try state.withLock { held in
            var loaded = try current(&held)
            try withFileLock {
                switch loaded.status {
                case .newer(let version):
                    throw VaultError.newer(version: version)
                case .keyLost, .damaged:
                    loaded = Loaded(status: .opened, key: try beginAgain())
                case .absent:
                    loaded = Loaded(status: .opened, key: try key.readOrAdd())
                case .opened:
                    break
                }
                guard let held = loaded.key else { throw VaultError.keyLost }
                let (key, disk) = try onDiskWithKey(held)
                loaded.key = key
                var contents = disk ?? VaultContents()
                try change(&contents, &loaded)
                try writeFile(contents, key: key)
                loaded.contents = contents
                loaded.stamp = stamp()
            }
            held = loaded
        }
    }

    /// The key to write with after finding the vault unreadable: the one
    /// the Keychain holds when it opens the file, as when another process
    /// began again first; otherwise the file is set aside and a key kept
    /// for a new vault. Runs under the lock.
    private func beginAgain() throws -> SymmetricKey {
        if let kept = try key.read(), let bytes = try readFile() {
            switch VaultFormat.open(bytes, key: kept, kind: kind) {
            case .contents: return kept
            case .newer(let version): throw VaultError.newer(version: version)
            case .damaged: break
            }
        }
        try setAside()
        return try key.readOrAdd()
    }

    /// The contents on disk now, nil when there is no file. A file that
    /// does not open is not written over.
    private func onDisk(key: SymmetricKey) throws -> VaultContents? {
        guard let bytes = try readFile() else { return nil }
        switch VaultFormat.open(bytes, key: key, kind: kind) {
        case .contents(let contents): return contents
        case .newer(let version): throw VaultError.newer(version: version)
        case .damaged: throw VaultError.damaged
        }
    }

    /// The contents on disk with `key`, or with the key the Keychain holds
    /// now when another process sealed the file with a new one, as after
    /// it began again from a vault it could not read.
    private func onDiskWithKey(_ key: SymmetricKey) throws -> (SymmetricKey, VaultContents?) {
        do {
            return (key, try onDisk(key: key))
        } catch VaultError.damaged {
            guard let fresh = try self.key.read(), !Self.same(fresh, key) else { throw VaultError.damaged }
            return (fresh, try onDisk(key: fresh))
        }
    }

    private static func same(_ a: SymmetricKey, _ b: SymmetricKey) -> Bool {
        a.withUnsafeBytes { a in b.withUnsafeBytes { b in a.elementsEqual(b) } }
    }

    /// Moves a file that cannot be read aside, beside the vault, so a key
    /// that comes back from a backup still opens it.
    private func setAside() throws {
        guard FileManager.default.fileExists(atPath: file.path) else { return }
        let stamp = Self.asideFormat.format(now())
        let aside = folder.appending(
            path: "\(file.lastPathComponent).unreadable-\(stamp)-\(UUID().uuidString.prefix(8))")
        do {
            try FileManager.default.moveItem(at: file, to: aside)
        } catch {
            throw VaultError.file(Self.words(error))
        }
    }

    /// How a set-aside file's name tells when it was set aside.
    private static let asideFormat = Date.ISO8601FormatStyle(timeZone: .gmt).year().month().day()
        .dateTimeSeparator(.standard).time(includingFractionalSeconds: false).timeSeparator(.omitted)

    /// Writes `contents` sealed with `key` through a new file renamed over
    /// the vault, so a reader sees the old file or the new one, never part
    /// of one. Runs under the lock.
    private func writeFile(_ contents: VaultContents, key: SymmetricKey) throws {
        let sealed = try VaultFormat.seal(contents, key: key, kind: kind)
        try ensureFolder()
        removeLeftovers()
        let temporary = folder.appending(path: ".\(file.lastPathComponent).\(UUID().uuidString).tmp")
        let descriptor = files.open(
            temporary.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW, Self.fileMode)
        guard descriptor >= 0 else { throw VaultError.file(Self.systemWords()) }
        let written = sealed.withUnsafeBytes { bytes in
            guard let base = bytes.baseAddress else { return false }
            var offset = 0
            while offset < bytes.count {
                let count = files.write(descriptor, base + offset, bytes.count - offset)
                guard count > 0 else { return false }
                offset += count
            }
            return true
        }
        let synced = written && files.fsync(descriptor) == 0
        let words = Self.systemWords()
        close(descriptor)
        guard synced, files.rename(temporary.path, file.path) == 0 else {
            let failure = synced ? Self.systemWords() : words
            unlink(temporary.path)
            throw VaultError.file(failure)
        }
        syncFolder()
    }

    /// Temporary files of a write that never finished. Run under the lock,
    /// so none is another process's write in progress.
    private func removeLeftovers() {
        let prefix = ".\(file.lastPathComponent)."
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        for name in names where name.hasPrefix(prefix) && name.hasSuffix(".tmp") {
            unlink(folder.appending(path: name).path)
        }
    }

    private func ensureFolder() throws {
        do {
            try FileManager.default.createDirectory(
                at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: Self.folderMode])
            try FileManager.default.setAttributes([.posixPermissions: Self.folderMode], ofItemAtPath: folder.path)
        } catch {
            throw VaultError.file(Self.words(error))
        }
    }

    private func syncFolder() {
        let descriptor = files.open(folder.path, O_RDONLY | O_CLOEXEC, 0)
        guard descriptor >= 0 else { return }
        _ = files.fsync(descriptor)
        close(descriptor)
    }

    /// Runs `body` holding the lock every Cuvee process takes to write this
    /// build's vault. The system lets it go if the process dies.
    private func withFileLock<T>(_ body: () throws -> T) throws -> T {
        try ensureFolder()
        let lock = folder.appending(path: ".\(file.lastPathComponent).lock").path
        let descriptor = files.open(lock, O_RDWR | O_CREAT | O_CLOEXEC | O_NOFOLLOW, Self.fileMode)
        guard descriptor >= 0 else { throw VaultError.file(Self.systemWords()) }
        defer { close(descriptor) }
        while files.flock(descriptor, LOCK_EX) != 0 {
            guard errno == EINTR else { throw VaultError.file(Self.systemWords()) }
        }
        defer { _ = files.flock(descriptor, LOCK_UN) }
        return try body()
    }

    /// The file's bytes, nil when there is none. Reads at most one byte more
    /// than ``VaultFormat/largest``, enough to tell it is too large.
    private func readFile() throws -> Data? {
        let handle: FileHandle
        do {
            handle = try FileHandle(forReadingFrom: file)
        } catch CocoaError.fileReadNoSuchFile, CocoaError.fileNoSuchFile {
            return nil
        } catch {
            throw VaultError.file(Self.words(error))
        }
        defer { try? handle.close() }
        do {
            return try handle.read(upToCount: VaultFormat.largest + 1) ?? Data()
        } catch {
            throw VaultError.file(Self.words(error))
        }
    }

    /// What tells one write of the file from another: its inode, size and
    /// modification date. Nil when there is no file.
    private func stamp() -> Stamp? {
        guard let attributes = try? FileManager.default.attributesOfItem(atPath: file.path) else { return nil }
        return Stamp(
            inode: attributes[.systemFileNumber] as? Int ?? 0, size: attributes[.size] as? Int ?? 0,
            modified: attributes[.modificationDate] as? Date ?? .distantPast)
    }

    struct Stamp: Equatable {
        let inode: Int
        let size: Int
        let modified: Date
    }

    /// The vault file and the lock: readable and writable by this user
    /// only.
    static let fileMode: mode_t = 0o600
    /// The secrets folder: this user only.
    static let folderMode = 0o700

    private static func systemWords() -> String { String(cString: strerror(errno)) }

    private static func words(_ error: any Error) -> String {
        let error = error as NSError
        return (error.userInfo[NSUnderlyingErrorKey] as? NSError)?.localizedDescription ?? error.localizedDescription
    }
}

// The vault's contents are secrets: no description, debug description or
// mirror of them shows a cookie's value or the key.

extension VaultContents: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    var description: String {
        let session = session?.description ?? "none"
        return "VaultContents(session: \(session), signing key: \(signingKey == nil ? "none" : "kept"))"
    }
    var debugDescription: String { description }
    var customMirror: Mirror {
        Mirror(
            self,
            children: [
                "session": session?.description as Any, "signingKey": signingKey == nil ? "none" : "kept",
                "migration": migration as Any,
            ], displayStyle: .struct)
    }
}
