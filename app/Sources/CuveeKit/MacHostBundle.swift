import Darwin
import Foundation
import Security

/// The code a bundle holds, as the update check compares it with the
/// running process: its code directory hash and its designated requirement.
public struct CodeIdentity: @unchecked Sendable {
    // SecRequirement is an immutable CoreFoundation object, safe to share.
    let cdhash: Data
    let requirement: SecRequirement

    /// This process's own code, as macOS let it run; nil when it is not
    /// signed, as a build run from source may not be.
    public static func ofThisProcess() -> CodeIdentity? {
        var running: SecCode?
        guard SecCodeCopySelf([], &running) == errSecSuccess, let running else { return nil }
        var code: SecStaticCode?
        guard SecCodeCopyStaticCode(running, [], &code) == errSecSuccess, let code else { return nil }
        return identity(of: code)
    }

    /// The code of the bundle at `url`, as its signature states it.
    static func ofBundle(at url: URL) -> CodeIdentity? {
        guard let code = staticCode(at: url) else { return nil }
        return identity(of: code)
    }

    /// True when the bundle at `url` is intact, its nested code included,
    /// satisfies this identity's requirement and has its exact hash.
    func isHeld(by url: URL) -> Bool {
        guard let code = Self.staticCode(at: url) else { return false }
        let flags = SecCSFlags(rawValue: kSecCSCheckAllArchitectures | kSecCSCheckNestedCode | kSecCSStrictValidate)
        guard SecStaticCodeCheckValidity(code, flags, requirement) == errSecSuccess else { return false }
        return Self.cdhash(of: code) == cdhash
    }

    private static func staticCode(at url: URL) -> SecStaticCode? {
        var code: SecStaticCode?
        guard SecStaticCodeCreateWithPath(url as CFURL, [], &code) == errSecSuccess else { return nil }
        return code
    }

    private static func identity(of code: SecStaticCode) -> CodeIdentity? {
        var requirement: SecRequirement?
        guard SecCodeCopyDesignatedRequirement(code, [], &requirement) == errSecSuccess, let requirement,
            let cdhash = cdhash(of: code)
        else { return nil }
        return CodeIdentity(cdhash: cdhash, requirement: requirement)
    }

    private static func cdhash(of code: SecStaticCode) -> Data? {
        var information: CFDictionary?
        guard SecCodeCopySigningInformation(code, [], &information) == errSecSuccess,
            let information = information as? [String: Any]
        else { return nil }
        return information[kSecCodeInfoUnique as String] as? Data
    }
}

/// A file inside the bundle whose download mark could not be removed, by
/// its path from the bundle's folder, as the window names it.
struct QuarantineError: LocalizedError, Equatable {
    let item: String
    let reason: String
    var errorDescription: String? { "\(item): \(reason)" }
}

/// The Mac's side of `HostBundle`: macOS's translocation records, the
/// volume, the code signature and the download mark. Opening the bundle
/// again is the app's to do, through `reopen`.
@MainActor
public final class MacHostBundle: HostBundle {
    public let runningURL: URL
    private let identity: CodeIdentity?
    private let arguments: [String]
    private let open: @MainActor (URL, [String]) async throws -> Void

    /// The extended attribute macOS gives a downloaded file.
    nonisolated static let quarantineAttribute = "com.apple.quarantine"
    /// The path component macOS mounts a translocated bundle under, which
    /// Sparkle also looks for.
    nonisolated static let translocationComponent = "AppTranslocation"

    /// - Parameters:
    ///   - arguments: this launch's own, after the executable's path; the
    ///     launch from the user's copy gets them unchanged.
    ///   - open: opens a bundle as a new process with the given arguments
    ///     and quits this one.
    public init(
        runningURL: URL = Bundle.main.bundleURL, identity: CodeIdentity? = .ofThisProcess(),
        arguments: [String] = Array(CommandLine.arguments.dropFirst()),
        open: @escaping @MainActor (URL, [String]) async throws -> Void
    ) {
        self.runningURL = runningURL
        self.identity = identity
        self.arguments = arguments
        self.open = open
    }

    public func translocation() -> Translocation {
        Self.translocation(of: runningURL)
    }

    /// Asks the file system as Sparkle does before it refuses to update,
    /// so the two agree on which copies cannot be updated.
    public func isOnReadOnlyVolume(_ url: URL) -> Bool {
        var volume = statfs()
        guard statfs(url.path, &volume) == 0 else { return false }
        return volume.f_flags & UInt32(MNT_RDONLY) != 0
    }

    public func exists(_ url: URL) -> Bool {
        var isFolder: ObjCBool = false
        return FileManager.default.fileExists(atPath: url.path, isDirectory: &isFolder) && isFolder.boolValue
    }

    public func isRunningCode(_ url: URL) -> Bool {
        identity?.isHeld(by: url) ?? false
    }

    public func isQuarantined(_ url: URL) -> Bool {
        getxattr(url.path, Self.quarantineAttribute, nil, 0, 0, XATTR_NOFOLLOW) >= 0
    }

    public func clearQuarantine(_ url: URL) throws {
        let folder = url.deletingLastPathComponent().resolvingSymlinksInPath().path + "/"
        func named(_ item: URL) -> String {
            // The folder holding it is resolved, not a link it may be.
            let path = item.deletingLastPathComponent().resolvingSymlinksInPath()
                .appending(path: item.lastPathComponent).path
            return path.hasPrefix(folder) ? String(path.dropFirst(folder.count)) : path
        }
        try Self.removeQuarantine(at: url, named: url.lastPathComponent)
        var failure: QuarantineError?
        let items = FileManager.default.enumerator(at: url, includingPropertiesForKeys: nil, options: []) {
            item, error in
            failure = QuarantineError(item: named(item), reason: error.localizedDescription)
            return false
        }
        // The enumerator lists links without following them.
        while failure == nil, let item = items?.nextObject() as? URL {
            try Self.removeQuarantine(at: item, named: named(item))
        }
        if let failure { throw failure }
    }

    public func reopen(from url: URL) async throws {
        try await open(url, arguments)
    }

    /// Removes the mark from one file or folder, or from a link itself.
    private static func removeQuarantine(at url: URL, named item: @autoclosure () -> String) throws {
        guard removexattr(url.path, quarantineAttribute, XATTR_NOFOLLOW) != 0 else { return }
        let code = errno
        guard code != ENOATTR else { return }
        throw QuarantineError(item: item(), reason: String(cString: strerror(code)))
    }

    // MARK: - Translocation

    /// `Boolean SecTranslocateIsTranslocatedURL(CFURLRef, bool *, CFErrorRef *)`
    private typealias IsTranslocated =
        @convention(c) (CFURL, UnsafeMutablePointer<Bool>, UnsafeMutablePointer<Unmanaged<CFError>?>?) -> UInt8
    /// `CFURLRef SecTranslocateCreateOriginalPathForURL(CFURLRef, CFErrorRef *)`
    private typealias OriginalPath =
        @convention(c) (CFURL, UnsafeMutablePointer<Unmanaged<CFError>?>?) -> Unmanaged<CFURL>?

    /// macOS's answers about translocation: whether a path is translocated
    /// (nil when it could not say) and the bundle a translocated one copies.
    struct TranslocationRecords {
        let isTranslocated: (URL) -> Bool?
        let original: (URL) -> URL?
    }

    /// Security's own records. Security exports these two functions but the
    /// SDK has no header for them, so they are looked up at run time; nil
    /// when this macOS does not have them.
    static let securityRecords: TranslocationRecords? = {
        guard let isTranslocated: IsTranslocated = securityFunction("SecTranslocateIsTranslocatedURL"),
            let originalPath: OriginalPath = securityFunction("SecTranslocateCreateOriginalPathForURL")
        else { return nil }
        return TranslocationRecords(
            isTranslocated: { url in
                var translocated = false
                return isTranslocated(url as CFURL, &translocated, nil) != 0 ? translocated : nil
            },
            original: { url in originalPath(url as CFURL, nil)?.takeRetainedValue() as URL? })
    }()

    /// What macOS says of `url`. When it cannot say, a path under its
    /// translocation folder still reads as translocated, with no original
    /// known, as Sparkle would refuse it.
    static func translocation(of url: URL, records: TranslocationRecords? = securityRecords) -> Translocation {
        guard let records, let translocated = records.isTranslocated(url) else {
            return url.pathComponents.contains(translocationComponent) ? .translocated(original: nil) : .notTranslocated
        }
        guard translocated else { return .notTranslocated }
        return .translocated(original: records.original(url)?.standardizedFileURL)
    }

    /// The handle `dlsym` searches every loaded image with (`RTLD_DEFAULT`).
    private static let everyImage = UnsafeMutableRawPointer(bitPattern: -2)

    private static func securityFunction<Function>(_ name: String) -> Function? {
        guard let symbol = dlsym(everyImage, name) else { return nil }
        return unsafeBitCast(symbol, to: Function.self)
    }
}
