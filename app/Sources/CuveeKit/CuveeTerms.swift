import CuveeBackend
import Foundation

/// What the user agrees to before Cuvee's first use: what it changes, what
/// that can cost, and the one part of it that is not open source.
public enum CuveeTerms {
    /// Counted up when what the user agrees to changes, in a point below or
    /// in the library's own terms, so that Cuvee asks once more. Only better
    /// worded, they keep their number.
    public static let version = 1

    /// The page's title at the first start.
    public static let title = "Before you start"
    /// How long the page shows before it can be agreed to, in seconds: time
    /// to read it.
    public static let secondsToRead = 10
    /// The agreeing button's words, `secondsLeft` before it can be pressed.
    public static func agree(secondsLeft: Int) -> String {
        secondsLeft > 0 ? "Agree and Continue (\(secondsLeft))" : "Agree and Continue"
    }
    /// What VoiceOver adds to the button's name while it still waits.
    public static func wait(secondsLeft: Int) -> String {
        switch secondsLeft {
        case ...0: ""
        case 1: "in 1 second"
        default: "in \(secondsLeft) seconds"
        }
    }
    /// The title of the window that shows them again, and its menu item's.
    public static let windowTitle = "Cuvee's Terms"

    /// One thing to know before the first use.
    public struct Point: Equatable, Identifiable, Sendable {
        /// The SF Symbol beside it.
        public let symbol: String
        public let title: String
        public let text: String

        public var id: String { title }
    }

    /// Every point, in the order shown.
    public static let points = [changes, reports, games, library, warranty]

    static let changes = Point(
        symbol: "wrench.and.screwdriver", title: "Cuvee changes other makers' software",
        text: "It changes files inside CrossOver, Yaagl and their bottles on this Mac. It keeps each original it "
            + "replaces and can put it back.")

    static let reports = Point(
        symbol: "ladybug", title: "Don't report a patched CrossOver to its makers",
        text: "The same goes for Yaagl and DXMT. Put everything back and try again: if the problem is gone, report it "
            + "to Cuvee.")

    static let games = Point(
        symbol: "gamecontroller", title: "Its libraries run inside your games",
        text: "An anti-cheat may object to them, or to the changed CrossOver itself. In an online game that can cost "
            + "you your account.")

    /// The point the library's own terms are read from.
    public static let library = Point(
        symbol: "doc.text", title: "One part is not open source",
        text: "The library Cuvee puts in front of D3DMetal is free to use with Cuvee, under terms of its own. Agreeing "
            + "here covers them too.")

    static let warranty = Point(
        symbol: "exclamationmark.shield", title: "There is no warranty",
        text: "You use Cuvee at your own risk.")

    /// Whose Cuvee is not, under the points.
    public static let independence =
        "Cuvee is an independent project. It is not affiliated with or endorsed by CodeWeavers, Apple, NVIDIA, the "
        + "Yaagl project or the DXMT project."

    /// The title over the library's own terms.
    public static let libraryTitle = "Terms of Cuvee's library for D3DMetal"

    /// The library's own terms, as they came with it, a paragraph each.
    public static let libraryTerms = paragraphs(of: CuveeBackend.libraryTerms())

    /// `text`'s paragraphs, which a blank line parts. A file breaks its
    /// lines at a fixed width; the window breaks them where it ends.
    static func paragraphs(of text: String) -> [String] {
        text.components(separatedBy: "\n\n").map { paragraph in
            paragraph.split(whereSeparator: \.isNewline)
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .joined(separator: " ")
        }
    }
}
