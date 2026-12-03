import Foundation
import Synchronization

/// Apple's terms for the Game Porting Toolkit, which the user accepts once
/// before Cuvee downloads it for the first time.
public enum GPTKTerms {
    /// The terms page Apple's own Game Porting Toolkit page links to. The
    /// evaluation environment's licence also ships inside the disk image.
    public static let url = URL(string: "https://developer.apple.com/support/terms/")!
}

/// Remembers that the user accepted Apple's GPTK terms. Nothing in it is
/// secret, so it needs no Keychain.
public protocol TermsStore: Sendable {
    var acceptedGPTKTerms: Bool { get }
    func acceptGPTKTerms()
}

/// Keeps the acceptance across launches, in the app's own defaults.
public struct DefaultsTermsStore: TermsStore {
    /// The defaults key; named for what it records, so it reads plainly in
    /// `defaults read`.
    static let key = "AcceptedGPTKTerms"

    /// The defaults suite; nil for the standard defaults. A test names one
    /// of its own. Kept by name, since `UserDefaults` itself is not
    /// Sendable.
    let suiteName: String?

    /// `suiteName` defaults to the app's own domain, whether or not the
    /// process runs from the app's bundle.
    public init(suiteName: String? = AppIdentity.settingsSuite(running: Bundle.main.bundleIdentifier)) {
        self.suiteName = suiteName
    }

    private var defaults: UserDefaults {
        suiteName.flatMap(UserDefaults.init(suiteName:)) ?? .standard
    }

    public var acceptedGPTKTerms: Bool { defaults.bool(forKey: Self.key) }

    public func acceptGPTKTerms() {
        defaults.set(true, forKey: Self.key)
    }
}

/// Keeps the acceptance for one launch only. Used by tests and by the
/// sample-data mode, which must not change the app's real defaults.
public final class MemoryTermsStore: TermsStore {
    private let accepted: Mutex<Bool>

    public init(accepted: Bool = false) {
        self.accepted = Mutex(accepted)
    }

    public var acceptedGPTKTerms: Bool { accepted.withLock { $0 } }

    public func acceptGPTKTerms() {
        accepted.withLock { $0 = true }
    }
}
