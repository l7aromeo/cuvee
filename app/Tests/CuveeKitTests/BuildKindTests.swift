import Foundation
import Security
import Testing

@testable import CuveeKit

// MARK: - Telling a build's kind from its signing flags

/// Signing flags and a count of certificates of builds that are not releases.
private let developmentSignatures: [(flags: SecCodeSignatureFlags, certificates: Int)] = [
    (.adhoc, 0),
    ([.adhoc, .linkerSigned], 0),
    ([.adhoc, .runtime], 0),
    // Ad hoc wins over a certificate the information may still list.
    (.adhoc, 1),
    // Signed, but by no certificate the system could read.
    (.runtime, 0),
]

@Test func aBuildSignedAdHocOrWithoutACertificateIsADevelopmentBuild() {
    for signature in developmentSignatures {
        #expect(
            BuildKind(signingFlags: signature.flags, certificateCount: signature.certificates) == .development,
            "\(signature)")
    }
}

@Test func anUnsignedBuildIsADevelopmentBuild() {
    #expect(BuildKind(signingFlags: nil, certificateCount: 0) == .development)
    #expect(BuildKind(signingFlags: nil, certificateCount: 1) == .development)
}

@Test func aBuildSignedWithACertificateIsARelease() {
    for flags: SecCodeSignatureFlags in [[], .runtime] {
        for certificates in [1, 3] {
            #expect(BuildKind(signingFlags: flags, certificateCount: certificates) == .release, "\(flags)")
        }
    }
}

// MARK: - Reading a real signature

/// A class of this test bundle, to find the bundle by.
private final class InThisBundle {}

@Test func codeTheLinkerSignedReadsAsADevelopmentBuild() throws {
    // The test bundle, which the linker signs ad hoc.
    let bundle = Bundle(for: InThisBundle.self).bundleURL
    #expect(bundle.pathExtension == "xctest")
    #expect(BuildKind.kind(ofCodeAt: bundle) == .development)
}

@Test func codeSignedWithACertificateReadsAsARelease() {
    // Signed by Apple with a certificate chain, on every Mac.
    #expect(BuildKind.kind(ofCodeAt: URL(filePath: "/usr/bin/true")) == .release)
}

@Test func aFileThatIsNoCodeOrIsMissingReadsAsADevelopmentBuild() throws {
    let folder = scratchFolder()
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let notes = folder.appending(path: "notes.txt")
    try Data("made up".utf8).write(to: notes)
    #expect(BuildKind.kind(ofCodeAt: notes) == .development)
    #expect(BuildKind.kind(ofCodeAt: folder.appending(path: "missing")) == .development)
}

@Test func thisProcessFindsItsOwnCode() {
    #expect(BuildKind.ownCode() != nil)
}

@Test func thisProcessReadsAsItsMainExecutableDoes() throws {
    let executable = try #require(Bundle.main.executableURL)
    #expect(BuildKind.ofThisProcess() == BuildKind.kind(ofCodeAt: executable))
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
