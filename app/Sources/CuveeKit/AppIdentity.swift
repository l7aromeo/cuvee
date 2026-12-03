/// Names that identify the app to macOS. The bundle identifier is written
/// here once; app/Bundle/Info.plist carries the same value, which a test
/// checks.
public enum AppIdentity {
    /// The app's bundle identifier, chosen by the owner.
    public static let bundleIdentifier = "com.l7aromeo.cuvee"

    /// Keychain service of the Apple Developer session item.
    public static let keychainService = bundleIdentifier + ".apple-developer-session"

    /// Keychain service of the private key of Cuvee's signing chain.
    public static let signingKeyService = bundleIdentifier + ".signing-key"

    /// The defaults suite the app's settings are kept in, for a process
    /// whose bundle is `running`: nil for the app itself, whose standard
    /// defaults are its own domain; else that domain by name, so a build
    /// run outside the bundle (`swift run`) keeps the same settings.
    public static func settingsSuite(running: String?) -> String? {
        running == bundleIdentifier ? nil : bundleIdentifier
    }
}
