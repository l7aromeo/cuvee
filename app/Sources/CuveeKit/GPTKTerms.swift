import Foundation
import Synchronization

/// Apple's terms for the Game Porting Toolkit, which the user accepts once
/// before Cuvee downloads it for the first time.
public enum GPTKTerms {
    /// The terms page Apple's own Game Porting Toolkit page links to. The
    /// evaluation environment's licence also ships inside the disk image.
    public static let url = URL(string: "https://developer.apple.com/support/terms/")!
}

/// Remembers what the user agreed to: Cuvee's own terms and Apple's for
/// GPTK. Nothing in it is secret, so it needs no Keychain.
public protocol TermsStore: Sendable {
    /// The ``CuveeTerms/version`` agreed to last; 0 before the first time.
    var agreedTermsVersion: Int { get }
    func agree(toTerms version: Int)
    var acceptedGPTKTerms: Bool { get }
    func acceptGPTKTerms()
}

/// Keeps both answers across launches, in the app's own defaults.
public struct DefaultsTermsStore: TermsStore {
    /// The defaults keys; named for what they record, so they read plainly
    /// in `defaults read`.
    static let key = "AcceptedGPTKTerms"
    static let agreedKey = "AgreedTermsVersion"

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

    /// Defaults answer 0 for a key they do not hold.
    public var agreedTermsVersion: Int { defaults.integer(forKey: Self.agreedKey) }

    public func agree(toTerms version: Int) {
        defaults.set(version, forKey: Self.agreedKey)
    }

    public var acceptedGPTKTerms: Bool { defaults.bool(forKey: Self.key) }

    public func acceptGPTKTerms() {
        defaults.set(true, forKey: Self.key)
    }
}

/// Keeps both answers for one launch only. Used by tests and by the
/// sample-data mode, which must not change the app's real defaults.
public final class MemoryTermsStore: TermsStore {
    private let agreed: Mutex<Int>
    private let accepted: Mutex<Bool>

    /// Cuvee's own terms count as agreed to unless `agreed` says otherwise:
    /// only the first start asks for them.
    public init(accepted: Bool = false, agreed: Int = CuveeTerms.version) {
        self.accepted = Mutex(accepted)
        self.agreed = Mutex(agreed)
    }

    public var agreedTermsVersion: Int { agreed.withLock { $0 } }

    public func agree(toTerms version: Int) {
        agreed.withLock { $0 = version }
    }

    public var acceptedGPTKTerms: Bool { accepted.withLock { $0 } }

    public func acceptGPTKTerms() {
        accepted.withLock { $0 = true }
    }
}
