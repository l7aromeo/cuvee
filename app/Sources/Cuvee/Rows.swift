import CuveeKit
import SwiftUI

/// The `i` beside a checkbox: hovering shows the text as a tooltip, clicking
/// (or pressing Space when focused) opens it in a popover that stays.
struct InfoButton: View {
    let subject: String
    let text: String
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
        .popover(isPresented: $isShown, arrowEdge: .trailing) {
            Text(text)
                .font(.callout)
                .fixedSize(horizontal: false, vertical: true)
                .frame(width: 320, alignment: .leading)
                .padding()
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
            .font(.callout)
            .foregroundStyle(tint)
            .lineLimit(1)
    }

    static func wine(_ state: PatchState) -> StateBadge {
        switch state {
        case .original: StateBadge(text: "Not patched", symbol: "circle.dashed", tint: .secondary)
        case .patched: StateBadge(text: "Patched", symbol: "checkmark.circle.fill", tint: .green)
        case .patchedEarlierIdentity:
            StateBadge(text: "Earlier identity", symbol: "arrow.triangle.2.circlepath", tint: .orange)
        case .partlyPatched:
            StateBadge(text: "Partly patched", symbol: "circle.lefthalf.filled", tint: .orange)
        case .patchedUnsigned:
            StateBadge(text: "Not signed", symbol: "signature", tint: .red)
        case .unsupported: StateBadge(text: "Build not supported", symbol: "exclamationmark.triangle.fill", tint: .yellow)
        case .missing: StateBadge(text: "Not found", symbol: "questionmark.circle", tint: .secondary)
        }
    }

    static func component(_ state: ComponentState, wanted: String?) -> StateBadge {
        switch state {
        case .notApplicable, .absent: StateBadge(text: "Not installed", symbol: "circle.dashed", tint: .secondary)
        case .stock(let version):
            StateBadge(text: version.map { "Shipped \($0)" } ?? "As shipped", symbol: "shippingbox", tint: .secondary)
        case .installed(let version) where wanted == nil || version == wanted:
            StateBadge(text: version, symbol: "checkmark.circle.fill", tint: .green)
        case .installed(let version):
            StateBadge(text: "Older: \(version)", symbol: "arrow.up.circle", tint: .orange)
        case .unsupported: StateBadge(text: "Not supported", symbol: "exclamationmark.triangle.fill", tint: .yellow)
        case .present(let version):
            StateBadge(text: version.map { "Present: \($0)" } ?? "Present", symbol: "shippingbox", tint: .secondary)
        case .unknown: StateBadge(text: "Not checked", symbol: "questionmark.circle", tint: .secondary)
        }
    }

    static let notFound = StateBadge(text: "Not found", symbol: "questionmark.circle", tint: .secondary)
}

/// One checkbox row: what it is, what the engine found, why it cannot be
/// ticked if it cannot, how the last run ended for it, and a way back.
struct PatchRow: View {
    let title: String
    let detail: String
    let info: String
    let badge: StateBadge
    let eligibility: Eligibility
    @Binding var isOn: Bool
    let canRestore: Bool
    let isBusy: Bool
    let result: Outcome?
    var note: String? = nil
    /// True when the section already says why nothing in it can be ticked,
    /// so each row need not repeat it.
    var hidesReason = false
    let restore: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .center, spacing: 8) {
                Toggle(isOn: $isOn) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(title)
                        Text(detail)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
                .toggleStyle(.checkbox)
                .disabled(!eligibility.canTick || isBusy)
                .accessibilityValue(accessibilityState)
                InfoButton(subject: title, text: info)
                Spacer(minLength: 12)
                badge
                if canRestore {
                    Button("Restore", action: restore)
                        .controlSize(.small)
                        .disabled(isBusy)
                        .help("Put back the files that were there before.")
                }
            }
            if case .unavailable(let reason) = eligibility, !hidesReason {
                Note(text: reason, symbol: "exclamationmark.triangle", tint: .orange)
            }
            if case .redo(let sentence) = eligibility {
                Note(text: sentence, symbol: "arrow.clockwise", tint: .secondary)
            }
            if let note {
                Note(text: note, symbol: "info.circle", tint: .secondary)
            }
            if let result {
                ResultLine(outcome: result)
            }
        }
        .padding(.vertical, 2)
    }

    private var accessibilityState: String {
        switch eligibility {
        case .available: badge.text
        case .redo(let why): "\(badge.text). \(why)"
        case .unavailable(let why): "\(badge.text). Unavailable: \(why)"
        }
    }
}

/// A row for a runner the engine did not find, so its absence is visible.
struct NotFoundRow: View {
    let title: String
    let detail: String
    let info: String

    var body: some View {
        HStack(spacing: 8) {
            Toggle(isOn: .constant(false)) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                    Text(detail).font(.caption).foregroundStyle(.secondary)
                }
            }
            .toggleStyle(.checkbox)
            .disabled(true)
            InfoButton(subject: title, text: info)
            Spacer(minLength: 12)
            StateBadge.notFound
        }
        .padding(.vertical, 2)
    }
}

/// A small line under a row.
struct Note: View {
    let text: String
    let symbol: String
    let tint: Color

    var body: some View {
        Label {
            Text(text).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: symbol).foregroundStyle(tint)
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .padding(.leading, 22)
    }
}

/// How the last run ended for one row.
struct ResultLine: View {
    let outcome: Outcome

    var body: some View {
        switch outcome {
        case .done:
            Note(text: "Done", symbol: "checkmark.circle.fill", tint: .green)
        case .partlyDone(let why):
            Note(text: "Partly done: \(why)", symbol: "circle.lefthalf.filled", tint: .orange)
        case .unchanged:
            Note(text: "Nothing to change", symbol: "equal.circle", tint: .secondary)
        case .refused(let why):
            Note(text: "Left alone: \(why)", symbol: "hand.raised.fill", tint: .orange)
        case .failed(let why):
            Note(text: "Failed: \(why)", symbol: "xmark.octagon.fill", tint: .red)
        }
    }
}

/// A section title with its info button and an optional trailing control.
struct SectionHeader<Trailing: View>: View {
    let title: String
    let info: String
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(spacing: 6) {
            Text(title).font(.headline)
            InfoButton(subject: title, text: info)
            Spacer()
            trailing
        }
        .textCase(nil)
    }
}
