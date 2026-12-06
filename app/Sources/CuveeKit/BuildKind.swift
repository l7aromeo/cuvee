import CryptoKit
import Foundation
import Security

/// Whether this build is the app users get or a development build, told
/// from its own code signature, so no recipe has to remember a flag and
/// `just run`'s binary, which has no bundle, is covered too.
///
/// A release is signed with Cuvee's own certificate, whose SHA-1 `just
/// bundle` writes into Info.plist under ``ownCertificateKey`` from the
/// justfile's `signing_certificate_sha1`. Any other build is a development
/// build: signed ad hoc, by the linker or by `codesign -`, unsigned, or
/// signed with another certificate, such as `just
/// test-signing-certificate`'s. Info.plist is sealed by the signature, so a
/// copy signed again with another certificate still names Cuvee's and does
/// not match. A development build keeps its Apple session apart from the
/// release's (``AppIdentity/keychainService(for:)``), so it is never
/// handed, and can never delete, the user's real session.
public enum BuildKind: Sendable, Equatable {
    /// Signed with Cuvee's own certificate.
    case release
    /// Signed ad hoc, unsigned, with a signature that could not be read, or
    /// with a certificate other than Cuvee's.
    case development

    /// The Info.plist key holding the SHA-1 of Cuvee's own signing
    /// certificate, in upper-case hex without separators, as `just bundle`
    /// writes it and `openssl x509 -fingerprint` prints it.
    public static let ownCertificateKey = "CuveeSigningCertificateSHA1"

    /// The kind of a build whose signature carries `signingFlags`, nil when
    /// it has none, and whose leaf certificate has the SHA-1
    /// `leafCertificateSHA1`, nil when it names none; `ownCertificateSHA1`
    /// is Cuvee's, nil or empty when the build carries none.
    public init(signingFlags: SecCodeSignatureFlags?, leafCertificateSHA1: String?, ownCertificateSHA1: String?) {
        guard let signingFlags, !signingFlags.contains(.adhoc), let leafCertificateSHA1,
            leafCertificateSHA1 == ownCertificateSHA1
        else {
            self = .development
            return
        }
        self = .release
    }

    /// This process's kind, read from its own signature against the
    /// certificate its Info.plist names. A signature that cannot be read
    /// counts as a development build: at worst a release then shows signed
    /// out, while the other way a development build would read the user's
    /// real session.
    public static func ofThisProcess() -> BuildKind {
        let own = Bundle.main.object(forInfoDictionaryKey: ownCertificateKey) as? String
        return ownCode().map { kind(of: $0, ownCertificateSHA1: own) } ?? .development
    }

    /// This process's code on disk, or nil when Security cannot give it.
    static func ownCode() -> SecStaticCode? {
        var code: SecCode?
        guard SecCodeCopySelf([], &code) == errSecSuccess, let code else { return nil }
        var staticCode: SecStaticCode?
        guard SecCodeCopyStaticCode(code, [], &staticCode) == errSecSuccess else { return nil }
        return staticCode
    }

    /// The kind of the code at `url` against `ownCertificateSHA1`, as
    /// ``ofThisProcess()`` reads its own.
    static func kind(ofCodeAt url: URL, ownCertificateSHA1: String?) -> BuildKind {
        var staticCode: SecStaticCode?
        guard SecStaticCodeCreateWithPath(url as CFURL, [], &staticCode) == errSecSuccess, let staticCode else {
            return .development
        }
        return kind(of: staticCode, ownCertificateSHA1: ownCertificateSHA1)
    }

    private static func kind(of code: SecStaticCode, ownCertificateSHA1: String?) -> BuildKind {
        var information: CFDictionary?
        let signing = SecCSFlags(rawValue: kSecCSSigningInformation)
        guard SecCodeCopySigningInformation(code, signing, &information) == errSecSuccess,
            let information = information as? [String: Any]
        else { return .development }
        let flags = (information[kSecCodeInfoFlags as String] as? NSNumber).map {
            SecCodeSignatureFlags(rawValue: $0.uint32Value)
        }
        // The chain is listed leaf first.
        let leaf = (information[kSecCodeInfoCertificates as String] as? [SecCertificate])?.first
        return BuildKind(
            signingFlags: flags, leafCertificateSHA1: leaf.map(sha1(of:)), ownCertificateSHA1: ownCertificateSHA1)
    }

    /// The SHA-1 of `certificate`'s DER bytes, in the form
    /// ``ownCertificateKey`` holds.
    static func sha1(of certificate: SecCertificate) -> String {
        Insecure.SHA1.hash(data: SecCertificateCopyData(certificate) as Data)
            .map { String(format: "%02X", $0) }.joined()
    }
}
