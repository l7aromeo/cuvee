import Foundation

/// The Log line before Apple's GPTK listing, which speaks of the session's
/// cookies by count and role, never by name.
extension AppModel {
    /// The Activity line before a listing: how many cookies the engine
    /// sends Apple, which is every one it is handed, and whether the ones a
    /// listing needs are among them, each by its role. Never a cookie's
    /// name: some of Apple's carry an id of the session, and the Log goes
    /// into public bug reports. Never a value or a domain either.
    nonisolated static func askingForDownloads(
        _ session: AppleSession, needing needs: [NeededCookie] = cookiesAListingNeeds
    ) -> String {
        let sent = Set(session.cookies.map(\.name))
        let present = needs.filter { sent.contains($0.name) }.map(\.role)
        let missing = needs.filter { !sent.contains($0.name) }.map(\.role)
        let count = session.cookies.count
        var line = "Asking Apple for the downloads with \(count) \(count == 1 ? "cookie" : "cookies")"
        if !present.isEmpty { line += ", \(sentenceList(present)) among them" }
        if !missing.isEmpty { line += "; \(sentenceList(missing)) \(missing.count == 1 ? "is" : "are") missing" }
        return line + "."
    }

    /// A cookie a listing needs, which the Log calls by its role.
    struct NeededCookie: Sendable {
        /// What the Log calls it, such as "the account cookie".
        let role: String
        /// Its name, to find it in the session; never shown.
        let name: String
    }

    /// The cookies a listing needs: the account cookie alone, as Apple
    /// knows the user by it. The device-trust cookie only spares a two-factor
    /// code at sign-in, and the others Apple sets are its own business.
    nonisolated static let cookiesAListingNeeds = [
        NeededCookie(role: "the account cookie", name: AppleSession.accountCookieName)
    ]
}
