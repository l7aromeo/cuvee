import Foundation
import Synchronization

/// Remembers the card picked for each runner, by the runner's path. A
/// runner with no pick reports ``Card/default``. Nothing in it is secret,
/// so it needs no Keychain.
public protocol CardStore: Sendable {
    /// Every pick kept, by runner path.
    var picks: [URL: Card] { get }
    /// Keeps `picks` in place of what was kept.
    func save(_ picks: [URL: Card])
}

/// Keeps the picks across launches, in the app's own defaults, as a
/// dictionary of runner paths to card names.
public struct DefaultsCardStore: CardStore {
    /// The defaults key; named for what it records, so it reads plainly in
    /// `defaults read`.
    static let key = "PickedCards"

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

    /// A value this version does not know, such as a card a later version
    /// added, is left out rather than guessed.
    public var picks: [URL: Card] {
        let kept = defaults.dictionary(forKey: Self.key) as? [String: String] ?? [:]
        return Dictionary(
            uniqueKeysWithValues: kept.compactMap { path, name in
                Card(rawValue: name).map { (URL(filePath: path, directoryHint: .isDirectory), $0) }
            })
    }

    public func save(_ picks: [URL: Card]) {
        let kept = Dictionary(
            uniqueKeysWithValues: picks.map { ($0.key.path(percentEncoded: false), $0.value.rawValue) })
        defaults.set(kept, forKey: Self.key)
    }
}

/// Keeps the picks for one launch only. Used by tests and by the
/// sample-data mode, which must not change the app's real defaults.
public final class MemoryCardStore: CardStore {
    private let kept: Mutex<[URL: Card]>

    public init(_ picks: [URL: Card] = [:]) {
        kept = Mutex(picks)
    }

    public var picks: [URL: Card] { kept.withLock { $0 } }

    public func save(_ picks: [URL: Card]) {
        kept.withLock { $0 = picks }
    }
}
