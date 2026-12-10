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
    /// The window's minimum width, which the app asks for.
    static let minimumWidth: CGFloat = 860
    /// Opens the window at its minimum size: a UI test's drag of the
    /// window's corner does not resize it.
    static let atMinimum = "--sample-window=minimum"
    /// How far two frames may differ and still be the same: the window's
    /// scale rounds them.
    static let tolerance: CGFloat = 2

    func testTheChipsWrapUnderTheTitleWhichKeepsOneLine() throws {
        // The title at the window's default size, wide enough for it on any
        // screen.
        let wide = try launchListed()
        let line = try card(in: wide).title.frame
        wide.terminate()

        // As narrow as the window goes. A small screen, such as CI's, may
        // wrap the chips at the default size already, so only how they sit
        // at the minimum is checked.
        let app = try launchListed([Self.atMinimum])
        let (title, chips) = try card(in: app)
        let window = app.windows.firstMatch
        XCTAssertEqual(
            window.frame.width, Self.minimumWidth, accuracy: Self.tolerance,
            "the window did not open at its minimum width")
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

    /// Opens the runner's page and waits for the card's title and each
    /// layer's chip.
    private func card(in app: XCUIApplication) throws -> (title: XCUIElement, chips: [XCUIElement]) {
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
        return (title, chips)
    }

    /// How many rows `chips` sit on: frames whose tops differ by more than
    /// ``tolerance`` are on different rows.
    private func rows(of chips: [XCUIElement]) -> Int {
        let tops = chips.map(\.frame.minY).sorted()
        return zip(tops, tops.dropFirst()).filter { $1 - $0 > Self.tolerance }.count + 1
    }
}
