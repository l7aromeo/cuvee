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

/// How long the test waits for the page to load, and then to show its form.
/// Far beyond the second or two either takes, so a machine busy with other
/// work (mutation testing runs several builds at once) only slows the test;
/// it fails only when the page never loads or never draws.
private let patience: Duration = .seconds(60)
/// How often the test asks again while it waits.
private let pollInterval: Duration = .milliseconds(150)

/// Whether `condition` holds within ``patience``, asked every
/// ``pollInterval``. A bounded wait, unlike `until`: what a web page has run
/// or drawn can only be asked for, and nothing tells when it changes.
@MainActor private func eventually(_ condition: () async -> Bool) async throws -> Bool {
    let started = ContinuousClock.now
    while ContinuousClock.now - started < patience {
        if await condition() { return true }
        try await Task.sleep(for: pollInterval)
    }
    return false
}

/// What `webView` shows now, or nil while WebKit cannot take a snapshot.
@MainActor private func snapshot(of webView: WKWebView) async -> CGImage? {
    let image = try? await webView.takeSnapshot(configuration: nil)
    return image?.cgImage(forProposedRect: nil, context: nil, hints: nil)
}

/// A page that stays blank until its script draws a form, the way Apple's
/// sign-in widget does, loaded from a string: no network. The test runs that
/// script itself once it has seen the page blank, rather than on a timer, so
/// every snapshot before it must read as blank and one after it as drawn,
/// however slow the machine. The window stays off screen and never becomes
/// key, so it cannot take typing.
@Test @MainActor func aPageThatDrawsLateCountsOnlyOnceDrawn() async throws {
    let html = """
        <html><body style="margin:0;background:#fff">
        <script>
        function draw() { document.body.innerHTML =
          '<h1 style="font:40px sans-serif;margin:80px 40px">Sign in</h1>' +
          '<div style="margin:40px;height:40px;border:2px solid #000"></div>' +
          '<p style="font:16px sans-serif;margin:40px">Some text under the field, as long as a line.</p>'; }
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
    // Loaded once its script has run and defined draw().
    let loaded = try await eventually {
        (try? await webView.evaluateJavaScript("typeof draw")) as? String == "function"
    }
    try #require(loaded, "the page never loaded")
    var blank: CGImage?
    let snapped = try await eventually {
        blank = await snapshot(of: webView)
        return blank != nil
    }
    try #require(snapped, "no snapshot of the page could be taken")
    #expect(!PagePaint.hasContent(try #require(blank)), "the page counted as drawn before it drew")

    _ = try await webView.evaluateJavaScript("draw()")
    let drawn = try await eventually {
        await snapshot(of: webView).map(PagePaint.hasContent) == true
    }
    #expect(drawn, "the page was never seen drawn")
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
