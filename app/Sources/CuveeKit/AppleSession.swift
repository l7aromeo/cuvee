import Foundation
import Security

/// One cookie taken from the sign-in web view after Apple accepted the user.
public struct SessionCookie: Codable, Sendable, Hashable {
    public var name: String
    public var value: String
    public var domain: String
    public var path: String
    public var expires: Date?
    public var secure: Bool
    public var httpOnly: Bool

    public init(
        name: String,
        value: String,
        domain: String,
        path: String = "/",
        expires: Date? = nil,
        secure: Bool = true,
        httpOnly: Bool = true
    ) {
        self.name = name
        self.value = value
        self.domain = domain
        self.path = path
        self.expires = expires
        self.secure = secure
        self.httpOnly = httpOnly
    }
}

/// One cookie as the engine holds it after a call to Apple: as it was handed
/// in, renewed by Apple, or newly set.
///
/// The engine hands its whole jar back after each call to Apple (GPTK pull
/// request 6); the bridge (pull request 7) may reshape how it arrives.
public struct ReturnedCookie: Sendable, Hashable {
    public var name: String
    public var value: String
    public var domain: String
    public var path: String
    /// Exactly as the engine holds it: the date handed in for a cookie Apple
    /// left alone, Apple's new one for a renewed cookie, nil for a session
    /// cookie.
    public var expires: Date?
    /// As Apple set it, when the bridge says; nil when it does not.
    public var httpOnly: Bool?

    public init(
        name: String, value: String, domain: String, path: String = "/", expires: Date?, httpOnly: Bool? = nil
    ) {
        self.name = name
        self.value = value
        self.domain = domain
        self.path = path
        self.expires = expires
        self.httpOnly = httpOnly
    }
}

/// A signed-in Apple Developer session: only the cookies Apple set, never
/// the Apple ID's password, which stays inside Apple's own sign-in page.
public struct AppleSession: Codable, Sendable, Equatable {
    public var cookies: [SessionCookie]
    public var signedInAt: Date

    public init(cookies: [SessionCookie], signedInAt: Date) {
        self.cookies = cookies
        self.signedInAt = signedInAt
    }

    /// Apple's sign-in page. Opening the downloads page while signed out
    /// sends the browser here, with the downloads page as the way back.
    public static let signInURL = URL(string: "https://developer.apple.com/download/all/")!

    /// Host that serves the downloads page once Apple has accepted the user.
    public static let developerHost = "developer.apple.com"

    /// Name of the cookie Apple sets on .apple.com for a signed-in Apple ID.
    /// Its presence is a sign the user signed in, not proof the session works:
    /// only Apple's downloads listing answering can confirm that.
    public static let accountCookieName = "myacinfo"

    /// Prefix of the device-trust cookie Apple sets after a two-factor code.
    /// Sending it back on a later sign-in spares the user another code.
    public static let trustCookiePrefix = "DES"

    /// Apple's registrable domain: the sign-in sheet stays on it and its
    /// subdomains, and only its cookies are kept.
    static let appleDomain = "apple.com"

    /// True for apple.com itself and its subdomains, not for look-alikes
    /// such as notapple.com or apple.com.example.org.
    static func isAppleHost(_ host: String) -> Bool {
        let host = host.lowercased()
        let bare = host.hasPrefix(".") ? String(host.dropFirst()) : host
        return bare == appleDomain || bare.hasSuffix("." + appleDomain)
    }

    /// Keeps only cookies for Apple's own domains; anything else the page set
    /// has no business in the session handed to the engine.
    ///
    /// One cookie per name: the engine matches cookies by name and refuses a
    /// name handed in twice. Of two with one name, the one with the most
    /// specific domain, the longest, is kept, as a browser would send it
    /// first; the first one wins a tie. Whether Apple's sign-in ever sets
    /// two is still to be seen on a real sign-in.
    public static func appleCookies(from cookies: [SessionCookie]) -> [SessionCookie] {
        var kept: [SessionCookie] = []
        for cookie in cookies where isAppleHost(cookie.domain) {
            guard let index = kept.firstIndex(where: { $0.name == cookie.name }) else {
                kept.append(cookie)
                continue
            }
            if specificity(cookie.domain) > specificity(kept[index].domain) { kept[index] = cookie }
        }
        return kept
    }

    /// How specific a cookie's domain is: its length without the leading
    /// dot, which only says that subdomains match too.
    private static func specificity(_ domain: String) -> Int {
        domain.hasPrefix(".") ? domain.count - 1 : domain.count
    }

    /// What the sign-in sheet says when its page could not be loaded, or nil
    /// for a load stopped on purpose: one a newer load replaced, or one the
    /// sheet's own rule turned away (``allowsNavigation(to:)``).
    public static func signInLoadFailure(_ error: any Error) -> String? {
        let error = error as NSError
        if error.domain == NSURLErrorDomain, error.code == NSURLErrorCancelled { return nil }
        if error.domain == webKitErrorDomain, error.code == frameLoadInterruptedByPolicyChange { return nil }
        return "Couldn't reach Apple's sign-in page. \(error.localizedDescription)"
    }

    /// The domain of WebKit's own errors.
    static let webKitErrorDomain = "WebKitErrorDomain"
    /// WebKit's code for a load its navigation policy stopped, as the
    /// sheet's rule does for a page off Apple's hosts.
    static let frameLoadInterruptedByPolicyChange = 102

    /// True when the sign-in sheet may show this page in its main frame:
    /// https on apple.com or a subdomain. Everything else is refused, so the
    /// sheet's "This is Apple's page" stays true.
    public static func allowsNavigation(to url: URL?) -> Bool {
        guard let url, url.scheme?.lowercased() == "https", let host = url.host() else { return false }
        return isAppleHost(host)
    }

    /// True when the web view has reached the downloads page and Apple has set
    /// its account cookie: the moment to take the cookies and close the sheet.
    public static func looksSignedIn(at url: URL?, cookies: [SessionCookie]) -> Bool {
        guard let url, url.host() == developerHost, url.path().hasPrefix("/download") else { return false }
        return cookies.contains { $0.name == accountCookieName }
    }

    /// True while the session holds Apple's account cookie: without it,
    /// Apple cannot know the user, so a call is not worth making.
    public var hasAccountCookie: Bool {
        cookies.contains { $0.name == Self.accountCookieName }
    }

    /// The session without the cookies that have expired by `now`, which
    /// Apple would no longer accept.
    public func droppingExpired(at now: Date) -> AppleSession {
        var live = self
        live.cookies.removeAll { cookie in cookie.expires.map { $0 <= now } ?? false }
        return live
    }

    /// The session after a call to Apple, given the engine's whole jar as it
    /// stands after it. A cookie the jar holds takes its value and date, a
    /// nil date included, and keeps its domain, path and flags; one the jar
    /// no longer holds, because Apple deleted it, is removed; one the session
    /// did not have is added as Apple set it, so a renewed session under a
    /// new name or a new trust cookie is not lost.
    public func merging(_ returned: [ReturnedCookie]) -> AppleSession {
        let byName = Dictionary(returned.map { ($0.name, $0) }, uniquingKeysWith: { _, last in last })
        var merged = self
        merged.cookies = cookies.compactMap { cookie in
            guard let now = byName[cookie.name] else { return nil }
            var kept = cookie
            kept.value = now.value
            kept.expires = now.expires
            return kept
        }
        let known = Set(cookies.map(\.name))
        var added = Set<String>()
        for cookie in returned where !known.contains(cookie.name) && added.insert(cookie.name).inserted {
            merged.cookies.append(
                SessionCookie(
                    name: cookie.name, value: cookie.value, domain: cookie.domain, path: cookie.path,
                    expires: cookie.expires, secure: true, httpOnly: cookie.httpOnly ?? true))
        }
        return merged
    }

    /// Cookies worth offering to a fresh sign-in page so Apple recognises the
    /// device and skips the two-factor code.
    public var trustCookies: [SessionCookie] {
        cookies.filter { $0.name.hasPrefix(Self.trustCookiePrefix) }
    }
}

/// Where the Apple session is kept between launches.
public protocol SessionStore: Sendable {
    func load() throws -> AppleSession?
    func save(_ session: AppleSession) throws
    func delete() throws
}

/// Keeps the session for the length of one launch only. Used by tests and
/// by the sample-data mode, which must never touch the real Keychain.
final class MemorySessionStore: SessionStore, @unchecked Sendable {
    private let lock = NSLock()
    private var session: AppleSession?

    init(_ session: AppleSession? = nil) {
        self.session = session
    }

    func load() throws -> AppleSession? {
        lock.withLock { session }
    }

    func save(_ session: AppleSession) throws {
        lock.withLock { self.session = session }
    }

    func delete() throws {
        lock.withLock { session = nil }
    }
}

/// The session as one generic password item in the user's Keychain, where
/// Cuvee kept it before its secrets vault. The vault reads it once, to
/// carry it over, then deletes it (``SecretsVault``).
public struct KeychainSessionStore: SessionStore {
    /// Keychain service the item is filed under.
    public let service: String
    /// Keychain account of the item; one session per Mac user.
    public let account: String
    private let keychain: KeychainCalls

    public init(service: String, account: String = "developer.apple.com") {
        self.init(service: service, account: account, keychain: .system)
    }

    init(service: String, account: String = "developer.apple.com", keychain: KeychainCalls) {
        self.service = service
        self.account = account
        self.keychain = keychain
    }

    /// The store a build of `kind` keeps its session in.
    public init(for kind: BuildKind) {
        self.init(service: AppIdentity.keychainService(for: kind))
    }

    public struct KeychainError: Error, LocalizedError, Equatable {
        public let status: OSStatus
        public var errorDescription: String? { keychainWords(status) }
    }

    private var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    public func load() throws -> AppleSession? {
        var search = query
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let (status, data) = keychain.find(search)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data else { throw KeychainError(status: status) }
        return try JSONDecoder().decode(AppleSession.self, from: data)
    }

    public func save(_ session: AppleSession) throws {
        let data = try JSONEncoder().encode(session)
        let update = keychain.update(query, [kSecValueData as String: data])
        if update == errSecSuccess { return }
        guard update == errSecItemNotFound else { throw KeychainError(status: update) }
        var add = query
        add[kSecValueData as String] = data
        add[kSecAttrLabel as String] = service
        let status = keychain.add(add)
        guard status == errSecSuccess else { throw KeychainError(status: status) }
    }

    public func delete() throws {
        let status = keychain.delete(query)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw KeychainError(status: status) }
    }
}

// Cookie values are secrets: no description, debug description or mirror of
// a cookie or session shows them, so interpolating a job or dumping a value
// into a log cannot leak one.

extension SessionCookie: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String { "\(name) @ \(domain)" }
    public var debugDescription: String { "SessionCookie(\(description))" }
    public var customMirror: Mirror {
        Mirror(self, children: ["name": name, "domain": domain], displayStyle: .struct)
    }
}

extension ReturnedCookie: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String { "\(name) @ \(domain)" }
    public var debugDescription: String { "ReturnedCookie(\(description))" }
    public var customMirror: Mirror {
        Mirror(self, children: ["name": name, "domain": domain, "expires": expires as Any], displayStyle: .struct)
    }
}

extension AppleSession: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String {
        "AppleSession(\(cookies.map(\.description).joined(separator: ", ")))"
    }
    public var debugDescription: String { description }
    public var customMirror: Mirror {
        Mirror(
            self, children: ["cookies": cookies.map(\.description), "signedInAt": signedInAt], displayStyle: .struct)
    }
}
