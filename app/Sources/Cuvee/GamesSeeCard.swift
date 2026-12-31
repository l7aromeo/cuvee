import AppKit
import CuveeKit
import SwiftUI

/// What games are told about the graphics card, judged against the card
/// picked for the runner. Where every layer tells the pick the card says it
/// in one quiet line with a check. Otherwise each layer gets its chip and
/// "Left to do" lists, in the engine's words, each reading that tells
/// another card, with what fixes it, as work to finish rather than an
/// alarm. A chip off by its driver alone says "old driver". A bottle whose
/// only shortfall is the runner's points to the runner's card.
struct GamesSeeCard: View {
    let model: AppModel
    /// The runner whose page shows the card, whose rows its remedies tick
    /// and whose picked card the layers are judged against.
    let runner: Runner
    let seen: Loadable<GamesSee>?
    /// A bottle's row shows a smaller card, without the title.
    var compact = false

    var body: some View {
        switch seen {
        case nil, .idle?, .loading?:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Reading what games are told…").foregroundStyle(Palette.secondaryInk)
            }
            .font(PageType.secondary)
        case .failed(let message)?:
            Note(text: message, symbol: "exclamationmark.triangle", tint: .orange).padding(.leading, -22)
        case .loaded(let games)?:
            content(games)
        }
    }

    /// The card's title on a runner's page.
    static let title = "What games are told"

    @ViewBuilder private func content(_ games: GamesSee) -> some View {
        let done = games.tellsThePick
        let card = model.card(for: runner)
        VStack(alignment: .leading, spacing: compact ? 6 : 10) {
            VStack(alignment: .leading, spacing: compact ? 6 : 10) {
                if !compact {
                    // The chips sit on the title's line where it has room
                    // for them, else under it, wrapping; the title keeps
                    // one line either way.
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            title
                            if !done {
                                Spacer(minLength: 8)
                                chips(games, wrapping: false)
                            }
                        }
                        VStack(alignment: .leading, spacing: 6) {
                            title
                            if !done { chips(games, wrapping: true) }
                        }
                    }
                    headline(games, card: card, done: done)
                } else if done {
                    headline(games, card: card, done: true)
                } else {
                    // The chips go under the line when one line cannot hold
                    // both.
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            headline(games, card: card, done: false)
                            Spacer(minLength: 8)
                            chips(games, wrapping: false)
                        }
                        VStack(alignment: .leading, spacing: 6) {
                            headline(games, card: card, done: false)
                            chips(games, wrapping: true)
                        }
                    }
                }
                // A bottle whose only shortfall is the runner's points to
                // the runner's card, which says it and offers its fix.
                if compact, let pointer = games.setOnRunner(named: runner.name) {
                    Text(pointer)
                        .font(PageType.secondary)
                        .foregroundStyle(Palette.secondaryInk)
                        .fixedSize(horizontal: false, vertical: true)
                }
                // The runner's page says each part Cuvee leaves as shipped
                // once, for its own files and its bottles'.
                if !compact {
                    ForEach(model.unsupportedParts(of: runner), id: \.line) { part in
                        Text(part.line)
                            .font(PageType.secondary)
                            .foregroundStyle(Palette.secondaryInk)
                            .fixedSize(horizontal: false, vertical: true)
                        // A DXMT whose NVAPI names a card by itself has a way on.
                        if part.part == UnsupportedPart.dxmtNVAPI, part.tells != nil,
                            model.row(of: .otherDXMTBuild, on: runner) != nil
                        {
                            RemedyLine(model: model, runner: runner, remedy: .otherDXMTBuild)
                        }
                    }
                }
                ForEach(games.notes, id: \.self) { note in
                    Text(note)
                        .font(PageType.secondary)
                        .foregroundStyle(Palette.secondaryInk)
                        .fixedSize(horizontal: false, vertical: true)
                }
                ForEach(games.leftAsIs, id: \.self) { file in
                    LeftAsIsLine(file: file)
                    // Where the layer tells the pick nothing else offers the
                    // way on.
                    if model.row(of: .otherDXMTBuild, on: runner) != nil {
                        RemedyLine(model: model, runner: runner, remedy: .otherDXMTBuild)
                    }
                }
            }
            .accessibilityElement(children: .contain)
            if !games.leftToDo.isEmpty {
                LeftToDoBlock(
                    model: model, runner: runner, items: games.leftToDo, remedies: model.remedies(of: games, on: runner)
                )
            }
        }
        // On a page the card spans the column like the cards below it.
        .frame(maxWidth: compact ? nil : .infinity, alignment: .leading)
        .padding(compact ? 0 : 16)
        .background {
            if !compact { Palette.card.clipShape(.rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous)) }
        }
    }

    /// Whether games are told the picked card, read as one element; with a
    /// check when they are.
    private func headline(_ games: GamesSee, card: CuveeKit.Card, done: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(Self.line(card: card, done: done))
                .font(compact ? PageType.secondary : PageType.body)
                .foregroundStyle(Palette.ink)
            if done {
                Image(systemName: "checkmark.circle.fill")
                    .font(compact ? PageType.secondary : PageType.body)
                    .foregroundStyle(.green)
            }
        }
        .help(Self.help(games, card: card, done: done))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(
            Self.line(card: card, done: done) + (done ? ". " + Self.help(games, card: card, done: true) : ""))
    }

    /// "Games are told RTX 4090", or that not every layer does yet.
    static func line(card: CuveeKit.Card, done: Bool) -> String {
        done ? "Games are told \(card.title)" : "Not every layer tells \(card.title) yet"
    }

    /// What the line's tooltip adds: which layers tell the card, and the
    /// driver.
    private static func help(_ games: GamesSee, card: CuveeKit.Card, done: Bool) -> String {
        let driver = games.driver.map { " Driver \($0)." } ?? ""
        guard done else { return driver.trimmingCharacters(in: .whitespaces) }
        let layers = GamesSeeLayer.allCases.filter { games.status(of: $0) == .tells }.map(\.title)
        let named =
            layers.count > 1
            ? layers.dropLast().joined(separator: ", ") + " and " + (layers.last ?? "")
            : layers.joined()
        let verb = layers.count > 1 ? "tell" : "tells"
        return "\(named) \(verb) games the \(card.title).\(driver)"
    }

    /// The card's title, on one line however narrow the page.
    private var title: some View {
        Text(Self.title)
            .font(PageType.body)
            .foregroundStyle(Palette.secondaryInk)
            .lineLimit(1)
            .fixedSize()
    }

    /// The gap between two chips, and between two rows of them.
    private static let chipSpacing: CGFloat = 6

    /// Each layer's chip, in one row, or wrapping onto more where the width
    /// runs out.
    private func chips(_ games: GamesSee, wrapping: Bool) -> some View {
        let layout =
            wrapping
            ? AnyLayout(WrappingLayout(spacing: Self.chipSpacing)) : AnyLayout(HStackLayout(spacing: Self.chipSpacing))
        return layout {
            ForEach(GamesSeeLayer.allCases, id: \.self) { layer in
                LayerChip(
                    layer: layer, title: games.chip(of: layer), status: games.status(of: layer),
                    help: games.help(of: layer))
            }
        }
    }
}

/// What is left before every layer tells the picked card: a small heading,
/// then the engine's sentence on each reading that tells another, each
/// naming its backend, then what fixes them, once each: a button that queues
/// the row whose Apply does it, or the setting and file to change where
/// Cuvee changes nothing. Calm, since it is work to finish.
private struct LeftToDoBlock: View {
    let model: AppModel
    let runner: Runner
    let items: [LeftToDo]
    /// What fixes them all, each once.
    let remedies: [Remedy]

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Left to do")
                .font(PageType.secondary.weight(.semibold))
                .foregroundStyle(Palette.secondaryInk)
            ForEach(items, id: \.self) { item in
                Text(item.sentence)
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
                if let file = item.leftAsIs {
                    LeftAsIsLine(file: file)
                }
            }
            // One action under every line, so readings fixed alike offer
            // one button.
            ForEach(remedies, id: \.self) { remedy in
                RemedyLine(model: model, runner: runner, remedy: remedy)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .contain)
    }
}

/// A file Cuvee cannot patch, in plain words: what it tells, what that
/// means for the card picked and what changes it. The engine's own reason
/// is behind the info button.
private struct LeftAsIsLine: View {
    let file: LeftAsIs

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(file.sentence)
                .font(PageType.secondary)
                .foregroundStyle(Palette.secondaryInk)
                .fixedSize(horizontal: false, vertical: true)
            InfoButton(subject: "\(file.layer.title) left as it is", text: file.reason)
        }
    }
}

/// One fix for what is left to do: what it does and its button. A row that can
/// be ticked is queued from here, a card picked first; one that cannot says
/// why, a runner's blocker in a few words since the page says it once at
/// the top, and a part left as shipped only in the button's help, since
/// the card's plain line says it; a setting Cuvee leaves alone opens its file's folder; another
/// DXMT build is queued once the DXMT row would install one, and is the
/// user's to choose in that row before.
private struct RemedyLine: View {
    let model: AppModel
    let runner: Runner
    let remedy: Remedy

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: symbol).foregroundStyle(Palette.secondaryInk)
            VStack(alignment: .leading, spacing: 2) {
                Text(model.title(of: remedy, on: runner))
                    .foregroundStyle(Palette.ink)
                    .fixedSize(horizontal: false, vertical: true)
                if let hold = model.hold(of: remedy, on: runner) {
                    Text(hold).foregroundStyle(Palette.secondaryInk).fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 8)
            button
        }
        .font(PageType.secondary)
    }

    private var symbol: String {
        if case .setting = remedy { return "doc.text" }
        return "arrow.turn.down.right"
    }

    @ViewBuilder private var button: some View {
        if case .setting(_, let file) = remedy {
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([file]) }
                .controlSize(.small)
                .help(file.path(percentEncoded: false).abbreviatingHome)
        } else if model.row(of: remedy, on: runner) == nil {
            // Another DXMT build before the row would install one.
            EmptyView()
        } else if model.isQueued(remedy, on: runner) {
            Label("Queued", systemImage: "checkmark")
                .foregroundStyle(Palette.secondaryInk)
                .help("Apply makes this change.")
        } else {
            Button(queueTitle) { Task { await model.queue(remedy, on: runner) } }
                .controlSize(.small)
                .disabled(model.eligibility(of: remedy, on: runner)?.canTick != true)
                .help(queueHelp)
        }
    }

    /// What the button does, or why it waits.
    private var queueHelp: String {
        if case .unavailable(let why)? = model.eligibility(of: remedy, on: runner) { return why }
        return "Ticks the row, so Apply makes this change."
    }

    /// The button's words: a card is picked as well as queued.
    private var queueTitle: String {
        if case .card(let card) = remedy { return "Pick \(card.title)" }
        return "Queue"
    }
}

/// Lays views side by side as text wraps: a row takes them in order while
/// they fit the width, and the next starts below.
private struct WrappingLayout: Layout {
    /// The gap between neighbours on a row, and between rows.
    let spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        let rows = rows(of: sizes, within: proposal.width)
        let width = rows.map { rowWidth(sizes[$0]) }.max() ?? 0
        let height = rows.map { rowHeight(sizes[$0]) }.reduce(0, +) + spacing * CGFloat(max(rows.count - 1, 0))
        return CGSize(width: width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        var y = bounds.minY
        for row in rows(of: sizes, within: bounds.width) {
            var x = bounds.minX
            for index in row {
                subviews[index].place(
                    at: CGPoint(x: x, y: y), anchor: .topLeading, proposal: ProposedViewSize(sizes[index]))
                x += sizes[index].width + spacing
            }
            y += rowHeight(sizes[row]) + spacing
        }
    }

    private func rows(of sizes: [CGSize], within width: CGFloat?) -> [Range<Int>] {
        WrappedRows.rows(
            widths: sizes.map { Double($0.width) }, spacing: Double(spacing),
            within: width.map(Double.init) ?? .infinity)
    }

    private func rowWidth(_ sizes: ArraySlice<CGSize>) -> CGFloat {
        sizes.map(\.width).reduce(0, +) + spacing * CGFloat(max(sizes.count - 1, 0))
    }

    private func rowHeight(_ sizes: ArraySlice<CGSize>) -> CGFloat {
        sizes.map(\.height).max() ?? 0
    }
}

/// One layer's chip: the layer and what it tells, with a check when it
/// tells the picked card, a warning when it tells another, grey when each
/// bottle decides it or it could not be read. Each reading's detail is in
/// the tooltip. Each is an element of its own, read out with what the chip
/// shows.
private struct LayerChip: View {
    let layer: GamesSeeLayer
    /// The layer and what it tells, from ``GamesSee/chip(of:)``.
    let title: String
    let status: LayerStatus
    let help: String

    var body: some View {
        switch status {
        case .absent:
            EmptyView()
        case .tells:
            chip(title: title, symbol: "checkmark.circle.fill", tint: .green)
        case .other:
            chip(title: title, symbol: "exclamationmark.triangle.fill", tint: .orange)
        case .unknown:
            chip(title: title, symbol: "questionmark.circle", tint: .secondary)
        case .perBottle:
            chip(title: "\(layer.title) · per bottle", symbol: "square.stack", tint: .secondary)
        }
    }

    private func chip(title: String, symbol: String, tint: Color) -> some View {
        Label(title, systemImage: symbol)
            .labelStyle(.titleAndIcon)
            .font(PageType.secondary.weight(.medium))
            .lineLimit(1)
            .fixedSize()
            .foregroundStyle(tint == .secondary ? AnyShapeStyle(Palette.secondaryInk) : AnyShapeStyle(tint))
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(tint.opacity(Self.fill), in: .capsule)
            .help(help)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(title): \(help)")
    }

    /// The chip's fill behind its tint.
    static let fill = 0.15
}
