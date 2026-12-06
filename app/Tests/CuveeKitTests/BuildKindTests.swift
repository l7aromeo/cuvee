import Foundation
import Security
import Testing

@testable import CuveeKit

// MARK: - Telling a build's kind from its signature

/// Cuvee's own certificate, as the justfile's `signing_certificate_sha1`.
private let own = "A544DBE3CDE5E7B4FC1A12550DD14505EABE5CB7"
/// Another certificate, such as `just test-signing-certificate`'s.
private let another = "0123456789ABCDEF0123456789ABCDEF01234567"

@Test func aBuildSignedWithCuveesOwnCertificateIsARelease() {
    for flags: SecCodeSignatureFlags in [[], .runtime] {
        #expect(
            BuildKind(signingFlags: flags, leafCertificateSHA1: own, ownCertificateSHA1: own) == .release, "\(flags)")
    }
}

@Test func aBuildSignedWithAnotherCertificateIsADevelopmentBuild() {
    #expect(BuildKind(signingFlags: .runtime, leafCertificateSHA1: another, ownCertificateSHA1: own) == .development)
}

@Test func aBuildSignedAdHocIsADevelopmentBuild() {
    // Ad hoc wins over a certificate the information may still list.
    for flags: SecCodeSignatureFlags in [.adhoc, [.adhoc, .linkerSigned], [.adhoc, .runtime]] {
        #expect(
            BuildKind(signingFlags: flags, leafCertificateSHA1: own, ownCertificateSHA1: own) == .development,
            "\(flags)")
    }
}

@Test func anUnsignedBuildIsADevelopmentBuild() {
    #expect(BuildKind(signingFlags: nil, leafCertificateSHA1: own, ownCertificateSHA1: own) == .development)
}

@Test func aSignatureWithoutACertificateIsADevelopmentBuild() {
    // Signed, but by no certificate the system could read.
    #expect(BuildKind(signingFlags: .runtime, leafCertificateSHA1: nil, ownCertificateSHA1: own) == .development)
}

@Test func aBuildNamingNoOwnCertificateIsADevelopmentBuild() {
    for named in [nil, ""] {
        #expect(
            BuildKind(signingFlags: .runtime, leafCertificateSHA1: own, ownCertificateSHA1: named) == .development,
            "\(String(describing: named))")
    }
}

// MARK: - Reading a real signature

/// A class of this test bundle, to find the bundle by.
private final class InThisBundle {}

/// Code signed by Apple with a certificate chain, on every Mac.
private let appleSigned = URL(filePath: "/usr/bin/true")

/// The SHA-1 of the leaf certificate of the code at `url`, read by
/// `codesign` and hashed by `openssl` as `just signing-certificate` prints
/// it, apart from the app's own reading.
private func leafSHA1(of url: URL) throws -> String {
    let folder = scratchFolder()
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let prefix = folder.appending(path: "certificate").path
    _ = try run("/usr/bin/codesign", ["-d", "--extract-certificates=\(prefix)", url.path])
    let printed = try run(
        "/usr/bin/openssl", ["x509", "-inform", "DER", "-in", prefix + "0", "-noout", "-fingerprint", "-sha1"])
    let fingerprint = try #require(printed.split(separator: "=").last)
    return fingerprint.trimmingCharacters(in: .whitespacesAndNewlines).replacing(":", with: "")
}

/// What `tool` prints, run with `arguments`; throws when it fails.
private func run(_ tool: String, _ arguments: [String]) throws -> String {
    let process = Process()
    process.executableURL = URL(filePath: tool)
    process.arguments = arguments
    let output = Pipe()
    process.standardOutput = output
    process.standardError = Pipe()
    try process.run()
    let printed = output.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    try #require(process.terminationStatus == 0, "\(tool) \(arguments)")
    return String(decoding: printed, as: UTF8.self)
}

@Test func codeSignedWithTheCertificateItsBuildNamesReadsAsARelease() throws {
    // Apple's leaf stands in for Cuvee's: the comparison is the app's own.
    let leaf = try leafSHA1(of: appleSigned)
    #expect(leaf.count == 40)
    #expect(BuildKind.kind(ofCodeAt: appleSigned, ownCertificateSHA1: leaf) == .release)
}

@Test func codeSignedWithAnotherCertificateReadsAsADevelopmentBuild() {
    #expect(BuildKind.kind(ofCodeAt: appleSigned, ownCertificateSHA1: own) == .development)
}

@Test func codeWhoseBuildNamesNoCertificateReadsAsADevelopmentBuild() {
    for named in [nil, ""] {
        #expect(BuildKind.kind(ofCodeAt: appleSigned, ownCertificateSHA1: named) == .development)
    }
}

@Test func codeTheLinkerSignedReadsAsADevelopmentBuild() throws {
    // The test bundle, which the linker signs ad hoc.
    let bundle = Bundle(for: InThisBundle.self).bundleURL
    #expect(bundle.pathExtension == "xctest")
    #expect(BuildKind.kind(ofCodeAt: bundle, ownCertificateSHA1: own) == .development)
}

@Test func aFileThatIsNoCodeOrIsMissingReadsAsADevelopmentBuild() throws {
    let folder = scratchFolder()
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let notes = folder.appending(path: "notes.txt")
    try Data("made up".utf8).write(to: notes)
    #expect(BuildKind.kind(ofCodeAt: notes, ownCertificateSHA1: own) == .development)
    #expect(BuildKind.kind(ofCodeAt: folder.appending(path: "missing"), ownCertificateSHA1: own) == .development)
}

@Test func thisProcessFindsItsOwnCode() {
    #expect(BuildKind.ownCode() != nil)
}

@Test func thisProcessReadsAsItsMainExecutableDoes() throws {
    // The test runner is signed by Apple and names no Cuvee certificate.
    let executable = try #require(Bundle.main.executableURL)
    #expect(Bundle.main.object(forInfoDictionaryKey: BuildKind.ownCertificateKey) == nil)
    #expect(BuildKind.ofThisProcess() == BuildKind.kind(ofCodeAt: executable, ownCertificateSHA1: nil))
    #expect(BuildKind.ofThisProcess() == .development)
}

// MARK: - Where a release learns Cuvee's certificate

/// The justfile, the one place Cuvee's certificate is written.
private func justfile() throws -> String {
    let root = URL(filePath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent()
    return try String(contentsOf: root.appending(path: "justfile"), encoding: .utf8)
}

@Test func theBundleWritesCuveesCertificateUnderTheKeyTheAppReads() throws {
    #expect(
        try justfile().contains(
            #"plutil -insert \#(BuildKind.ownCertificateKey) -string "{{signing_certificate_sha1}}""#))
}

@Test func cuveesCertificateIsWrittenAsTheAppHashesALeaf() throws {
    // Upper-case hex without separators, as sha1(of:) gives it.
    let line = try #require(
        try justfile().split(separator: "\n").first { $0.hasPrefix("signing_certificate_sha1 := ") })
    let value = try #require(line.split(separator: "\"").dropFirst().first)
    #expect(value.count == 40)
    #expect(value.allSatisfy { "0123456789ABCDEF".contains($0) })
}

/// A built Cuvee.app, such as `just bundle`'s or `just release-dmg`'s, and
/// the kind it should read as; the test is skipped without them.
private let signedApp = ProcessInfo.processInfo.environment["CUVEE_SIGNED_APP"].map { URL(filePath: $0) }
private let signedAppKind = ProcessInfo.processInfo.environment["CUVEE_SIGNED_APP_KIND"]

@Test(
    .enabled(
        if: signedApp != nil && signedAppKind != nil,
        "set CUVEE_SIGNED_APP to a built Cuvee.app and CUVEE_SIGNED_APP_KIND to release or development"))
func aBuiltAppReadsAsTheKindItsCertificateMakesIt() throws {
    let app = try #require(signedApp)
    let named = try #require(Bundle(url: app)).object(forInfoDictionaryKey: BuildKind.ownCertificateKey) as? String
    let kind = BuildKind.kind(ofCodeAt: app, ownCertificateSHA1: named)
    #expect("\(kind)" == signedAppKind)
}

// MARK: - Where each kind keeps its Apple session

@Test func aReleaseKeepsItsAppleSessionUnderTheAppsService() {
    #expect(AppIdentity.keychainService(for: .release) == "com.cuvee.apple-developer-session")
    #expect(KeychainSessionStore(for: .release).service == AppIdentity.keychainService)
}

@Test func aDevelopmentBuildKeepsItsAppleSessionApart() {
    #expect(AppIdentity.keychainService(for: .development) == "com.cuvee.apple-developer-session.development")
    #expect(KeychainSessionStore(for: .development).service == AppIdentity.keychainService(for: .development))
}

@Test func everyBuildSharesTheSigningKey() {
    // Bottles trust one root, so a development build signs with the same
    // chain as the release.
    #expect(KeychainSigningKeyStore().service == AppIdentity.signingKeyService)
}
