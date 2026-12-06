import Darwin
import Foundation
import Testing

@testable import CuveeKit

// The Mac's side of making a copy updatable, on real files in a scratch
// folder: the download mark, the code signature and translocation.

/// A made-up mark in the form a browser's download carries.
private let mark = "0083;00000000;Safari;3533BB5E-DDB1-4EFE-999C-E4B46D5A9C52"
/// An app on the sealed system volume, which is read-only.
private let systemApp = URL(filePath: "/System/Applications/Calculator.app")

private func setMark(_ url: URL) throws {
    let set = mark.withCString { value in
        setxattr(url.path, MacHostBundle.quarantineAttribute, value, strlen(value), 0, XATTR_NOFOLLOW)
    }
    try #require(set == 0)
}

@MainActor
private func host(running: URL = URL(filePath: "/Applications/Cuvee.app"), identity: CodeIdentity? = nil)
    -> MacHostBundle
{
    MacHostBundle(runningURL: running, identity: identity, arguments: [], open: { _, _ in })
}

/// A bundle-shaped folder whose every item carries the mark, with a link
/// inside it to a marked file outside it.
private struct MarkedBundle {
    let root: URL
    let bundle: URL
    let inner: [URL]
    let outside: URL
    let link: URL

    init() throws {
        root = scratchFolder()
        bundle = root.appending(path: "Cuvee.app")
        let macOS = bundle.appending(path: "Contents/MacOS")
        try FileManager.default.createDirectory(at: macOS, withIntermediateDirectories: true)
        let executable = macOS.appending(path: "Cuvee")
        try Data("made up".utf8).write(to: executable)
        inner = [bundle, bundle.appending(path: "Contents"), macOS, executable]
        outside = root.appending(path: "outside.txt")
        try Data("not Cuvee's".utf8).write(to: outside)
        link = bundle.appending(path: "Contents/outside")
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: outside)
        for item in inner + [outside] { try setMark(item) }
    }
}

@MainActor @Test func clearingRemovesTheMarkFromTheWholeBundleAndNothingOutsideIt() throws {
    let made = try MarkedBundle()
    defer { try? FileManager.default.removeItem(at: made.root) }
    let mac = host()
    #expect(mac.isQuarantined(made.bundle))
    try mac.clearQuarantine(made.bundle)
    for item in made.inner { #expect(!mac.isQuarantined(item), "\(item.lastPathComponent)") }
    // The link was not followed: what it points to keeps its mark.
    #expect(mac.isQuarantined(made.outside))
}

@MainActor @Test func aFileThatCannotBeChangedStopsTheClearingAndIsNamed() throws {
    let made = try MarkedBundle()
    let executable = made.inner[3]
    // A locked file's attributes cannot be changed, as one owned by
    // another user's cannot.
    try FileManager.default.setAttributes([.immutable: true], ofItemAtPath: executable.path)
    defer {
        try? FileManager.default.setAttributes([.immutable: false], ofItemAtPath: executable.path)
        try? FileManager.default.removeItem(at: made.root)
    }
    let mac = host()
    let expected = QuarantineError(item: "Cuvee.app/Contents/MacOS/Cuvee", reason: String(cString: strerror(EPERM)))
    #expect(throws: expected) {
        try mac.clearQuarantine(made.bundle)
    }
    #expect(mac.isQuarantined(executable))
}

@MainActor @Test func aBundleWithoutTheMarkIsClearedWithoutError() throws {
    let root = scratchFolder()
    let bundle = root.appending(path: "Cuvee.app/Contents")
    try FileManager.default.createDirectory(at: bundle, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let mac = host()
    #expect(!mac.isQuarantined(root.appending(path: "Cuvee.app")))
    try mac.clearQuarantine(root.appending(path: "Cuvee.app"))
}

@MainActor @Test func onlyAFolderThatIsThereExists() throws {
    let root = scratchFolder()
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let file = root.appending(path: "Cuvee.app")
    try Data().write(to: file)
    let mac = host()
    #expect(mac.exists(root))
    #expect(!mac.exists(file))
    #expect(!mac.exists(root.appending(path: "gone.app")))
}

@MainActor @Test func theSystemVolumeIsReadOnlyAndTheScratchFolderIsNot() throws {
    let root = scratchFolder()
    try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    let mac = host()
    #expect(mac.isOnReadOnlyVolume(systemApp))
    #expect(!mac.isOnReadOnlyVolume(root))
}

/// Makes `name`.app in `folder`: a made-up bundle around a copy of
/// `executable`, with one sealed resource, signed ad hoc as a build
/// signed with no certificate is. Copies of system apps cannot stand in:
/// their signatures fail strict validation once copied.
private func signedBundle(_ name: String, in folder: URL, executable: String = "/usr/bin/true") throws -> URL {
    let bundle = folder.appending(path: "\(name).app")
    let contents = bundle.appending(path: "Contents")
    try FileManager.default.createDirectory(at: contents.appending(path: "MacOS"), withIntermediateDirectories: true)
    try FileManager.default.createDirectory(
        at: contents.appending(path: "Resources"), withIntermediateDirectories: true)
    try FileManager.default.copyItem(
        at: URL(filePath: executable), to: contents.appending(path: "MacOS/\(name)"))
    let info: [String: String] = [
        "CFBundleExecutable": name, "CFBundleIdentifier": "org.example.made-up.\(name)",
        "CFBundlePackageType": "APPL",
    ]
    try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
        .write(to: contents.appending(path: "Info.plist"))
    try Data("made up".utf8).write(to: contents.appending(path: "Resources/note.txt"))
    let sign = Process()
    sign.executableURL = URL(filePath: "/usr/bin/codesign")
    sign.arguments = ["--force", "--sign", "-", "--timestamp=none", bundle.path]
    sign.standardError = FileHandle.nullDevice
    try sign.run()
    sign.waitUntilExit()
    try #require(sign.terminationStatus == 0)
    return bundle
}

@MainActor @Test func aCopyOfTheSameSignedBundleIsTheRunningCode() throws {
    let root = scratchFolder()
    defer { try? FileManager.default.removeItem(at: root) }
    let signed = try signedBundle("Cuvee", in: root.appending(path: "signed"))
    let copy = root.appending(path: "copy/Cuvee.app")
    try FileManager.default.createDirectory(at: copy.deletingLastPathComponent(), withIntermediateDirectories: true)
    try FileManager.default.copyItem(at: signed, to: copy)
    let identity = try #require(CodeIdentity.ofBundle(at: signed))
    #expect(host(identity: identity).isRunningCode(copy))
}

@MainActor @Test func anotherSignedBundleIsNotTheRunningCode() throws {
    let root = scratchFolder()
    defer { try? FileManager.default.removeItem(at: root) }
    let signed = try signedBundle("Cuvee", in: root.appending(path: "signed"))
    let other = try signedBundle("Cuvee", in: root.appending(path: "other"), executable: "/usr/bin/false")
    let identity = try #require(CodeIdentity.ofBundle(at: signed))
    #expect(!host(identity: identity).isRunningCode(other))
}

@MainActor @Test func aCopyChangedAfterSigningIsNotTheRunningCode() throws {
    let root = scratchFolder()
    defer { try? FileManager.default.removeItem(at: root) }
    let signed = try signedBundle("Cuvee", in: root.appending(path: "signed"))
    let copy = root.appending(path: "copy/Cuvee.app")
    try FileManager.default.createDirectory(at: copy.deletingLastPathComponent(), withIntermediateDirectories: true)
    try FileManager.default.copyItem(at: signed, to: copy)
    // A file the signature seals, changed: the bundle is no longer intact
    // though its executable is.
    try Data("changed".utf8).write(to: copy.appending(path: "Contents/Resources/note.txt"))
    let identity = try #require(CodeIdentity.ofBundle(at: signed))
    #expect(!host(identity: identity).isRunningCode(copy))
}

@MainActor @Test func aMissingBundleIsNotTheRunningCode() throws {
    let root = scratchFolder()
    defer { try? FileManager.default.removeItem(at: root) }
    let signed = try signedBundle("Cuvee", in: root)
    let identity = try #require(CodeIdentity.ofBundle(at: signed))
    #expect(!host(identity: identity).isRunningCode(root.appending(path: "gone/Cuvee.app")))
}

@MainActor @Test func aProcessWithoutAnIdentityTakesNoCopyForItself() throws {
    let root = scratchFolder()
    defer { try? FileManager.default.removeItem(at: root) }
    let signed = try signedBundle("Cuvee", in: root)
    #expect(!host(identity: nil).isRunningCode(signed))
}

@MainActor @Test func aFolderMerelyNamedLikeTranslocationIsNotTranslocated() throws {
    let root = scratchFolder()
    let bundle = root.appending(path: "\(MacHostBundle.translocationComponent)/d/Cuvee.app")
    try FileManager.default.createDirectory(at: bundle, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: root) }
    #expect(MacHostBundle.translocation(of: bundle) == .notTranslocated)
    #expect(MacHostBundle.translocation(of: systemApp) == .notTranslocated)
}

@MainActor @Test func reopeningPassesThisLaunchsArgumentsUnchanged() async throws {
    var opened: [(URL, [String])] = []
    let arguments = ["--sample", "--sample-update=sparkle", "-NSDocumentRevisionsDebugMode", "YES"]
    let mac = MacHostBundle(
        runningURL: URL(filePath: "/Applications/Cuvee.app"), identity: nil, arguments: arguments,
        open: { opened.append(($0, $1)) })
    let copy = URL(filePath: "/Users/Shared/Games/Cuvee.app")
    try await mac.reopen(from: copy)
    #expect(opened.count == 1)
    #expect(opened.first?.0 == copy)
    #expect(opened.first?.1 == arguments)
}

private let underTranslocation = URL(filePath: "/private/var/folders/xy/T/AppTranslocation/0A1B/d/Cuvee.app")
private let plainCopy = URL(filePath: "/Users/Shared/Games/Cuvee.app")

@MainActor @Test func withoutSecuritysRecordsATranslocationPathStillReadsAsTranslocated() {
    #expect(MacHostBundle.translocation(of: underTranslocation, records: nil) == .translocated(original: nil))
    #expect(MacHostBundle.translocation(of: plainCopy, records: nil) == .notTranslocated)
}

@MainActor @Test func whenSecurityCannotSayATranslocationPathStillReadsAsTranslocated() {
    let unsure = MacHostBundle.TranslocationRecords(isTranslocated: { _ in nil }, original: { _ in plainCopy })
    #expect(MacHostBundle.translocation(of: underTranslocation, records: unsure) == .translocated(original: nil))
    #expect(MacHostBundle.translocation(of: plainCopy, records: unsure) == .notTranslocated)
}

@MainActor @Test func securitysAnswerDecidesAndNamesTheOriginal() {
    let translocated = MacHostBundle.TranslocationRecords(isTranslocated: { _ in true }, original: { _ in plainCopy })
    #expect(
        MacHostBundle.translocation(of: underTranslocation, records: translocated) == .translocated(original: plainCopy)
    )
    let not = MacHostBundle.TranslocationRecords(isTranslocated: { _ in false }, original: { _ in plainCopy })
    #expect(MacHostBundle.translocation(of: underTranslocation, records: not) == .notTranslocated)
}

@MainActor @Test func thisSignedProcessHasAnIdentity() {
    // Test runners on Apple silicon are signed, ad hoc at least.
    #expect(CodeIdentity.ofThisProcess() != nil)
}
