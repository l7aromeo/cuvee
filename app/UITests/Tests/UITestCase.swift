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

extension XCUIElementQuery {
    /// The first element whose label is exactly `label`: a button's or a
    /// checkbox's name.
    func labeled(_ label: String) -> XCUIElement {
        matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    /// The first element that shows exactly `text`. On macOS a static
    /// text's words are its value, not its label.
    func showing(_ text: String) -> XCUIElement {
        matching(NSPredicate(format: "value == %@", text)).firstMatch
    }
}
