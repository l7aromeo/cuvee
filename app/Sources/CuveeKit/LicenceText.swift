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
