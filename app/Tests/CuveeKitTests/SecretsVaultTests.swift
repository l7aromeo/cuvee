import CryptoKit
import Foundation
import Security
import Synchronization
import Testing

@testable import CuveeKit

// The secrets vault, over a Keychain in memory and in a scratch folder: no
// test touches the real Keychain or the user's folders. Cookies and keys
// are made up.

private let releaseKey = AppIdentity.vaultKeyService(for: .release)
private let legacyService = AppIdentity.keychainService(for: .release)

private func session(_ value: String, at seconds: TimeInterval) -> AppleSession {
    AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: value, domain: ".apple.com")],
        signedInAt: Date(timeIntervalSince1970: seconds))
}

private let first = session("made-up-first", at: 1_000)
private let later = session("made-up-later", at: 2_000)
private let signingKey = Data("made-up-signing-key".utf8)

/// A scratch folder and a Keychain in memory, shared by every vault a test
/// opens on them, as two processes of one Mac share the real ones.
private final class Mac: Sendable {
    let folder = scratchFolder().appending(path: "Secrets", directoryHint: .isDirectory)
    let keychain = ItemKeychain()

    deinit { try? FileManager.default.removeItem(at: folder.deletingLastPathComponent()) }

    func vault(_ kind: BuildKind = .release) -> SecretsVault {
        SecretsVault(folder: folder, kind: kind, keychain: keychain.keychain)
    }

    var file: URL { folder.appending(path: "release.vault") }

    var bytes: Data? { try? Data(contentsOf: file) }

    /// The session item Cuvee kept before the vault.
    func keepLegacy(_ session: AppleSession, kind: BuildKind = .release) throws {
        keychain.put(try JSONEncoder().encode(session), service: AppIdentity.keychainService(for: kind))
    }

    /// The vault key as the Keychain holds it.
    var key: SymmetricKey? { keychain.items[releaseKey].map { SymmetricKey(data: $0.data) } }

    /// The vault's contents as the file and the key give them.
    var contents: VaultContents? {
        guard let bytes, let key else { return nil }
        guard case .contents(let contents) = VaultFormat.open(bytes, key: key, kind: .release) else { return nil }
        return contents
    }

    /// Writes `contents` sealed with a new key kept in the Keychain.
    func write(_ contents: VaultContents) throws {
        let key = SymmetricKey(size: .bits256)
        keychain.put(key.withUnsafeBytes { Data($0) }, service: releaseKey)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try VaultFormat.seal(contents, key: key, kind: .release).write(to: file)
    }

    /// The files in the folder other than the vault and its lock.
    var others: [String] {
        let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
        return names.filter { $0 != "release.vault" && $0 != ".release.vault.lock" }.sorted()
    }
}

// MARK: - First run

@Test func eachBuildKindKeepsItsVaultInTheUsersSecretsFolder() {
    let home = URL(filePath: "/Users/made-up", directoryHint: .isDirectory)
    let folder = AppIdentity.secretsFolder(home: home)
    #expect(folder.path == "/Users/made-up/Library/Application Support/Cuvee/Secrets")
    // Made only: a vault reads nothing until it is first asked.
    #expect(SecretsVault(for: .release).file == AppIdentity.secretsFolder().appending(path: "release.vault"))
    #expect(
        SecretsVault(for: .development).file == AppIdentity.secretsFolder().appending(path: "development.vault"))
}

@Test func aFirstRunKeepsNothingAndAsksForNoKeyUntilSomethingIsSaved() throws {
    let mac = Mac()
    #expect(try mac.vault().session() == nil)
    #expect(try mac.vault().signingKey() == nil)
    #expect(mac.keychain.items.isEmpty)
    #expect(mac.keychain.calls(on: releaseKey).isEmpty)
    #expect(!FileManager.default.fileExists(atPath: mac.folder.path))
}

@Test func aFirstSaveKeepsAKeyOfThisMacOnlyAndAFileOfThisUserOnly() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    let item = try #require(mac.keychain.items[releaseKey])
    #expect(item.data.count == 32)
    #expect(item.attributes[kSecAttrAccount as String] == "vault-key")
    #expect(item.attributes[kSecAttrSynchronizable as String] == "false")
    #expect(
        item.attributes[kSecAttrAccessible as String] == "\(kSecAttrAccessibleWhenUnlockedThisDeviceOnly)")
    let file = try FileManager.default.attributesOfItem(atPath: mac.file.path)
    let folder = try FileManager.default.attributesOfItem(atPath: mac.folder.path)
    #expect(file[.posixPermissions] as? Int == 0o600)
    #expect(folder[.posixPermissions] as? Int == 0o700)
    #expect(try mac.vault().session() == first)
}

@Test func theFileHoldsNoSecretInTheClear() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    try mac.vault().saveSigningKey(signingKey)
    let bytes = try #require(mac.bytes)
    #expect(bytes.prefix(8) == Data("CUVEEVLT".utf8))
    #expect(bytes.range(of: Data("made-up-first".utf8)) == nil)
    #expect(bytes.range(of: signingKey) == nil)
    #expect(bytes.range(of: Data("myacinfo".utf8)) == nil)
}

@Test func aKeyItemOfTheWrongSizeIsReplacedByANewKey() throws {
    let mac = Mac()
    mac.keychain.put(Data("short".utf8), service: releaseKey)
    try mac.vault().saveSession(first)
    #expect(mac.keychain.items[releaseKey]?.data.count == 32)
    #expect(try mac.vault().session() == first)
}

@Test func aKeyItemOfTheWrongSizeThatCannotBeReplacedWritesNothing() throws {
    let mac = Mac()
    mac.keychain.put(Data("short".utf8), service: releaseKey)
    mac.keychain.answer(.update, on: releaseKey, with: errSecAuthFailed)
    #expect(throws: VaultError.keychain(errSecAuthFailed)) { try mac.vault().saveSession(first) }
    #expect(mac.bytes == nil)
}

@Test func onlyItsOwnUnfinishedWritesAreCleanedFromTheFolder() throws {
    let mac = Mac()
    try FileManager.default.createDirectory(at: mac.folder, withIntermediateDirectories: true)
    for name in ["notes.tmp", ".release.vault.notes", ".development.vault.0A1B.tmp"] {
        try Data("kept".utf8).write(to: mac.folder.appending(path: name))
    }
    try mac.vault().saveSession(first)
    #expect(mac.others == [".development.vault.0A1B.tmp", ".release.vault.notes", "notes.tmp"])
}

// MARK: - Carrying over the session item

@Test func theOldSessionItemIsCarriedIntoTheVaultAndDeleted() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    mac.keychain.put(signingKey, service: AppIdentity.signingKeyService)
    #expect(try mac.vault().session() == first)
    #expect(mac.keychain.items[legacyService] == nil)
    #expect(mac.keychain.items[AppIdentity.signingKeyService]?.data == signingKey)
    #expect(mac.contents == VaultContents(session: first, migration: .done))
}

@Test(arguments: [errSecUserCanceled, errSecAuthFailed, errSecInteractionNotAllowed])
func aRefusedReadOfTheOldItemWritesNothingAndTheNextLaunchCarriesItOver(_ status: OSStatus) throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    mac.keychain.answer(.find, on: legacyService, with: status)
    #expect(throws: KeychainSessionStore.KeychainError(status: status)) { try mac.vault().session() }
    #expect(mac.keychain.items[releaseKey] == nil)
    #expect(mac.bytes == nil)
    mac.keychain.answer(.find, on: legacyService, with: nil)
    #expect(try mac.vault().session() == first)
    #expect(mac.keychain.items[legacyService] == nil)
}

@Test func aKeyThatCannotBeKeptWritesNothingAndTheNextLaunchCarriesItOver() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    mac.keychain.answer(.add, on: releaseKey, with: errSecNotAvailable)
    #expect(throws: VaultError.keychain(errSecNotAvailable)) { try mac.vault().session() }
    #expect(mac.bytes == nil)
    #expect(mac.keychain.items[legacyService] != nil)
    mac.keychain.answer(.add, on: releaseKey, with: nil)
    #expect(try mac.vault().session() == first)
}

@Test func aLaunchStoppedAfterTheKeyWasKeptCarriesItOverWithThatKey() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    let kept = Data(repeating: 7, count: 32)
    mac.keychain.put(kept, service: releaseKey)
    #expect(try mac.vault().session() == first)
    #expect(mac.keychain.items[releaseKey]?.data == kept)
    #expect(mac.contents?.session == first)
}

@Test func aWriteStoppedHalfwayLeavesNoVaultAndItsFileIsCleanedUp() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    try FileManager.default.createDirectory(at: mac.folder, withIntermediateDirectories: true)
    let leftover = mac.folder.appending(path: ".release.vault.0A1B.tmp")
    try Data("half a vault".utf8).write(to: leftover)
    #expect(try mac.vault().session() == first)
    #expect(mac.others.isEmpty, "\(mac.others)")
}

@Test func aVaultThatDoesNotReadBackIsRemovedAndTheOldItemStays() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    // The key read back is not the one the file was sealed with.
    mac.keychain.put(Data(repeating: 7, count: 32), service: releaseKey)
    mac.keychain.swapNextFind(of: releaseKey, with: Data(repeating: 7, count: 32))
    mac.keychain.swapNextFind(of: releaseKey, with: Data(repeating: 9, count: 32))
    #expect(throws: VaultError.notVerified) { try mac.vault().session() }
    #expect(mac.bytes == nil)
    #expect(mac.keychain.items[legacyService] != nil)
}

@Test func aLaunchStoppedBeforeTheOldItemWentDeletesItNext() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    try mac.write(VaultContents(session: first, migration: .pending))
    #expect(try mac.vault().session() == first)
    #expect(mac.keychain.items[legacyService] == nil)
    #expect(mac.contents?.migration == .done)
}

@Test func anOldItemThatCannotBeDeletedIsLeftAndNotTriedAgain() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    mac.keychain.answer(.delete, on: legacyService, with: errSecAuthFailed)
    #expect(try mac.vault().session() == first)
    #expect(mac.contents?.migration == .leftBehind)
    #expect(try mac.vault().session() == first)
    #expect(mac.keychain.calls(on: legacyService).filter { $0 == .delete }.count == 1)
}

@Test func anOldItemThatDoesNotDecodeIsNotCarriedAndASignInBeginsTheVault() throws {
    let mac = Mac()
    mac.keychain.put(Data("not a session".utf8), service: legacyService)
    #expect(try mac.vault().session() == nil)
    #expect(mac.bytes == nil)
    try mac.vault().saveSession(first)
    #expect(try mac.vault().session() == first)
}

@Test func aVaultAnotherProcessBeganWhileThisOneCarriedOverIsKept() throws {
    let mac = Mac()
    try mac.keepLegacy(first)
    let other = mac.vault()
    mac.keychain.before(.add, on: releaseKey) { try? other.saveSession(later) }
    #expect(try mac.vault().session() == later)
    #expect(try mac.vault().session() == later)
}

@Test func aVaultIsNeverCarriedOverAgain() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    try mac.keepLegacy(later)
    let before = mac.keychain.calls(on: legacyService)
    #expect(try mac.vault().session() == first)
    #expect(mac.keychain.calls(on: legacyService) == before)
}

// MARK: - A vault that cannot be read

@Test func aVaultWhoseKeyIsGoneReadsAsSignedOutAndASignInBeginsAgain() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    try mac.vault().saveSigningKey(signingKey)
    let before = try #require(mac.bytes)
    mac.keychain.remove(service: releaseKey)
    let vault = mac.vault()
    #expect(try vault.status == .keyLost)
    #expect(try vault.session() == nil)
    #expect(try vault.signingKey() == nil)
    #expect(mac.bytes == before)
    try vault.saveSession(later)
    #expect(try mac.vault().session() == later)
    #expect(try mac.vault().signingKey() == nil)
    let aside = try #require(mac.others.first)
    #expect(aside.hasPrefix("release.vault.unreadable-"), "\(mac.others)")
    #expect(try Data(contentsOf: mac.folder.appending(path: aside)) == before)
}

@Test func aVaultAnotherProcessBeganAgainIsNotSetAside() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    mac.keychain.remove(service: releaseKey)
    let one = mac.vault()
    #expect(try one.status == .keyLost)
    try mac.vault().saveSession(later)
    try one.saveSigningKey(signingKey)
    #expect(try mac.vault().session() == later)
    #expect(try mac.vault().signingKey() == signingKey)
    #expect(mac.others.count == 1, "\(mac.others)")
}

/// Ways a file can be damaged, each made from a good file's bytes.
private let damages: [(String, @Sendable (Data) -> Data)] = [
    ("a byte of the sealed contents", { flip($0, at: $0.count / 2) }),
    ("a byte of the tag", { flip($0, at: $0.count - 1) }),
    ("a byte of the nonce", { flip($0, at: 9) }),
    ("the magic", { flip($0, at: 0) }),
    ("a version before the first", { replace($0, at: 8, with: 0) }),
    ("cut short", { $0.prefix(8 + 1 + 12 + 15) }),
    ("cut to nothing", { _ in Data() }),
    ("grown past the largest", { $0 + Data(count: VaultFormat.largest) }),
]

private func flip(_ data: Data, at index: Int) -> Data {
    var data = data
    data[index] ^= 0x01
    return data
}

private func replace(_ data: Data, at index: Int, with byte: UInt8) -> Data {
    var data = data
    data[index] = byte
    return data
}

@Test(arguments: damages.map(\.0))
func aDamagedVaultIsNeverRead(_ damage: String) throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    try mac.vault().saveSigningKey(signingKey)
    let damaged = try #require(damages.first { $0.0 == damage }).1(try #require(mac.bytes))
    try damaged.write(to: mac.file)
    let vault = mac.vault()
    #expect(try vault.status == .damaged)
    #expect(try vault.session() == nil)
    #expect(try vault.signingKey() == nil)
    #expect(mac.bytes == damaged)
}

@Test func aVaultSealedForAnotherAppIsNotRead() throws {
    let mac = Mac()
    try mac.write(VaultContents(session: first))
    let key = try #require(mac.key)
    let other = Data("CUVEEVLT".utf8) + [1] + Data("com.example.other".utf8) + [0] + Data("release".utf8)
    let plain = try PropertyListEncoder().encode(VaultContents(session: first))
    let box = try AES.GCM.seal(plain, using: key, authenticating: other)
    try (Data("CUVEEVLT".utf8) + [1] + #require(box.combined)).write(to: mac.file)
    #expect(try mac.vault().status == .damaged)
}

@Test func theOtherBuildKindsVaultIsNotRead() throws {
    let mac = Mac()
    try mac.write(VaultContents(session: first))
    let key = try #require(mac.key)
    try VaultFormat.seal(VaultContents(session: first), key: key, kind: .development).write(to: mac.file)
    #expect(try mac.vault().status == .damaged)
    #expect(try mac.vault().session() == nil)
}

@Test(arguments: [errSecUserCanceled, errSecAuthFailed, errSecInteractionNotAllowed, errSecNotAvailable])
func aKeychainThatRefusesTheKeyChangesNothingAndIsAskedAgain(_ status: OSStatus) throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    let before = try #require(mac.bytes)
    let key = mac.keychain.items[releaseKey]
    mac.keychain.answer(.find, on: releaseKey, with: status)
    let vault = mac.vault()
    #expect(throws: VaultError.keychain(status)) { try vault.session() }
    #expect(throws: VaultError.keychain(status)) { try vault.saveSession(later) }
    #expect(mac.bytes == before)
    #expect(mac.keychain.items[releaseKey] == key)
    #expect(mac.others.isEmpty)
    mac.keychain.answer(.find, on: releaseKey, with: nil)
    #expect(try vault.session() == first)
}

@Test func aVaultFromANewerCuveeIsNeverReadOrWritten() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    let newer = replace(try #require(mac.bytes), at: 8, with: VaultFormat.version + 1)
    try newer.write(to: mac.file)
    let vault = mac.vault()
    #expect(try vault.status == .newer(VaultFormat.version + 1))
    #expect(try vault.session() == nil)
    #expect(throws: VaultError.newer(version: VaultFormat.version + 1)) { try vault.signingKey() }
    #expect(throws: VaultError.newer(version: VaultFormat.version + 1)) { try vault.saveSession(later) }
    #expect(throws: VaultError.newer(version: VaultFormat.version + 1)) { try vault.saveSigningKey(signingKey) }
    try vault.deleteSession()
    #expect(mac.bytes == newer)
    #expect(mac.others.isEmpty)
}

// MARK: - Two processes

@Test func twoProcessesSavingDifferentSecretsKeepBoth() throws {
    let mac = Mac()
    let one = mac.vault()
    let other = mac.vault()
    try one.saveSession(first)
    #expect(try other.signingKey() == nil)
    try other.saveSigningKey(signingKey)
    #expect(try mac.vault().session() == first)
    #expect(try mac.vault().signingKey() == signingKey)
    #expect(try one.signingKey() == signingKey)
}

@Test func aRefreshOfAnEarlierSignInLeavesALaterSignInKept() throws {
    let mac = Mac()
    let one = mac.vault()
    let other = mac.vault()
    try one.saveSession(first)
    #expect(try other.session() == first)
    try other.saveSession(later)
    var refreshed = first
    refreshed.cookies[0].value = "made-up-refreshed"
    try one.saveSession(refreshed)
    #expect(try mac.vault().session() == later)
    #expect(try one.session() == later)
}

@Test func theLastRefreshOfOneSignInIsKept() throws {
    let mac = Mac()
    let one = mac.vault()
    let other = mac.vault()
    try one.saveSession(first)
    var byOther = first
    byOther.cookies[0].value = "made-up-by-other"
    var byOne = first
    byOne.cookies[0].value = "made-up-by-one"
    try other.saveSession(byOther)
    try one.saveSession(byOne)
    #expect(try mac.vault().session() == byOne)
}

@Test func signingOutLeavesALaterSignInOfAnotherProcess() throws {
    let mac = Mac()
    let one = mac.vault()
    let other = mac.vault()
    try one.saveSession(first)
    try other.saveSession(later)
    try one.deleteSession()
    #expect(try mac.vault().session() == later)
}

@Test func signingOutForgetsTheSessionThisProcessKnew() throws {
    let mac = Mac()
    let one = mac.vault()
    try one.saveSession(first)
    try mac.vault().saveSigningKey(signingKey)
    try one.deleteSession()
    #expect(try mac.vault().session() == nil)
    #expect(try mac.vault().signingKey() == signingKey)
}

@Test func signingOutOfAnEmptyVaultWritesNothing() throws {
    let mac = Mac()
    try mac.vault().deleteSession()
    #expect(mac.bytes == nil)
    #expect(mac.keychain.items.isEmpty)
}

@Test func aSigningKeyAnotherProcessKeptMeanwhileIsNotReplaced() throws {
    let mac = Mac()
    let one = mac.vault()
    let other = mac.vault()
    #expect(try one.signingKey() == nil)
    try other.saveSigningKey(signingKey)
    #expect(throws: VaultError.signingKeyChanged) { try one.saveSigningKey(Data("made-up-other".utf8)) }
    #expect(try mac.vault().signingKey() == signingKey)
}

@Test func writersAtOnceAlwaysLeaveAWholeVault() async throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    let sessions = (0..<40).map { session("made-up-\($0)", at: 1_000) }
    await withTaskGroup(of: Void.self) { group in
        for (index, session) in sessions.enumerated() {
            let vault = mac.vault()
            group.addTask {
                try? vault.saveSession(session)
                if index.isMultiple(of: 5) { _ = try? mac.vault().session() }
            }
        }
    }
    let kept = try #require(try mac.vault().session())
    #expect(sessions.contains(kept))
    #expect(mac.others.isEmpty, "\(mac.others)")
}

// MARK: - Development builds

@Test func aDevelopmentBuildKeepsItsOwnVaultAndNeverTouchesTheRelease() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    let release = try #require(mac.bytes)
    let before = mac.keychain.calls(on: releaseKey).count
    try mac.keepLegacy(later, kind: .development)
    let development = mac.vault(.development)
    #expect(try development.session() == later)
    try development.saveSession(later)
    #expect(mac.keychain.calls(on: releaseKey).count == before)
    #expect(mac.bytes == release)
    #expect(FileManager.default.fileExists(atPath: mac.folder.appending(path: "development.vault").path))
    #expect(try mac.vault().session() == first)
}

// MARK: - Nothing secret shows

@Test func noDescriptionOrErrorShowsASecret() throws {
    let contents = VaultContents(session: first, signingKey: signingKey, migration: .done)
    var dumped = ""
    dump(contents, to: &dumped)
    let shown = [contents.description, contents.debugDescription, "\(contents)", dumped, String(reflecting: contents)]
    let errors: [VaultError] = [
        .keyLost, .damaged, .newer(version: 2), .keychain(errSecAuthFailed), .file("No space left on device"),
        .notVerified, .signingKeyChanged, .sharedKeyMissing,
    ]
    #expect(contents.description.contains("signing key: kept"))
    #expect(VaultContents(session: first).description.contains("signing key: none"))
    #expect(dumped.contains("kept"))
    var empty = ""
    dump(VaultContents(), to: &empty)
    #expect(empty.contains("none") && !empty.contains("kept"))
    for text in shown + errors.map({ $0.localizedDescription }) {
        #expect(!text.contains("made-up"), "\(text)")
    }
}

// MARK: - System calls that fail

/// The system's own calls, with one made to fail as a test asks, and a
/// count of what reached the system.
private final class Files: Sendable {
    private struct State {
        var failNewFileSync: Int32?
        var failRename: Int32?
        var failFolderOpen: Int32?
        var interruptLock = 0
        var failLock: Int32?
        var newFile: Int32?
        var folder: Int32?
        var folderSyncs = 0
        var badSyncs = 0
    }

    private let state = Mutex(State())

    var folderSyncs: Int { state.withLock { $0.folderSyncs } }
    var badSyncs: Int { state.withLock { $0.badSyncs } }

    func failNewFileSync(_ code: Int32) { state.withLock { $0.failNewFileSync = code } }
    func failRename(_ code: Int32) { state.withLock { $0.failRename = code } }
    func failFolderOpen(_ code: Int32) { state.withLock { $0.failFolderOpen = code } }
    func interruptLock(times: Int) { state.withLock { $0.interruptLock = times } }
    func failLock(_ code: Int32) { state.withLock { $0.failLock = code } }

    var calls: VaultFileCalls {
        var calls = VaultFileCalls.system
        calls.open = { path, flags, mode in
            let folder = flags & O_CREAT == 0
            if folder, let code = self.state.withLock({ $0.failFolderOpen }) {
                errno = code
                return -1
            }
            let descriptor = Darwin.open(path, flags, mode)
            self.state.withLock {
                if folder { $0.folder = descriptor }
                if path.hasSuffix(".tmp") { $0.newFile = descriptor }
            }
            return descriptor
        }
        calls.fsync = { descriptor in
            let code: Int32? = self.state.withLock {
                if descriptor < 0 { $0.badSyncs += 1 }
                if descriptor == $0.folder { $0.folderSyncs += 1 }
                return descriptor == $0.newFile ? $0.failNewFileSync : nil
            }
            if let code {
                errno = code
                return -1
            }
            return Darwin.fsync(descriptor)
        }
        calls.rename = { from, to in
            if let code = self.state.withLock({ $0.failRename }) {
                errno = code
                return -1
            }
            return Darwin.rename(from, to)
        }
        calls.flock = { descriptor, operation in
            let code: Int32? = self.state.withLock {
                guard operation == LOCK_EX else { return nil }
                if $0.interruptLock > 0 {
                    $0.interruptLock -= 1
                    return EINTR
                }
                return $0.failLock
            }
            if let code {
                errno = code
                return -1
            }
            return flock(descriptor, operation)
        }
        return calls
    }
}

extension Mac {
    fileprivate func vault(files: Files) -> SecretsVault {
        SecretsVault(folder: folder, kind: .release, keychain: keychain.keychain, files: files.calls)
    }
}

private func words(_ code: Int32) -> String { String(cString: strerror(code)) }

@Test func aNewFileThatCannotBeSyncedIsNeverPutInPlace() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    let before = try #require(mac.bytes)
    let files = Files()
    files.failNewFileSync(EIO)
    #expect(throws: VaultError.file(words(EIO))) { try mac.vault(files: files).saveSession(later) }
    #expect(mac.bytes == before)
    #expect(mac.others.isEmpty, "\(mac.others)")
}

@Test func aNewFileThatCannotBeRenamedIsRemovedAndTheRenameSaysWhy() throws {
    let mac = Mac()
    try mac.vault().saveSession(first)
    let before = try #require(mac.bytes)
    let files = Files()
    files.failRename(EXDEV)
    #expect(throws: VaultError.file(words(EXDEV))) { try mac.vault(files: files).saveSession(later) }
    #expect(mac.bytes == before)
    #expect(mac.others.isEmpty, "\(mac.others)")
}

@Test func eachWriteSyncsTheFolderOnce() throws {
    let mac = Mac()
    let files = Files()
    try mac.vault(files: files).saveSession(first)
    #expect(files.folderSyncs == 1)
    #expect(files.badSyncs == 0)
}

@Test func aFolderThatCannotBeOpenedToSyncLeavesTheWriteDone() throws {
    let mac = Mac()
    let files = Files()
    files.failFolderOpen(EACCES)
    try mac.vault(files: files).saveSession(first)
    #expect(files.badSyncs == 0)
    #expect(try mac.vault().session() == first)
}

@Test func aWaitForTheLockThatIsInterruptedWaitsAgain() throws {
    let mac = Mac()
    let files = Files()
    files.interruptLock(times: 2)
    try mac.vault(files: files).saveSession(first)
    #expect(try mac.vault().session() == first)
}

@Test func aLockThatCannotBeTakenWritesNothing() throws {
    let mac = Mac()
    let files = Files()
    files.failLock(ENOLCK)
    #expect(throws: VaultError.file(words(ENOLCK))) { try mac.vault(files: files).saveSession(first) }
    #expect(mac.bytes == nil)
}
