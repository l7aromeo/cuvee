import AppKit

/// A GPTK licence as the sheet shows it: the image's RTF with its
/// paragraphs, sizes, bold and italics kept, every font the system font,
/// and every colour the label colour, so it reads in light and dark.
public enum LicenceText {
    /// The licence in `rtf` as the sheet shows it; nil when it is not RTF
    /// the system can read, or holds no text.
    public static func styled(_ rtf: Data) -> NSAttributedString? {
        guard
            let parsed = try? NSMutableAttributedString(
                data: rtf, options: [.documentType: NSAttributedString.DocumentType.rtf], documentAttributes: nil),
            !parsed.string.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return nil }
        let whole = NSRange(location: 0, length: parsed.length)
        parsed.beginEditing()
        parsed.enumerateAttribute(.font, in: whole) { value, range, _ in
            parsed.addAttribute(.font, value: systemFont(like: value as? NSFont), range: range)
        }
        parsed.removeAttribute(.backgroundColor, range: whole)
        parsed.addAttribute(.foregroundColor, value: NSColor.labelColor, range: whole)
        parsed.endEditing()
        return parsed
    }

    /// The system font at `font`'s size, bold and italic as it is; the
    /// system's size for a run that names no font.
    static func systemFont(like font: NSFont?) -> NSFont {
        let size = font?.pointSize ?? NSFont.systemFontSize
        let traits = font?.fontDescriptor.symbolicTraits.intersection([.bold, .italic]) ?? []
        let system = NSFont.systemFont(ofSize: size)
        let descriptor = system.fontDescriptor.withSymbolicTraits(traits)
        return NSFont(descriptor: descriptor, size: size) ?? system
    }
}

/// The text view a sheet shows long text in, such as Apple's licence:
/// read-only, and passing Return, Enter and Esc to the sheet's buttons.
/// A plain read-only text view clicked into takes Return for itself and
/// drops the focus, so the default button would not answer it.
public final class SheetTextView: NSTextView {
    /// The keys a sheet's default and cancel buttons answer: Return, the
    /// keypad's Enter and Esc.
    static let buttonKeys: Set<String> = ["\r", "\u{3}", "\u{1b}"]

    public override func keyDown(with event: NSEvent) {
        if let key = event.charactersIgnoringModifiers, Self.buttonKeys.contains(key),
            window?.performKeyEquivalent(with: event) == true
        {
            return
        }
        super.keyDown(with: event)
    }
}
