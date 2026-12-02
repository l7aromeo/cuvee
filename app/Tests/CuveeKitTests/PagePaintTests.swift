import AppKit
import CoreGraphics
import Testing
import WebKit

@testable import CuveeKit

// The loading signal of the sign-in sheet: a page counts as shown once its
// snapshot holds more than its background colour.

/// A width × height image filled with `background`, with each of `marks`
/// filled with `ink`.
private func image(
    width: Int = 560, height: Int = 680, background: CGColor, marks: [CGRect] = [],
    ink: CGColor = CGColor(gray: 0, alpha: 1)
) -> CGImage {
    let context = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    context.setFillColor(background)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    context.setFillColor(ink)
    for mark in marks { context.fill(mark) }
    return context.makeImage()!
}

private let white = CGColor(gray: 1, alpha: 1)
private let darkPage = CGColor(red: 0.12, green: 0.12, blue: 0.12, alpha: 1)

@Test func blankPagesAreNotContent() {
    #expect(!PagePaint.hasContent(image(background: white)))
    #expect(!PagePaint.hasContent(image(background: darkPage)))
}

@Test func aFormIsContent() {
    // A heading, a text field and a button, roughly where Apple puts them.
    let form = [
        CGRect(x: 150, y: 560, width: 260, height: 20),
        CGRect(x: 40, y: 440, width: 480, height: 4),
        CGRect(x: 40, y: 300, width: 480, height: 36),
    ]
    #expect(PagePaint.hasContent(image(background: white, marks: form)))
}

/// Content that matches the background on some channels and not others
/// (magenta on white shares red and blue) still counts: one channel that
/// differs is enough.
@Test func colouredContentCountsWhenOnlyOneChannelDiffers() {
    let form = [
        CGRect(x: 150, y: 560, width: 260, height: 20),
        CGRect(x: 40, y: 300, width: 480, height: 36),
    ]
    let magenta = CGColor(red: 1, green: 0, blue: 1, alpha: 1)
    #expect(PagePaint.hasContent(image(background: white, marks: form, ink: magenta)))
}

@Test func aLogoAloneIsNotContent() {
    #expect(!PagePaint.hasContent(image(background: white, marks: [CGRect(x: 16, y: 640, width: 20, height: 24)])))
}

/// A page that stays blank, then draws a form from script after a delay, the
/// way Apple's sign-in widget does, loaded from a string: no network. The
/// window stays off screen and never becomes key, so it cannot take typing.
@Test @MainActor func aPageThatDrawsLateCountsOnlyOnceDrawn() async throws {
    let delayMilliseconds = 1500
    let html = """
        <html><body style="margin:0;background:#fff">
        <script>
        setTimeout(() => { document.body.innerHTML =
          '<h1 style="font:40px sans-serif;margin:80px 40px">Sign in</h1>' +
          '<div style="margin:40px;height:40px;border:2px solid #000"></div>' +
          '<p style="font:16px sans-serif;margin:40px">Some text under the field, as long as a line.</p>'; },
          \(delayMilliseconds));
        </script></body></html>
        """
    let webView = WKWebView(
        frame: CGRect(x: 0, y: 0, width: 560, height: 680),
        configuration: {
            let configuration = WKWebViewConfiguration()
            configuration.websiteDataStore = .nonPersistent()
            return configuration
        }())
    let window = NSWindow(
        contentRect: CGRect(x: -20_000, y: -20_000, width: 560, height: 680), styleMask: [.borderless],
        backing: .buffered, defer: false)
    window.contentView = webView
    window.orderBack(nil)
    defer { window.orderOut(nil) }

    webView.loadHTMLString(html, baseURL: nil)
    let started = ContinuousClock.now
    var sawBlank = false
    var drawnAfter: Duration?
    while ContinuousClock.now - started < .seconds(10) {
        try await Task.sleep(for: .milliseconds(150))
        guard let snapshot = try? await webView.takeSnapshot(configuration: nil),
            let cgImage = snapshot.cgImage(forProposedRect: nil, context: nil, hints: nil)
        else { continue }
        if PagePaint.hasContent(cgImage) {
            drawnAfter = ContinuousClock.now - started
            break
        }
        sawBlank = true
    }
    #expect(sawBlank, "the page was never seen blank")
    let drawn = try #require(drawnAfter, "the page was never seen drawn")
    #expect(drawn >= .milliseconds(delayMilliseconds - 200))
    #expect(!window.isKeyWindow)
}

@Test @MainActor func signInFrameHostsAreLoggedOncePerHost() {
    let model = AppModel(
        engine: PreviewEngine(scenario: .empty, stepDelay: .zero), sessionStore: MemorySessionStore(),
        isSampleData: true)
    model.noteSignInFrameHost("idmsa.apple.com")
    model.noteSignInFrameHost("IDMSA.apple.com")
    model.noteSignInFrameHost("appleid.cdn-apple.com")
    #expect(model.signInFrameHosts == ["idmsa.apple.com", "appleid.cdn-apple.com"])
    #expect(
        model.log.map(\.text) == [
            "Sign-in page loaded a frame from idmsa.apple.com",
            "Sign-in page loaded a frame from appleid.cdn-apple.com",
        ])
}
