import Foundation
import XCTest

/// Sample mode changes nothing of the app's own state on the Mac: the app
/// run on the Mac shares its defaults, so a sample window resized or
/// narrowed would otherwise open that one as the sample left it.
final class SampleStateTests: UITestCase {
    /// The app's bundle identifier, whose defaults the Mac's own run reads.
    static let domain = "com.cuvee"
    /// How far up and left the window's lower right corner is dragged.
    static let resize: CGFloat = 120
    /// How far in from the window's lower right corner the drag starts, to
    /// land on its resize edge rather than outside the window.
    static let cornerInset: CGFloat = 3
    /// How long the corner is held before the drag, for the window to take
    /// it as a resize.
    static let hold: TimeInterval = 0.2

    func testAResizedSampleWindowLeavesTheAppsDefaultsAsTheyWere() throws {
        let before = Self.defaults()
        let app = try launchListed()
        app.buttons.labeled("Narrow Sidebar").click()
        let window = app.windows.firstMatch
        let frame = window.frame
        let corner = window.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 1))
            .withOffset(CGVector(dx: -Self.cornerInset, dy: -Self.cornerInset))
        corner.press(
            forDuration: Self.hold, thenDragTo: corner.withOffset(CGVector(dx: -Self.resize, dy: -Self.resize)))
        XCTAssertTrue(wait { window.frame != frame }, "the window did not resize")
        // Quitting is when AppKit saves what it keeps of a window.
        app.terminate()
        XCTAssertEqual(Self.defaults(), before, "sample mode changed \(Self.domain)'s defaults")
    }

    /// The app's defaults as saved, read again rather than from a cache.
    private static func defaults() -> NSDictionary {
        CFPreferencesAppSynchronize(domain as CFString)
        return (UserDefaults.standard.persistentDomain(forName: domain) ?? [:]) as NSDictionary
    }
}
