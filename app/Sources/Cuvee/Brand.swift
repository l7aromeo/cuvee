import AppKit
import CoreText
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
    /// Laid over the system's blur in the sidebar and the plan bar, so the
    /// glass reads as graphite (or paper) with only a faint wash of what is
    /// behind the window.
    static let glassTint = dynamic(dark: 0x0E1015, light: 0xE9E4D9)
    /// Body text.
    static let ink = dynamic(dark: 0xF2F0EB, light: 0x16181E)
    /// Secondary text; brighter (or darker) under Increase Contrast.
    static let secondaryInk = dynamic(dark: 0x9AA0AE, light: 0x5C6270, contrastDark: 0xC9CDD6, contrastLight: 0x3A3F4A)
    /// The accent: selection, queued state, the primary button.
    static let gold = dynamic(dark: 0xF2BE5C, light: 0xF2BE5C)
    /// Gold for text and symbols, dark enough to read on paper.
    static let goldInk = dynamic(dark: 0xF2BE5C, light: 0x8A5F12, contrastLight: 0x6B4706)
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

/// The window target's own resources: the wordmark's typeface and the app
/// icon. Found without SwiftPM's `Bundle.module`, which stops the app when
/// its bundle is missing; a missing resource here only loses the brand.
enum BrandResources {
    /// The bundle SwiftPM writes the target's resources into: beside the
    /// executable under `swift run`, in Contents/Resources in the app.
    private static let bundleName = "Cuvee_Cuvee.bundle"

    /// A resource file by name, extension and folder, or nil.
    static func url(_ name: String, _ ext: String, in folder: String) -> URL? {
        let places = [Bundle.main.resourceURL, Bundle.main.bundleURL, Bundle.main.executableURL?.deletingLastPathComponent()]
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

/// The brand's typefaces. The wordmark is DM Serif Display, bundled with its
/// licence (SIL OFL 1.1); text stays in the system font so controls stay
/// native.
enum BrandFont {
    /// The wordmark face's PostScript name.
    static let serifName = "DMSerifDisplay-Regular"

    /// Registers the bundled serif for this process; true when it is ready.
    /// Without it the wordmark falls back to the system serif.
    @MainActor static let isSerifRegistered: Bool = {
        guard let font = BrandResources.url(serifName, "ttf", in: "Fonts") else { return false }
        return CTFontManagerRegisterFontsForURL(font as CFURL, .process, nil) || NSFont(name: serifName, size: 12) != nil
    }()

    /// The serif at a size, scaling with Dynamic Type relative to a style.
    @MainActor static func serif(_ size: CGFloat, relativeTo style: Font.TextStyle) -> Font {
        isSerifRegistered
            ? .custom(serifName, size: size, relativeTo: style)
            : .system(size: size, weight: .regular, design: .serif)
    }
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

/// How much of the graphite tint covers the system's blur: the owner chose
/// 90 %, letting about a tenth of the wallpaper's colour through and no
/// shapes. `--glass-tint=<0…1>` overrides it, to tune it against a
/// bright wallpaper and a dark one.
@MainActor let glassTintOpacity: Double = Launch.current.glassTint ?? 0.90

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
struct PrimaryButtonStyleModifier: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 26.0, *) {
            content.buttonStyle(.glassProminent).tint(Palette.gold).foregroundStyle(Palette.onGold)
        } else {
            content.buttonStyle(.borderedProminent).tint(Palette.gold).foregroundStyle(Palette.onGold)
        }
    }
}

extension View {
    func primaryButton() -> some View { modifier(PrimaryButtonStyleModifier()) }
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
    /// Glass showing between the panel and the window's right and bottom
    /// edges.
    static let margin: CGFloat = 8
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
}
