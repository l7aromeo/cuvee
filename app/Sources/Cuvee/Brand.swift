import AppKit
import CuveeKit
import SwiftUI

/// The brand's colours, each for dark and light and for Increase Contrast.
/// Gold is the only accent; everything else is graphite or paper and ink.
enum Palette {
    /// The page behind the content: opaque, so text keeps its contrast,
    /// and a shade lighter than the tinted glass, so the two read apart
    /// without a line.
    static let page = dynamic(dark: 0x14161C, light: 0xF4F0E8)
    /// A card on the page.
    static let card = dynamic(dark: 0x1B1E26, light: 0xFBF8F2)
    /// Laid lightly over the system's blur around the page, so the glass
    /// reads a little darker (or warmer) than the bare material while the
    /// wallpaper's colour still comes through.
    static let glassTint = dynamic(dark: 0x0E1015, light: 0xE9E4D9)
    /// Body text.
    static let ink = dynamic(dark: 0xF2F0EB, light: 0x16181E)
    /// Secondary text; brighter (or darker) under Increase Contrast.
    static let secondaryInk = dynamic(dark: 0x9AA0AE, light: 0x5C6270, contrastDark: 0xC9CDD6, contrastLight: 0x3A3F4A)
    /// The accent: selection, queued state, the primary button.
    static let gold = dynamic(dark: 0xF2BE5C, light: 0xF2BE5C)
    /// Gold for text and symbols, dark enough to read on paper.
    static let goldInk = dynamic(dark: 0xF2BE5C, light: 0x8A5F12, contrastLight: 0x6B4706)
    /// A state Cuvee cannot work with, such as a build it does not support:
    /// yellow, dark enough on paper to read (4.7:1 on the page, 8:1 under
    /// Increase Contrast), where the system's yellow is 1.3:1.
    static let cautionInk = dynamic(dark: 0xFFD60A, light: 0x8A6400, contrastLight: 0x5E4400)
    /// Text on a gold fill.
    static let onGold = Color(nsColor: NSColor(srgbHex: 0x0E1015))
    /// The faint line between rows inside a card: inset from both edges,
    /// never edge to edge, and barely there; tone separates everything
    /// else.
    static let separator = dynamic(
        dark: 0xFFFFFF, light: 0x000000, alphaDark: 0.06, alphaLight: 0.07, contrastAlpha: 0.30)

    private static func dynamic(
        dark: UInt32, light: UInt32, contrastDark: UInt32? = nil, contrastLight: UInt32? = nil,
        alphaDark: CGFloat = 1, alphaLight: CGFloat = 1, contrastAlpha: CGFloat? = nil
    ) -> Color {
        Color(
            nsColor: NSColor(name: nil) { appearance in
                let match = appearance.bestMatch(from: [
                    .darkAqua, .aqua, .accessibilityHighContrastDarkAqua, .accessibilityHighContrastAqua,
                ])
                switch match {
                case .accessibilityHighContrastDarkAqua:
                    return NSColor(srgbHex: contrastDark ?? dark, alpha: contrastAlpha ?? alphaDark)
                case .accessibilityHighContrastAqua:
                    return NSColor(srgbHex: contrastLight ?? light, alpha: contrastAlpha ?? alphaLight)
                case .darkAqua:
                    return NSColor(srgbHex: dark, alpha: alphaDark)
                default:
                    return NSColor(srgbHex: light, alpha: alphaLight)
                }
            })
    }
}

extension NSColor {
    /// A colour from a 0xRRGGBB value in sRGB, as the brand writes them.
    convenience init(srgbHex hex: UInt32, alpha: CGFloat = 1) {
        self.init(
            srgbRed: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
            blue: CGFloat(hex & 0xFF) / 255, alpha: alpha)
    }
}

/// The window target's own resources: the app icon. Found without
/// SwiftPM's `Bundle.module`, which stops the app when its bundle is
/// missing; a missing resource here only loses the icon.
enum BrandResources {
    /// The bundle SwiftPM writes the target's resources into: beside the
    /// executable under `swift run`, in Contents/Resources in the app.
    private static let bundleName = "Cuvee_Cuvee.bundle"

    /// A resource file by name, extension and folder, or nil.
    static func url(_ name: String, _ ext: String, in folder: String) -> URL? {
        let places = [
            Bundle.main.resourceURL, Bundle.main.bundleURL, Bundle.main.executableURL?.deletingLastPathComponent(),
        ]
        for place in places.compactMap({ $0 }) {
            // Bundle finds the file whether the resource bundle is flat or
            // has a Contents/Resources folder, as builds differ.
            if let bundle = Bundle(url: place.appending(path: bundleName)),
                let url = bundle.url(forResource: name, withExtension: ext, subdirectory: folder)
            {
                return url
            }
        }
        return nil
    }

    /// Cuvee's icon, rendered from assets/brand/AppIcon.icon, for a run
    /// outside an app bundle, where macOS would show a generic one.
    static var appIcon: NSImage? {
        url("AppIcon", "png", in: "Icon").flatMap(NSImage.init(contentsOf:))
    }
}

/// The wordmark beside the icon: the system font at display size, so the
/// name reads as part of the same type as everything else.
enum Wordmark {
    /// Sized to sit level with the 30 pt icon.
    static let font = Font.system(size: 22, weight: .semibold)
    /// A little tighter than the font's own, as for page titles.
    static let tracking: CGFloat = -0.3
}

/// The app's own icon, as macOS shows it in the Dock; not a redrawn copy.
/// Outside an app bundle macOS has only a generic icon, so Cuvee's comes
/// from its resources there.
struct AppIconImage: View {
    let size: CGFloat

    @MainActor private static let image: NSImage =
        Bundle.main.bundleURL.pathExtension == "app"
        ? NSApp.applicationIconImage : (BrandResources.appIcon ?? NSApp.applicationIconImage)

    var body: some View {
        Image(nsImage: Self.image)
            .resizable()
            .interpolation(.high)
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// How much of the graphite tint covers the system's blur: light, so the
/// wallpaper's colour clearly comes through, blurred, only a touch darker
/// than the bare material. `--glass-tint=<0…1>` overrides it, to tune it
/// by eye against a bright wallpaper and a dark one.
@MainActor let glassTintOpacity: Double = LaunchArguments.current.glassTint ?? 0.30

/// The tint over the system's blur: graphite at ``glassTintOpacity``, solid
/// under Reduce Transparency or Increase Contrast. The blur is always the
/// system's; only the tint is Cuvee's.
struct GlassTint: View {
    @Environment(\.accessibilityReduceTransparency) private var reducesTransparency
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        Palette.glassTint.opacity(reducesTransparency || contrast == .increased ? 1 : glassTintOpacity)
    }
}

/// The window's glass, behind the sidebar, the title bar and around the
/// page: the system's behind-window material, as macOS gives sidebars,
/// under the graphite tint.
struct WindowGlass: View {
    var body: some View {
        ZStack {
            BehindWindowMaterial()
            GlassTint()
        }
    }
}

/// AppKit's behind-window vibrancy, the material macOS gives sidebars.
private struct BehindWindowMaterial: NSViewRepresentable {
    func makeNSView(context: Context) -> NSVisualEffectView {
        let view = NSVisualEffectView()
        view.blendingMode = .behindWindow
        view.material = .sidebar
        view.state = .followsWindowActiveState
        return view
    }

    func updateNSView(_ view: NSVisualEffectView, context: Context) {}
}

/// The one primary button: gold, with dark text. Liquid Glass where the
/// system has it.
struct PrimaryButtonStyle: PrimitiveButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        let button = Button(role: configuration.role, action: configuration.trigger) {
            configuration.label.modifier(OnGold())
        }
        .tint(Palette.gold)
        if #available(macOS 26.0, *) {
            button.buttonStyle(.glassProminent)
        } else {
            button.buttonStyle(.borderedProminent)
        }
    }
}

/// The text on a gold button. The system's prominent styles write in white over
/// a colour given to the button as a whole, so the text has its own. The
/// system's stays on a button that is off, which it fades, and in a window that
/// is not in front, where it makes the button grey.
private struct OnGold: ViewModifier {
    @Environment(\.isEnabled) private var isEnabled
    @Environment(\.appearsActive) private var appearsActive

    func body(content: Content) -> some View {
        if isEnabled && appearsActive {
            content.foregroundStyle(Palette.onGold)
        } else {
            content
        }
    }
}

extension View {
    func primaryButton() -> some View { buttonStyle(PrimaryButtonStyle()) }
}

/// The faint line between two rows of a card, inset from both edges.
struct RowSeparator: View {
    /// How far the line stays from each edge of the card.
    static let inset: CGFloat = 16

    var body: some View {
        Rectangle()
            .fill(Palette.separator)
            .frame(height: 1)
            .padding(.horizontal, Self.inset)
            .accessibilityHidden(true)
    }
}

/// The page's panel: a rounded sheet laid on the glass with continuous
/// corners and no stroke, so the page and the glass read apart by tone.
enum PanelMetrics {
    /// The panel's corner radius.
    static let cornerRadius: CGFloat = 12
    /// Glass showing between the panel and the window's top and right
    /// edges.
    static let margin: CGFloat = 8
    /// How far the page's content sits in from the panel's edges.
    static let contentInset: CGFloat = 24
    /// Room between a runner's notes and the panel's foot: enough
    /// that the card reads as floating, not docked to the footer.
    static let notesGap: CGFloat = 12
    /// Room inside the notes card, as inside a run's card in Activity.
    static let notesPadding: CGFloat = 14
    /// Room between the title bar and a page's title: small, so the title
    /// sits close under the toolbar's row.
    static let titleGap: CGFloat = 4
    /// The widest a page's column grows. Wider, a row's badge and Restore
    /// sit too far from its title to read as one line and a sentence runs
    /// past a comfortable length, so a wider page centres the column.
    static let columnWidth: CGFloat = 820
}

extension View {
    /// Lays the view in the page's column: as wide as the page up to
    /// ``PanelMetrics/columnWidth``, and centred in a wider one.
    func pageColumn() -> some View {
        frame(maxWidth: PanelMetrics.columnWidth, alignment: .leading).frame(maxWidth: .infinity)
    }

    /// Measures the width this ScrollView content lays out in into `slot`.
    /// Apply it to the content after ``pageColumn()``.
    func measuresScrolledColumn(into slot: Binding<ScrollerSlot>) -> some View {
        onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: {
            slot.wrappedValue.content = $0
        }
    }

    /// Measures this ScrollView's own width into `slot`.
    func measuresScrollView(into slot: Binding<ScrollerSlot>) -> some View {
        onGeometryChange(for: CGFloat.self) {
            $0.size.width
        } action: {
            slot.wrappedValue.scrollView = $0
        }
    }
}

/// How much narrower a page's scrolled column lays out than its scroll
/// view: the slot a legacy scroller takes beside the content (a mouse
/// connected, or "Show scroll bars: Always"), zero under overlay scrollers.
/// ``TrackFreeScroller`` draws no track there, but AppKit still narrows the
/// content by it, so what a page lays outside its scroll view, such as its
/// header or the notes over its foot, pads its trailing edge by
/// ``width`` to centre in the same column.
struct ScrollerSlot: Equatable {
    var scrollView: CGFloat = 0
    var content: CGFloat = 0

    /// The slot's width; zero until both widths are measured.
    var width: CGFloat { content > 0 && scrollView > content ? scrollView - content : 0 }
}

/// The page's type: the system font, set a step larger and looser than
/// macOS's 13 pt body so a page reads at a glance, with grey kept for
/// metadata and a row's one secondary line.
enum PageType {
    /// Row titles and the page's sentences.
    static let body = Font.system(size: 14)
    /// Extra room between a sentence's lines, for a line height of about
    /// 1.45 times the size.
    static let lineSpacing: CGFloat = 4
    /// Metadata, state badges and a row's one secondary line.
    static let secondary = Font.system(size: 13)
    /// A page's title: the system font at display size, semibold.
    static let title = Font.system(size: 26, weight: .semibold)
    /// A title's tracking: a little tighter than the font's own, without
    /// the letters touching.
    static let titleTracking: CGFloat = -0.3
}
