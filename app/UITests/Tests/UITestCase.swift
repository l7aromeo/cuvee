import CuveeIdentifiers
import XCTest

/// Launches the app under test on sample data, never the real engine: the
/// app at the path in `CUVEE_APP`, which `just ui-test` sets to the
/// build/Cuvee.app `just bundle` made.
@MainActor
class UITestCase: XCTestCase {
    /// How long an element may take to appear: a launch, a sample run's
    /// steps, or a sheet's failed load.
    static let timeout: TimeInterval = 30

    override func setUp() async throws {
        continueAfterFailure = false
    }

    /// Launches the app with `--sample` and `arguments`, and quits it when
    /// the test ends. Fails, rather than skipping, when `CUVEE_APP` names no
    /// app, so a run that tested nothing never reads as passed.
    func launch(_ arguments: [String] = []) throws -> XCUIApplication {
        let path = try XCTUnwrap(
            ProcessInfo.processInfo.environment["CUVEE_APP"],
            "CUVEE_APP names no app; run the UI tests with `just ui-test`")
        let app = XCUIApplication(url: URL(filePath: path))
        // Restored windows would carry one test's state into the next.
        app.launchArguments = ["--sample"] + arguments + ["-ApplePersistenceIgnoreState", "YES"]
        app.launch()
        addTeardownBlock { @MainActor in app.terminate() }
        return app
    }
}

extension UITestCase {
    /// Every runner of the typical sample, as the sidebar lists it.
    static let typicalRunners = ["CrossOver Preview", "Yaagl OS", "Yaagl ZZZ OS"]
    /// How far each scroll moves a runner's page to bring an element into
    /// view: under a row's height, so no row is scrolled past.
    static let intoViewStep: CGFloat = 40
    /// How many scrolls it takes at most to bring the lowest element of
    /// the longest sample page into view, and as many to turn round once.
    static let intoViewTries = 60
    /// Opens the window at its minimum size, which fits any screen: a UI
    /// test's drag of the window's edge does not resize it, and a window
    /// that opens at its default size on a small screen, such as CI's,
    /// already fills the screen's width.
    static let atMinimum = "--sample-window=minimum"

    /// Launches the app with `arguments` and waits until the sidebar lists
    /// each of `runners`. Rows below them, Activity among them, move down as
    /// the runners come in, and a click aimed before then lands on another
    /// row.
    func launchListed(_ arguments: [String] = [], runners: [String] = typicalRunners) throws -> XCUIApplication {
        let app = try launch(arguments)
        for name in runners {
            XCTAssertTrue(app.buttons.labeled(name).waitForExistence(timeout: Self.timeout), "no sidebar row \(name)")
        }
        return app
    }

    /// The switch of a row on the runner's page by its identifier; of a
    /// bottle's, the first such bottle's.
    func rowSwitch(_ identifier: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any).identified(identifier)
    }

    /// Opens `runner`'s page and turns its GPU identity on.
    func turnOnGPUIdentity(of runner: String, in app: XCUIApplication) throws {
        app.buttons.labeled(runner).click()
        let toggle = rowSwitch(AccessibilityID.identitySwitch, in: app)
        XCTAssertTrue(toggle.waitForExistence(timeout: Self.timeout))
        XCTAssertEqual(toggle.value as? Int, 0, "\(runner)'s GPU identity is on already")
        clickInView(toggle, in: app)
        XCTAssertTrue(wait { toggle.value as? Int == 1 }, "the switch did not turn on")
    }

    /// Opens `runner`'s page, whose GPU identity is on and whole, and queues
    /// doing it again from its info.
    func patchGPUIdentityAgain(of runner: String, in app: XCUIApplication) throws {
        app.buttons.labeled(runner).click()
        queueAgain(from: app.buttons.labeled("About GPU identity"), by: "Patch Again", in: app)
        XCTAssertTrue(
            app.buttons.labeled("Undo GPU identity").waitForExistence(timeout: Self.timeout), "nothing was queued")
    }

    /// Queues doing a row that is on and whole again, by the button that the
    /// text behind its `info` button ends with.
    func queueAgain(from info: XCUIElement, by button: String, in app: XCUIApplication) {
        XCTAssertTrue(info.waitForExistence(timeout: Self.timeout))
        clickInView(info, in: app)
        let again = app.buttons.identified(AccessibilityID.rowAgain)
        XCTAssertTrue(again.waitForExistence(timeout: Self.timeout), "the info does not offer to do it again")
        XCTAssertEqual(again.label, button)
        again.click()
        XCTAssertTrue(again.waitForNonExistence(timeout: Self.timeout), "the info stays open")
    }

    /// Scrolls the runner's page until `element` lies wholly in it, then
    /// clicks it. XCUITest on macOS clicks where an element is laid out
    /// without scrolling to it, so a click on one below the page's visible
    /// part lands on what covers that point, such as the footer. Its
    /// `isHittable` is no check of this: it holds for an element scrolled
    /// out of the page's view too.
    func clickInView(_ element: XCUIElement, in app: XCUIApplication) {
        let page = app.scrollViews.identified(AccessibilityID.runnerPage)
        XCTAssertTrue(page.waitForExistence(timeout: Self.timeout), "no runner page to scroll")
        // Which way a scroll's delta moves the page is the system's to say;
        // a scroll that moves the element further off turns it round.
        var step = element.frame.maxY > page.frame.maxY ? -Self.intoViewStep : Self.intoViewStep
        for _ in 0..<Self.intoViewTries where !page.frame.contains(element.frame) {
            let before = abs(element.frame.midY - page.frame.midY)
            page.scroll(byDeltaX: 0, deltaY: step)
            if abs(element.frame.midY - page.frame.midY) > before { step = -step }
        }
        XCTAssertTrue(page.frame.contains(element.frame), "\(element) stays out of the page's view")
        element.click()
    }

    /// Waits until `condition` holds, for what no wait of an element covers,
    /// such as a frame or a value.
    func wait(until condition: () -> Bool, timeout: TimeInterval = UITestCase.timeout) -> Bool {
        Self.poll(for: timeout, until: condition)
    }

    /// Whether `condition` holds within `timeout`: looks at once, then again
    /// every tenth of a second.
    static func poll(for timeout: TimeInterval, until condition: () -> Bool) -> Bool {
        let end = Date.now.addingTimeInterval(timeout)
        while Date.now < end {
            if condition() { return true }
            RunLoop.current.run(until: Date.now.addingTimeInterval(0.1))
        }
        return condition()
    }
}

/// XCTest's own waits of these names look for the first time after a second.
/// Most of what a test waits for is there by then, so they took half of a
/// run's time. These look at once, and stand in for them in every test.
@MainActor
extension XCUIElement {
    /// Waits until the element is there and stands still: two looks in a row
    /// find it in one place. A click aimed at an element that a sheet or a
    /// growing list still moves lands beside it.
    func waitForExistence(timeout: TimeInterval) -> Bool {
        var last: CGRect?
        return UITestCase.poll(for: timeout) {
            let now = exists ? (try? snapshot().frame) : nil
            defer { last = now }
            return now != nil && now == last
        }
    }

    /// Waits until the element is gone.
    func waitForNonExistence(timeout: TimeInterval) -> Bool {
        UITestCase.poll(for: timeout) { !exists }
    }
}

extension XCUIElementQuery {
    /// The first element whose label is exactly `label`: a button's or a
    /// switch's name.
    func labeled(_ label: String) -> XCUIElement {
        matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    /// The first element whose title is exactly `title`: a button macOS
    /// adds to an alert itself, such as a confirmation's Cancel, has a title
    /// and no label.
    func titled(_ title: String) -> XCUIElement {
        matching(NSPredicate(format: "title == %@", title)).firstMatch
    }

    /// The first element that shows exactly `text`. On macOS a static
    /// text's words are its value, not its label.
    func showing(_ text: String) -> XCUIElement {
        matching(NSPredicate(format: "value == %@", text)).firstMatch
    }

    /// The first element whose shown text holds `text`, for a text longer
    /// than what a test checks of it, such as a run's log.
    func containing(_ text: String) -> XCUIElement {
        matching(NSPredicate(format: "value CONTAINS %@", text)).firstMatch
    }

    /// The first element of any kind with `identifier`.
    func identified(_ identifier: String) -> XCUIElement {
        matching(identifier: identifier).firstMatch
    }
}
