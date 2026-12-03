import Foundation
import Testing

@testable import CuveeKit

// Settings live in the app's own domain however Cuvee is run, and tests
// keep theirs in temporary folders, leaving nothing in the user's
// preferences.

/// Runs `body` with a defaults suite of its own, kept as a file in a
/// temporary folder that is removed afterwards. A suite named like a domain
/// would leave an empty file in ~/Library/Preferences on every run, since
/// removing a domain empties its file but does not delete it.
func withTemporaryDefaults(_ body: (_ suite: String, _ defaults: UserDefaults) throws -> Void) throws {
    let folder = FileManager.default.temporaryDirectory.appending(
        path: "cuvee-test-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let suite = folder.appending(path: "defaults").path(percentEncoded: false)
    try body(suite, try #require(UserDefaults(suiteName: suite)))
}

/// The user's preferences folder, where a domain's file lives.
private var preferences: URL {
    FileManager.default.homeDirectoryForCurrentUser.appending(path: "Library/Preferences", directoryHint: .isDirectory)
}

@Test func aTestSuiteIsKeptInItsTemporaryFolderOnly() throws {
    var used = ""
    try withTemporaryDefaults { suite, defaults in
        used = suite
        defaults.set(true, forKey: "Written")
        CFPreferencesAppSynchronize(suite as CFString)
        #expect(FileManager.default.fileExists(atPath: suite + ".plist"))
    }
    let folder = URL(filePath: used).deletingLastPathComponent()
    #expect(!FileManager.default.fileExists(atPath: folder.path(percentEncoded: false)))
    let left = try FileManager.default.contentsOfDirectory(atPath: preferences.path(percentEncoded: false))
    #expect(!left.contains { $0.contains(folder.lastPathComponent) })
}

// MARK: - The app's own domain

@Test func aBuildOutsideTheBundleKeepsSettingsInTheAppsDomain() {
    #expect(AppIdentity.settingsSuite(running: nil) == AppIdentity.bundleIdentifier)
    #expect(AppIdentity.settingsSuite(running: "com.apple.dt.xctest.tool") == AppIdentity.bundleIdentifier)
}

@Test func theAppItselfKeepsSettingsInItsStandardDefaults() {
    #expect(AppIdentity.settingsSuite(running: AppIdentity.bundleIdentifier) == nil)
}

@Test func theStoresUseTheAppsDomainUnlessToldOtherwise() {
    // Tests run inside the test tool's bundle, not the app's.
    #expect(DefaultsTermsStore().suiteName == AppIdentity.bundleIdentifier)
    #expect(DefaultsCardStore().suiteName == AppIdentity.bundleIdentifier)
    #expect(DefaultsTermsStore(suiteName: "other").suiteName == "other")
}
