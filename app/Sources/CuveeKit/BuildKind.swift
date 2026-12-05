import Foundation
import Security

/// Whether this build is the app users get or a development build, told
/// from its own code signature, so no recipe has to remember a flag and
/// `just run`'s binary, which has no bundle, is covered too.
///
/// A development build is signed ad hoc, by the linker or by `codesign -`,
/// and its designated requirement is its own code hash: to the Keychain,
/// each rebuild is a new app. It keeps its Apple session apart from the
/// release's (``AppIdentity/keychainService(for:)``), so it is never
/// handed the user's real session.
public enum BuildKind: Sendable, Equatable {
    /// Signed with a certificate: Cuvee's own for a release, or any other.
    case release
    /// Signed ad hoc, unsigned, or with a signature that could not be read.
    case development

    /// The kind of a build whose signature carries `signingFlags`, nil when
    /// it has none, and names `certificateCount` certificates.
    public init(signingFlags: SecCodeSignatureFlags?, certificateCount: Int) {
        guard let signingFlags, !signingFlags.contains(.adhoc), certificateCount > 0 else {
            self = .development
            return
        }
        self = .release
    }

    /// This process's kind, read from its own signature. A signature that
    /// cannot be read counts as a development build: at worst a release
    /// then shows signed out, while the other way a development build
    /// would read the user's real session.
    public static func ofThisProcess() -> BuildKind {
        ownCode().map(kind(of:)) ?? .development
    }

    /// This process's code on disk, or nil when Security cannot give it.
    static func ownCode() -> SecStaticCode? {
        var code: SecCode?
        guard SecCodeCopySelf([], &code) == errSecSuccess, let code else { return nil }
        var staticCode: SecStaticCode?
        guard SecCodeCopyStaticCode(code, [], &staticCode) == errSecSuccess else { return nil }
        return staticCode
    }

    /// The kind of the code at `url`, as ``ofThisProcess()`` reads its own.
    static func kind(ofCodeAt url: URL) -> BuildKind {
        var staticCode: SecStaticCode?
        guard SecStaticCodeCreateWithPath(url as CFURL, [], &staticCode) == errSecSuccess, let staticCode else {
            return .development
        }
        return kind(of: staticCode)
    }

    private static func kind(of code: SecStaticCode) -> BuildKind {
        var information: CFDictionary?
        let signing = SecCSFlags(rawValue: kSecCSSigningInformation)
        guard SecCodeCopySigningInformation(code, signing, &information) == errSecSuccess,
            let information = information as? [String: Any]
        else { return .development }
        let flags = (information[kSecCodeInfoFlags as String] as? NSNumber).map {
            SecCodeSignatureFlags(rawValue: $0.uint32Value)
        }
        let certificates = (information[kSecCodeInfoCertificates as String] as? [Any])?.count ?? 0
        return BuildKind(signingFlags: flags, certificateCount: certificates)
    }
}
