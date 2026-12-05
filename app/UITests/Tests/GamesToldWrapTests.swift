import CuveeIdentifiers
import XCTest

/// "What games are told" on a runner's page: its chips sit beside the title
/// while the page has room, and wrap under it, row by row, once it has not.
/// The title keeps one line either way.
final class GamesToldWrapTests: UITestCase {
    /// The card's title, as the runner's page shows it.
    static let title = "What games are told"
    /// The typical runner whose chips tell the most, so they are the widest:
    /// at the window's minimum width they need two rows.
    static let runner = "CrossOver Preview"
    /// Each layer's name, which starts its chip's label: then what the layer
    /// tells after a dot, if it tells anything, and the chip's tooltip after
    /// a colon.
    static let layers = ["Wine", "DXGI", "NVAPI"]
    /// How far left the window's lower right corner is dragged: further than
    /// any screen is wide, so the window stops at its minimum width.
    static let narrowing: CGFloat = 4000
    /// How far in from the window's lower right corner the drag starts, to
    /// land on its resize edge rather than outside the window.
    static let cornerInset: CGFloat = 3
    /// How long the corner is held before the drag, for the window to take
    /// it as a resize.
    static let hold: TimeInterval = 0.2
    /// How far two frames may differ and still be the same: the window's
    /// scale rounds them.
    static let tolerance: CGFloat = 2

    func testTheChipsWrapUnderTheTitleWhichKeepsOneLine() throws {
        let app = try launchListed()
        app.buttons.labeled(Self.runner).click()
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        XCTAssertTrue(card.waitForExistence(timeout: Self.timeout))
        let title = card.staticTexts.showing(Self.title)
        XCTAssertTrue(title.waitForExistence(timeout: Self.timeout))
        let chips = Self.layers.map {
            card.descendants(matching: .any)
                .matching(NSPredicate(format: "label BEGINSWITH %@ OR label BEGINSWITH %@", "\($0) · ", "\($0): "))
                .firstMatch
        }
        XCTAssertTrue(chips.allSatisfy { $0.waitForExistence(timeout: Self.timeout) }, "a layer shows no chip")
        // The title as the window opens, wide enough for it on any screen.
        let line = title.frame

        // As narrow as the window goes. The window opens wider than its
        // minimum, but a small screen, such as CI's, may already wrap the
        // chips, so only how they sit at the minimum is checked.
        let window = app.windows.firstMatch
        let corner = window.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 1))
            .withOffset(CGVector(dx: -Self.cornerInset, dy: -Self.cornerInset))
        corner.press(forDuration: Self.hold, thenDragTo: corner.withOffset(CGVector(dx: -Self.narrowing, dy: 0)))
        XCTAssertTrue(
            wait { self.rows(of: chips) > 1 },
            "the chips did not wrap at the window's minimum width: window \(window.frame), chips \(chips.map(\.frame))")

        // The chips break onto their own rows under the title, which keeps
        // its one line, unsqueezed.
        let narrow = title.frame
        XCTAssertEqual(narrow.height, line.height, accuracy: Self.tolerance, "the title no longer fits one line")
        XCTAssertEqual(narrow.width, line.width, accuracy: Self.tolerance, "the title was squeezed")
        XCTAssertTrue(
            chips.allSatisfy { $0.frame.minY >= narrow.maxY },
            "a chip sits beside the title: title \(narrow), chips \(chips.map(\.frame))")
    }

    /// How many rows `chips` sit on: frames whose tops differ by more than
    /// ``tolerance`` are on different rows.
    private func rows(of chips: [XCUIElement]) -> Int {
        let tops = chips.map(\.frame.minY).sorted()
        return zip(tops, tops.dropFirst()).filter { $1 - $0 > Self.tolerance }.count + 1
    }
}
