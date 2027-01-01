import AppKit
import XCTest

/// The text of a gold button, which macOS's own prominent buttons write in white.
final class GoldButtonTests: UITestCase {
    /// The least contrast text needs to be read, by WCAG's level AA. White on
    /// Cuvee's gold has less, the dark text more.
    static let readable = 4.5
    /// How far inside its frame, as a part of its size, a button shows nothing
    /// but its fill and its text.
    static let inside: CGFloat = 0.25
    /// How much more red than blue the fill has at least when it is gold; grey
    /// has as much of both.
    static let goldness = 1.2

    func testApplysTextCanBeRead() throws {
        let app = try launchListed()
        try turnOnGPUIdentity(of: PlanFlowTests.unpatched, in: app)
        let apply = app.buttons.labeled("Apply")
        XCTAssertTrue(wait(until: { apply.isEnabled }), "Apply stays off")
        let colours = try coloursInside(apply)
        // The text covers less than half of it.
        let fill = colours[colours.count / 2]
        XCTAssertGreaterThan(fill.redComponent, fill.blueComponent * Self.goldness, "Apply is not gold")
        let contrast = colours.map { contrast(of: $0, on: fill) }.max() ?? 0
        XCTAssertGreaterThanOrEqual(contrast, Self.readable)
    }

    /// The colours the screen shows inside `button`, from dark to light.
    private func coloursInside(_ button: XCUIElement) throws -> [NSColor] {
        let picture = try XCTUnwrap(NSBitmapImageRep(data: button.screenshot().pngRepresentation))
        let whole = CGRect(x: 0, y: 0, width: picture.pixelsWide, height: picture.pixelsHigh)
        let inner = whole.insetBy(dx: whole.width * Self.inside, dy: whole.height * Self.inside).integral
        var colours: [NSColor] = []
        for x in Int(inner.minX)..<Int(inner.maxX) {
            for y in Int(inner.minY)..<Int(inner.maxY) {
                colours.append(try XCTUnwrap(picture.colorAt(x: x, y: y)?.usingColorSpace(.sRGB)))
            }
        }
        return colours.sorted { luminance(of: $0) < luminance(of: $1) }
    }

    /// WCAG's contrast ratio of two colours: 1 for the same, 21 for black on
    /// white.
    private func contrast(of text: NSColor, on fill: NSColor) -> Double {
        let (one, other) = (luminance(of: text), luminance(of: fill))
        return (max(one, other) + 0.05) / (min(one, other) + 0.05)
    }

    /// WCAG's relative luminance of an sRGB colour.
    private func luminance(of colour: NSColor) -> Double {
        func linear(_ part: CGFloat) -> Double {
            part <= 0.04045 ? part / 12.92 : pow((part + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * linear(colour.redComponent) + 0.7152 * linear(colour.greenComponent)
            + 0.0722 * linear(colour.blueComponent)
    }
}
