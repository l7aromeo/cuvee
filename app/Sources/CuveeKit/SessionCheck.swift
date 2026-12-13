import Foundation

/// Where the read of the Apple session kept in Cuvee's secrets vault
/// stands. The read starts at launch and may wait on a Keychain prompt for
/// the vault's key for as long as the user takes, so it never holds the
/// window: until it ends, the session is neither signed in nor signed out,
/// and nothing that needs it acts.
public enum SessionCheck: Sendable, Equatable {
    /// Reading, for less than ``AppModel/keychainPatience`` so far.
    case checking
    /// Still reading after that: the Keychain is most likely asking the
    /// user whether Cuvee may read its item.
    case waitingForKeychain
    /// Read: ``AppModel/appleSession`` is the kept session, or nil.
    case done
}

extension AppModel {
    /// How long the Keychain may take before the window says it waits. An
    /// unlocked Keychain answers in a few milliseconds, so a read still
    /// going after half a second waits on a prompt, and a quick one never
    /// flashes the line.
    public static let keychainPatience: Duration = .milliseconds(500)

    /// The account line under "Apple Developer": nothing while a quick
    /// read is going, so it never shows a state it does not know.
    public var accountStatus: String? {
        switch sessionCheck {
        case .checking: nil
        case .waitingForKeychain: Self.waitingForKeychain
        case .done: appleSession == nil ? "Signed out" : "Signed in"
        }
    }

    static let waitingForKeychain = "Waiting for Keychain access…"

    /// Returns once the kept session has been read.
    public func sessionLoaded() async {
        await sessionLoad?.value
    }
}
