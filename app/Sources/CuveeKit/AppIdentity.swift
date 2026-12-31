import Foundation

/// Names that identify the app to macOS. The bundle identifier is written
/// here once; app/Bundle/Info.plist carries the same value, which a test
/// checks.
public enum AppIdentity {
    /// The app's bundle identifier, the same in every version: macOS keeps
    /// the app's settings and permissions under it.
    public static let bundleIdentifier = "com.cuvee"

    /// The README, which is Cuvee's manual.
    public static let help = URL(string: "https://github.com/l7aromeo/cuvee#readme")!

    /// Where a problem with Cuvee is reported.
    public static let problems = URL(string: "https://github.com/l7aromeo/cuvee/issues/new/choose")!

    /// Keychain service of the item the release kept its Apple Developer
    /// session in before its secrets vault, which carries it over.
    public static let keychainService = bundleIdentifier + ".apple-developer-session"

    /// Added to ``keychainService`` for a development build's own item. Such
    /// a build is not signed with Cuvee's certificate, so it is another app
    /// to the Keychain, and one signed ad hoc is a new one after every
    /// rebuild: on the release's item it would ask for the user's session,
    /// and Allow would hand it that session, which it could then delete.
    static let developmentServiceSuffix = ".development"

    /// Keychain service of the Apple session item a build of `kind` kept
    /// before its secrets vault, which reads it once and deletes it.
    public static func keychainService(for kind: BuildKind) -> String {
        switch kind {
        case .release: keychainService
        case .development: keychainService + developmentServiceSuffix
        }
    }

    /// Keychain service of the private key of Cuvee's signing chain. Every
    /// build shares it, a development build too, whatever signs it: bottles
    /// trust one root per Mac, so a build that applies to them signs with
    /// the same chain.
    public static let signingKeyService = bundleIdentifier + ".signing-key"

    /// Keychain service of the key that seals a build's secrets vault: the
    /// one item a release reads after an update. A development build has
    /// its own, for the same reason as ``developmentServiceSuffix``.
    public static func vaultKeyService(for kind: BuildKind) -> String {
        let service = bundleIdentifier + ".secrets"
        return switch kind {
        case .release: service
        case .development: service + developmentServiceSuffix
        }
    }

    /// Keychain account of the vault key; one per Mac user.
    static let vaultKeyAccount = "vault-key"

    /// The file a build of `kind` keeps its secrets in, in
    /// ``secretsFolder``.
    static func vaultFileName(for kind: BuildKind) -> String {
        switch kind {
        case .release: "release.vault"
        case .development: "development.vault"
        }
    }

    /// The folder of the secrets vaults: beside the engine's own folders in
    /// Application Support, as `Secrets`.
    static func secretsFolder(home: URL = FileManager.default.homeDirectoryForCurrentUser) -> URL {
        home.appending(path: "Library/Application Support/Cuvee/Secrets", directoryHint: .isDirectory)
    }

    /// The defaults suite the app's settings are kept in, for a process
    /// whose bundle is `running`: nil for the app itself, whose standard
    /// defaults are its own domain; else that domain by name, so a build
    /// run outside the bundle (`swift run`) keeps the same settings.
    public static func settingsSuite(running: String?) -> String? {
        running == bundleIdentifier ? nil : bundleIdentifier
    }
}
