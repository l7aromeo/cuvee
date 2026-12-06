import AppKit
import XCTest

/// Sample mode changes nothing of the app's own state on the Mac: the app
/// run on the Mac shares its defaults, so a sample window resized or
/// narrowed would otherwise open that one as the sample left it.
final class SampleStateTests: UITestCase {
    /// The app's bundle identifier, whose defaults the Mac's own run reads.
    static let domain = "com.cuvee" as CFString
    /// A key the test writes to those defaults and reads back, to prove it
    /// sees them: a runner that could not would read nothing before and
    /// after, and pass whatever the app wrote. The runner is sandboxed, and
    /// only CuveeUITests.entitlements makes these the app's own defaults
    /// rather than a copy in its container. Removed when the test ends.
    static let probe = "CuveeUITestsProbe" as CFString
    /// Where AppKit keeps the main window's frame in those defaults.
    static let frameKey = "NSWindow Frame main" as CFString
    /// The frame the test saves there before the launch, in points: above
    /// the window's minimum and below any screen's full size, so a window
    /// that reads it opens smaller than Zoom makes it, and saving the
    /// zoomed frame always changes the key.
    static let seededSize = CGSize(width: 900, height: 700)
    /// How far the seeded frame sits in from the screen's top left corner.
    static let seededInset: CGFloat = 40

    func testAResizedSampleWindowLeavesTheAppsDefaultsAsTheyWere() throws {
        let mark = UUID().uuidString
        let frame = Self.defaults()[Self.frameKey as String] as? String
        addTeardownBlock { @MainActor in
            Self.write(nil, to: Self.probe)
            Self.write(frame as CFString?, to: Self.frameKey)
        }
        Self.write(mark as CFString, to: Self.probe)
        Self.write(try Self.seededFrame(), to: Self.frameKey)
        XCTAssertEqual(
            Self.defaults()[Self.probe as String] as? String, mark, "cannot read \(Self.domain)'s defaults")
        let before = Self.defaults()

        let app = try launchListed()
        app.buttons.labeled("Narrow Sidebar").click()
        let window = app.windows.firstMatch
        let opened = window.frame
        // Window > Zoom resizes it on any screen it is smaller than, and
        // needs no hit on its resize edge, which a rounded corner moves.
        app.menuBars.menuBarItems["Window"].click()
        app.menuItems["Zoom"].click()
        XCTAssertTrue(wait { window.frame != opened }, "the window did not resize from \(opened)")
        // Quit as a person would: AppKit saves what it keeps of a window
        // on the way out, and the defaults are read only once it is gone.
        app.typeKey("q", modifierFlags: .command)
        XCTAssertTrue(app.wait(for: .notRunning, timeout: Self.timeout), "the app did not quit")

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

    /// Sets `key` to `value`, or removes it for nil, and saves.
    private static func write(_ value: CFString?, to key: CFString) {
        CFPreferencesSetAppValue(key, value, domain)
        CFPreferencesAppSynchronize(domain)
    }

    /// A frame of `seededSize` near the main screen's top left corner, as
    /// AppKit itself saves one: a window that is never shown is placed
    /// there and asked for its descriptor, which also names the screen.
    private static func seededFrame() throws -> CFString {
        let screen = try XCTUnwrap(NSScreen.main, "no screen to place the window on").visibleFrame
        let frame = CGRect(
            x: screen.minX + seededInset, y: screen.maxY - seededInset - seededSize.height,
            width: seededSize.width, height: seededSize.height)
        let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: true)
        window.setFrame(frame, display: false)
        return window.frameDescriptor as CFString
    }
}
