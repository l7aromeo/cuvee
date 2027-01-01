import CuveeKit
import SwiftUI

extension View {
    /// Greys out a control on `runner`'s page while nothing there can be
    /// changed on its own, with the reason as its help. `help` says what it
    /// does otherwise.
    func waits(with runner: Runner, in model: AppModel, help: String = "") -> some View {
        let reason = model.pageWaits(of: runner)
        return disabled(reason != nil).help(reason ?? help)
    }
}

/// The `i` beside a checkbox: hovering shows the text as a tooltip, clicking
/// (or pressing Space when focused) opens it in a popover that stays. The
/// popover also holds the facts a row keeps off its face.
struct InfoButton: View {
    let subject: String
    let text: String
    /// What the engine found that the row does not show, said after the
    /// text.
    var details: [String] = []
    @State private var isShown = false

    var body: some View {
        Button {
            isShown.toggle()
        } label: {
            Image(systemName: "info.circle")
                .foregroundStyle(.secondary)
        }
        .buttonStyle(.borderless)
        .help(text)
        .accessibilityLabel("About \(subject)")
        // Below the button, or above where there is no room below. One too
        // tall for either goes beside it.
        .popover(isPresented: $isShown, arrowEdge: .top) { InfoPopover(text: text, details: details) }
    }
}

extension VerticalAlignment {
    private enum SwitchTitle: AlignmentID {
        static func defaultValue(in context: ViewDimensions) -> CGFloat { context[VerticalAlignment.center] }
    }

    /// The middle of a switch's title line, which the switch is level with
    /// however many lines stand under the title.
    fileprivate static let switchTitle = VerticalAlignment(SwitchTitle.self)
}

/// The space between a switch and its text.
private let switchGap: CGFloat = 8

/// Sets a switch that belongs to the one above it in to where that one's text
/// starts: past a switch, as wide as macOS draws it, and its gap.
struct UnderSwitchTitle<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(alignment: .switchTitle, spacing: switchGap) {
            // Only its width counts: hidden, it takes no click and is not
            // read out.
            Toggle("", isOn: .constant(false))
                .labelsHidden()
                .toggleStyle(.switch)
                .hidden()
            content
        }
    }
}

/// A switch with its text: the switch first, so switches line up however
/// long their texts are, then the title, its info and, at the right, what
/// the caller adds. Lines under it start where the title does.
struct SwitchRow<Trailing: View, Lines: View>: View {
    let title: String
    let info: String
    @Binding var isOn: Bool
    let isHeld: Bool
    /// Why the switch is held, as its help and for VoiceOver.
    let hint: String?
    /// The switch's accessibility identifier.
    let identifier: String
    @ViewBuilder let trailing: Trailing
    @ViewBuilder let lines: Lines

    var body: some View {
        HStack(alignment: .switchTitle, spacing: switchGap) {
            Toggle(title, isOn: $isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .disabled(isHeld)
                .help(hint ?? "")
                // Named outright: a switch does not carry its title itself.
                .accessibilityLabel(title)
                .accessibilityHint(hint ?? "")
                .accessibilityIdentifier(identifier)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    // The switch is already named for VoiceOver.
                    Text(title).accessibilityHidden(true)
                    InfoButton(subject: title, text: info)
                    Spacer(minLength: 12)
                    trailing
                }
                .alignmentGuide(.switchTitle) { $0[VerticalAlignment.center] }
                lines
            }
        }
    }
}

/// A short state label with a symbol, as found by the engine.
struct StateBadge: View {
    let text: String
    let symbol: String
    let tint: Color

    var body: some View {
        Label(text, systemImage: symbol)
            .labelStyle(.titleAndIcon)
            .font(PageType.secondary)
            .foregroundStyle(tint)
            .lineLimit(1)
    }

    /// `other` is the card a patched Wine holds when it is not the one
    /// picked: still green, since every layer agrees on it.
    static func wine(_ state: PatchState, as other: CuveeKit.Card? = nil) -> StateBadge {
        switch state {
        case .original: StateBadge(text: "Not patched", symbol: "circle.dashed", tint: .secondary)
        case .patched:
            StateBadge(
                text: other.map { "Patched as \($0.title)" } ?? "Patched", symbol: "checkmark.circle.fill",
                tint: .green)
        case .patchedEarlierIdentity:
            StateBadge(text: "Earlier identity", symbol: "arrow.triangle.2.circlepath", tint: .orange)
        case .partlyPatched:
            StateBadge(text: "Partly patched", symbol: "circle.lefthalf.filled", tint: .orange)
        case .patchedUnsigned:
            StateBadge(text: "Not signed", symbol: "signature", tint: .red)
        case .unsupported:
            StateBadge(text: "Build not supported", symbol: "exclamationmark.triangle.fill", tint: Palette.cautionInk)
        case .anotherVersion:
            StateBadge(
                text: "Another version's edit", symbol: "exclamationmark.triangle.fill", tint: Palette.cautionInk)
        case .missing: StateBadge(text: "Not found", symbol: "questionmark.circle", tint: .secondary)
        }
    }

    /// A Fixes and features switch's badge: as ``wine(_:as:)`` says it,
    /// except that a patch an earlier version of Cuvee wrote reads as that,
    /// since a switch's patch carries no identity.
    /// `size` is the one a whole patch holds, where its switch has sizes.
    static func gameSwitch(_ state: PatchState, size: String? = nil) -> StateBadge {
        guard let words = AppModel.switchBadgeWords(state) else {
            let badge = wine(state)
            guard let size else { return badge }
            return StateBadge(text: "\(badge.text), \(size)", symbol: badge.symbol, tint: badge.tint)
        }
        // Only an earlier version's patch has words of its own, in the look
        // of Wine's earlier identity.
        return StateBadge(text: words, symbol: "arrow.triangle.2.circlepath", tint: .orange)
    }

    /// `version` says how an installed version stands beside the chosen
    /// one.
    /// A GPTK or DXMT badge: `text` is the model's words for `state`, and
    /// `version` how an installed one stands to the chosen, for its tint.
    static func component(_ state: ComponentState, text: String, version: (String) -> InstalledVersion) -> StateBadge {
        switch state {
        case .notApplicable, .absent: StateBadge(text: text, symbol: "circle.dashed", tint: .secondary)
        case .stock, .present: StateBadge(text: text, symbol: "shippingbox", tint: .secondary)
        case .installed(let installed): installedBadge(version(installed), text: text)
        case .unsupported: StateBadge(text: text, symbol: "exclamationmark.triangle.fill", tint: Palette.cautionInk)
        case .unknown: StateBadge(text: text, symbol: "questionmark.circle", tint: .secondary)
        }
    }

    /// The GPTK or DXMT badge of the row of `target`, in the model's words;
    /// a bottle's on the page of the CrossOver at `page`.
    @MainActor
    static func component(
        _ state: ComponentState, in section: PatchSection, of target: URL, on page: URL? = nil, model: AppModel
    ) -> StateBadge {
        let queued =
            page.map { model.isSelected(target, in: section, on: $0) } ?? model.isSelected(target, in: section)
        let text = model.badgeText(of: state, in: section, of: target, on: page, queued: queued)
        return component(state, text: text) {
            model.installedVersion($0, in: section, of: target, on: page, queued: queued)
        }
    }

    /// Green when the chosen version is there, or its code under another
    /// name; gold when another is queued to replace it; orange when the
    /// installed one is older than the chosen; grey otherwise.
    private static func installedBadge(_ version: InstalledVersion, text: String) -> StateBadge {
        switch version {
        case .chosen, .other(_, _, .sameCode?, queued: false):
            StateBadge(text: text, symbol: "checkmark.circle.fill", tint: .green)
        case .other(_, _, _, queued: true):
            StateBadge(text: text, symbol: "arrow.right.circle", tint: Palette.goldInk)
        case .other(_, _, .older?, queued: false):
            StateBadge(text: text, symbol: "arrow.up.circle", tint: .orange)
        case .other:
            StateBadge(text: text, symbol: "circle", tint: .secondary)
        }
    }
}

/// One checkbox row: its title, what the engine found, a way back, and one
/// secondary line at most, the most pressing of how the last run ended,
/// why it cannot be ticked, what its queued change does, the row's own
/// note and what ticking it again does. What the line leaves out is in the info popover.
struct PatchRow: View {
    let title: String
    /// What the component is, in a few words; heads the info popover.
    let summary: String
    let info: String
    let badge: StateBadge
    let eligibility: Eligibility
    @Binding var isOn: Bool
    /// True when the row has something Restore can put back.
    let canRestore: Bool
    /// What Restore Original puts back, said as its help.
    let restoreDoes: String
    /// Why it waits, said as its help while it is disabled.
    var restoreWaits: String? = nil
    let isBusy: Bool
    /// What the row's queued change does; nil when it is not ticked.
    var queued: String? = nil
    let result: Outcome?
    /// What the engine said of the row in the last run, beside its outcome.
    var resultNotes: [String] = []
    var note: String? = nil
    /// Facts for the info popover only.
    var details: [String] = []
    /// True when the page already says why nothing in it can be ticked,
    /// so the row need not repeat it.
    var hidesReason = false
    let restore: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .center, spacing: 8) {
                Toggle(isOn: $isOn) {
                    Text(title).font(PageType.body).foregroundStyle(Palette.ink)
                }
                .toggleStyle(.checkbox)
                // A ticked row can always be unticked, as one held while
                // its runner runs.
                .disabled((!eligibility.canTick && !isOn) || isBusy)
                // The page may say why in a line that is scrolled away.
                .help(unavailableReason ?? "")
                .accessibilityValue(accessibilityState)
                InfoButton(subject: title, text: info, details: [summary] + popoverLines + details)
                Spacer(minLength: 12)
                badge
                if canRestore {
                    Button("Restore Original", action: restore)
                        .controlSize(.small)
                        .disabled(isBusy || restoreWaits != nil)
                        .help(restoreWaits ?? restoreDoes)
                        .accessibilityLabel("Restore Original \(title)")
                        .accessibilityHint(restoreWaits ?? restoreDoes)
                }
            }
            if let line = lines.first {
                line
            }
        }
        .padding(.vertical, 2)
    }

    /// Every line the row could show, most pressing first: a change queued
    /// now comes before how the last run ended.
    private var lines: [Note] {
        var lines: [Note] = []
        if let queued { lines.append(Note(text: queued, symbol: "arrow.right.circle.fill", tint: Palette.goldInk)) }
        if let result { lines.append(ResultLine.note(for: result, saying: resultNotes)) }
        if case .unavailable(let reason) = eligibility, !hidesReason {
            lines.append(Note(text: reason, symbol: "exclamationmark.triangle", tint: .orange))
        }
        if case .keeps(let state) = eligibility, !hidesReason {
            lines.append(Note(text: state, symbol: "info.circle", tint: .secondary))
        }
        if let note { lines.append(Note(text: note, symbol: "info.circle", tint: .secondary)) }
        // What ticking it again does, until it is ticked.
        if case .redo(let sentence) = eligibility, queued == nil {
            lines.append(Note(text: sentence, symbol: "arrow.clockwise", tint: .secondary))
        }
        return lines
    }

    /// What the row's line leaves out, for the info popover: the other
    /// lines, and the last run's notes when the line gave its outcome.
    private var popoverLines: [String] {
        let rest = lines.dropFirst().map(\.text)
        if let result, ResultLine.saysNotes(result) { return rest }
        return resultNotes + rest
    }

    private var unavailableReason: String? {
        if case .unavailable(let why) = eligibility { why } else { nil }
    }

    private var accessibilityState: String {
        switch eligibility {
        case .available, .change: [badge.text, queued].compactMap { $0 }.joined(separator: ". ")
        case .redo(let why): "\(badge.text). \(queued ?? why)"
        case .unavailable(let why): "\(badge.text). Unavailable: \(why)"
        case .keeps(let state): "\(badge.text). \(state)"
        }
    }
}

/// A small line under a row, with the full text behind Details when the
/// line says it in short.
struct Note: View {
    let text: String
    let symbol: String
    let tint: Color
    var details: String? = nil
    @State private var showsDetails = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Label {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(text).fixedSize(horizontal: false, vertical: true)
                    if details != nil {
                        Button(showsDetails ? "Hide Details" : "Details") { showsDetails.toggle() }
                            .buttonStyle(.link)
                            .accessibilityHint("Shows what the engine reported")
                    }
                }
            } icon: {
                Image(systemName: symbol).foregroundStyle(tint)
            }
            if let details, showsDetails {
                Text(details)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 22)
            }
        }
        .font(PageType.secondary)
        .foregroundStyle(Palette.secondaryInk)
        .padding(.leading, 22)
    }
}

/// How the last run ended for one row. A run that finished or was stopped
/// says what is noted of it, where anything is; one that failed says why.
@MainActor
enum ResultLine {
    static func note(for outcome: Outcome, saying notes: [String] = []) -> Note {
        switch outcome {
        case .done:
            Note(
                text: notes.isEmpty ? "Done" : notes.joined(separator: " "), symbol: "checkmark.circle.fill",
                tint: .green)
        case .unchanged:
            Note(
                text: notes.isEmpty ? "Nothing to change" : notes.joined(separator: " "), symbol: "equal.circle",
                tint: .secondary)
        case .partlyDone(let why):
            Note(text: "Partly done: \(why)", symbol: "circle.lefthalf.filled", tint: .orange)
        case .refused(let why):
            Note(text: "Left alone: \(why)", symbol: "hand.raised.fill", tint: .orange)
        case .failed(let why):
            Note(
                text: FailureLine.headline(why), symbol: "xmark.octagon.fill", tint: .red,
                details: FailureLine.hasDetails(why) ? why : nil)
        case .cancelled:
            Note(
                text: notes.isEmpty ? "Cancelled; still queued" : notes.joined(separator: " "), symbol: "stop.circle",
                tint: .orange)
        }
    }

    /// True when the line for this outcome carries the run's notes.
    static func saysNotes(_ outcome: Outcome) -> Bool {
        switch outcome {
        case .done, .unchanged, .cancelled: true
        case .partlyDone, .refused, .failed: false
        }
    }
}
