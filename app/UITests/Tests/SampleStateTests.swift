import Foundation
import XCTest

/// Sample mode changes nothing of the app's own state on the Mac: the app
/// run on the Mac shares its defaults, so a sample window resized or
/// narrowed would otherwise open that one as the sample left it.
final class SampleStateTests: UITestCase {
    /// The app's bundle identifier, whose defaults the Mac's own run reads.
    static let domain = "com.cuvee" as CFString
    /// A key the test writes to those defaults and reads back, to prove it
    /// sees them: a runner that could not would read nothing before and
    /// after, and pass whatever the app wrote. Removed when the test ends.
    static let probe = "CuveeUITestsProbe" as CFString
    /// How far up and left the window's lower right corner is dragged.
    static let resize: CGFloat = 120
    /// How far in from the window's lower right corner the drag starts, to
    /// land on its resize edge rather than outside the window.
    static let cornerInset: CGFloat = 3
    /// How long the corner is held before the drag, for the window to take
    /// it as a resize.
    static let hold: TimeInterval = 0.2

    func testAResizedSampleWindowLeavesTheAppsDefaultsAsTheyWere() throws {
        let mark = UUID().uuidString
        addTeardownBlock { @MainActor in Self.write(nil) }
        Self.write(mark as CFString)
        XCTAssertEqual(
            Self.defaults()[Self.probe as String] as? String, mark, "cannot read \(Self.domain)'s defaults")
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

        let after = Self.defaults()
        let changed = Set(before.keys).union(after.keys).filter {
            (before[$0] as? NSObject) != (after[$0] as? NSObject)
        }
        XCTAssertEqual(changed, [], "sample mode changed \(Self.domain)'s defaults")
    }

    /// The app's defaults as saved, read again rather than from a cache.
    private static func defaults() -> [String: Any] {
        CFPreferencesAppSynchronize(domain)
        return UserDefaults.standard.persistentDomain(forName: domain as String) ?? [:]
    }

    /// Sets the probe key to `value`, or removes it for nil, and saves.
    private static func write(_ value: CFString?) {
        CFPreferencesSetAppValue(probe, value, domain)
        CFPreferencesAppSynchronize(domain)
    }
}
