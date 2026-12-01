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
    public static func appleCookies(from cookies: [SessionCookie]) -> [SessionCookie] {
        cookies.filter { isAppleHost($0.domain) }
    }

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
public final class MemorySessionStore: SessionStore, @unchecked Sendable {
    private let lock = NSLock()
    private var session: AppleSession?

    public init(_ session: AppleSession? = nil) {
        self.session = session
    }

    public func load() throws -> AppleSession? {
        lock.withLock { session }
    }

    public func save(_ session: AppleSession) throws {
        lock.withLock { self.session = session }
    }

    public func delete() throws {
        lock.withLock { session = nil }
    }
}

/// Keeps the session in the user's Keychain as one generic password item,
/// so the cookies are never written to a plain file.
public struct KeychainSessionStore: SessionStore {
    /// Keychain service the item is filed under.
    public let service: String
    /// Keychain account of the item; one session per Mac user.
    public let account: String

    public init(service: String = AppIdentity.keychainService, account: String = "developer.apple.com") {
        self.service = service
        self.account = account
    }

    public struct KeychainError: Error, LocalizedError, Equatable {
        public let status: OSStatus
        public var errorDescription: String? {
            let message = SecCopyErrorMessageString(status, nil) as String? ?? "unknown error"
            return "Keychain: \(message) (\(status))"
        }
    }

    private var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    public func load() throws -> AppleSession? {
        var item: CFTypeRef?
        var search = query
        search[kSecReturnData as String] = true
        search[kSecMatchLimit as String] = kSecMatchLimitOne
        let status = SecItemCopyMatching(search as CFDictionary, &item)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = item as? Data else { throw KeychainError(status: status) }
        return try JSONDecoder().decode(AppleSession.self, from: data)
    }

    public func save(_ session: AppleSession) throws {
        let data = try JSONEncoder().encode(session)
        let update = SecItemUpdate(query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if update == errSecSuccess { return }
        guard update == errSecItemNotFound else { throw KeychainError(status: update) }
        var add = query
        add[kSecValueData as String] = data
        add[kSecAttrLabel as String] = service
        let status = SecItemAdd(add as CFDictionary, nil)
        guard status == errSecSuccess else { throw KeychainError(status: status) }
    }

    public func delete() throws {
        let status = SecItemDelete(query as CFDictionary)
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

extension AppleSession: CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    public var description: String {
        "AppleSession(\(cookies.map(\.description).joined(separator: ", ")))"
    }
    public var debugDescription: String { description }
    public var customMirror: Mirror {
        Mirror(self, children: ["cookies": cookies.map(\.description), "signedInAt": signedInAt], displayStyle: .struct)
    }
}
