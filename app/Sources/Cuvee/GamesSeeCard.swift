import AppKit
import CuveeKit
import SwiftUI

/// What games are told about the graphics card. Games mostly pick their
/// NVIDIA path by the vendor, so where every layer agrees the card says it
/// in one quiet line with a check. A layer that tells games something else,
/// or could not be read, is the most important thing a page can show: then
/// each layer gets its pill and the warning says what differs, in the
/// engine's words.
struct GamesSeeCard: View {
    let model: AppModel
    /// The runner whose page shows the card, whose rows its remedies tick.
    let runner: Runner
    let seen: Loadable<GamesSee>?
    /// A bottle's row shows a smaller card.
    var compact = false

    var body: some View {
        switch seen {
        case nil, .idle?, .loading?:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Reading what games see…").foregroundStyle(Palette.secondaryInk)
            }
            .font(PageType.secondary)
        case .failed(let message)?:
            Note(text: message, symbol: "exclamationmark.triangle", tint: .orange).padding(.leading, -22)
        case .loaded(let games)?:
            content(games)
        }
    }

    /// Whether the card's notes already say why Wine names no card.
    private static func notesSayWine(_ games: GamesSee) -> Bool {
        if case .unknown = games.status(of: .wine) { true } else { false }
    }

    @ViewBuilder private func content(_ games: GamesSee) -> some View {
        let agrees = Self.everyLayerAgrees(games)
        VStack(alignment: .leading, spacing: compact ? 6 : 10) {
            VStack(alignment: .leading, spacing: compact ? 6 : 10) {
                if agrees {
                    headline(games, agrees: true)
                } else {
                    // The pills go under the line when one line cannot hold
                    // both.
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .firstTextBaseline, spacing: 10) {
                            headline(games, agrees: false)
                            Spacer(minLength: 8)
                            pills(games)
                        }
                        VStack(alignment: .leading, spacing: 6) {
                            headline(games, agrees: false)
                            pills(games)
                        }
                    }
                }
                // A Wine that names no card says why, unless its note or its
                // plain line already does.
                if games.card == nil, !Self.notesSayWine(games),
                    let wine = games.readings.first(where: { $0.layer == .wine }), wine.unsupported == nil,
                    let why = wine.whyUnknown
                {
                    Text(why).font(PageType.secondary).foregroundStyle(Palette.secondaryInk)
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
                    // Where the layer agrees nothing else offers the way on.
                    if model.row(of: .otherDXMTBuild, on: runner) != nil {
                        RemedyLine(model: model, runner: runner, remedy: .otherDXMTBuild)
                    }
                }
            }
            .accessibilityElement(children: .contain)
            if !games.disagreeing.isEmpty {
                DisagreementBlock(
                    model: model, runner: runner, disagreements: games.disagreeing, remedies: games.remedies,
                    compact: compact)
            }
        }
        // On a page the card spans the column like the cards below it.
        .frame(maxWidth: compact ? nil : .infinity, alignment: .leading)
        .padding(compact ? 0 : 16)
        .background {
            if !compact { Palette.card.clipShape(.rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous)) }
        }
    }

    /// True when Wine names a card and every other layer there tells games
    /// the same: nothing differs and nothing is unknown.
    static func everyLayerAgrees(_ games: GamesSee) -> Bool {
        games.card != nil && games.disagreeing.isEmpty
            && GamesSeeLayer.allCases.allSatisfy { layer in
                switch games.status(of: layer) {
                case .agrees, .absent: true
                case .differs, .unknown: false
                }
            }
    }

    /// The vendor and model games are told, by Wine's device list, read as
    /// one element; with a check when every layer agrees.
    private func headline(_ games: GamesSee, agrees: Bool) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            Text(Self.line(games))
                .font(compact ? PageType.secondary : PageType.body)
                .foregroundStyle(Palette.ink)
            if agrees {
                Image(systemName: "checkmark.circle.fill")
                    .font(compact ? PageType.secondary : PageType.body)
                    .foregroundStyle(.green)
            }
        }
        .help(Self.help(games, agrees: agrees))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(String(Self.line(games).characters) + (agrees ? ". " + Self.help(games, agrees: true) : ""))
    }

    /// "Games see an NVIDIA GPU · RTX 4090", or what Wine names instead.
    static func line(_ games: GamesSee) -> AttributedString {
        var line = AttributedString(games.card == nil ? "Games see no NVIDIA GPU" : "Games see an NVIDIA GPU")
        let model = games.card.map(Self.model(of:)) ?? games.tells(of: .wine)
        if let model {
            var rest = AttributedString(" · \(model)")
            rest.foregroundColor = Palette.secondaryInk
            line.append(rest)
        }
        return line
    }

    /// What the line's tooltip adds: which layers agree, and the driver.
    private static func help(_ games: GamesSee, agrees: Bool) -> String {
        let driver = games.driver.map { " Driver \($0)." } ?? ""
        guard agrees else { return driver.trimmingCharacters(in: .whitespaces) }
        let layers = GamesSeeLayer.allCases.filter { games.status(of: $0) != .absent }.map(\.title)
        let named =
            layers.count > 1
            ? layers.dropLast().joined(separator: ", ") + " and " + (layers.last ?? "")
            : layers.joined()
        return "\(named) tell games the same card.\(driver)"
    }

    /// Wine names the card in full; the line names the model, as NVAPI
    /// does.
    private static func model(of card: String) -> String {
        CuveeKit.Card.allCases.first { $0.fullName == card }?.title
            ?? (card.hasPrefix(nvidiaPrefix) ? String(card.dropFirst(nvidiaPrefix.count)) : card)
    }

    /// What Wine's full name starts with for every NVIDIA card it names.
    private static let nvidiaPrefix = "NVIDIA GeForce "

    private func pills(_ games: GamesSee) -> some View {
        HStack(spacing: 6) {
            ForEach(GamesSeeLayer.allCases, id: \.self) { layer in
                LayerPill(layer: layer, tells: games.tells(of: layer), status: games.status(of: layer))
            }
        }
    }
}

/// The warning that layers disagree: orange, above everything else in the
/// card's body, with each of the engine's sentences, each naming its
/// backend, then what fixes them, once each: a button that queues the row
/// whose Apply makes them agree, or the setting and file to change where
/// Cuvee changes nothing.
private struct DisagreementBlock: View {
    let model: AppModel
    let runner: Runner
    let disagreements: [Disagreement]
    /// What makes them all agree, each once.
    let remedies: [Remedy]
    let compact: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Label("Games may see different cards", systemImage: "exclamationmark.triangle.fill")
                .font(PageType.body.weight(.semibold))
                .foregroundStyle(.orange)
            ForEach(disagreements, id: \.self) { disagreement in
                VStack(alignment: .leading, spacing: 4) {
                    Text(disagreement.sentence)
                        .font(PageType.body)
                        .foregroundStyle(Palette.ink)
                        .fixedSize(horizontal: false, vertical: true)
                    if let file = disagreement.leftAsIs {
                        LeftAsIsLine(file: file)
                    }
                }
                .padding(.leading, 22)
            }
            // One action under every warning, so readings fixed alike offer
            // one button.
            VStack(alignment: .leading, spacing: 4) {
                ForEach(remedies, id: \.self) { remedy in
                    RemedyLine(model: model, runner: runner, remedy: remedy)
                }
            }
            .padding(.leading, 22)
        }
        .padding(compact ? 8 : 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            Color.orange.opacity(Self.tint), in: .rect(cornerRadius: PanelMetrics.cornerRadius - 4, style: .continuous))
    }

    /// How strongly the warning's background is tinted: enough to stand out
    /// on the card in both modes without a border.
    static let tint = 0.14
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

/// One fix for a disagreement: what it does and its button. A row that can
/// be ticked is queued from here, a card picked first; one that cannot says
/// why, a runner's blocker in a few words since the page says it once at
/// the top; a setting Cuvee leaves alone opens its file's folder; another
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

/// One layer's pill: the layer and what it reports, with a check when it
/// agrees with Wine, a warning when it tells games something else, a
/// question mark when it could not be read. Each is an element of its own,
/// read out with what the pill shows.
private struct LayerPill: View {
    let layer: GamesSeeLayer
    let tells: String?
    let status: LayerStatus

    var body: some View {
        switch status {
        case .absent:
            EmptyView()
        case .agrees:
            pill(symbol: "checkmark.circle.fill", tint: .green, help: "\(layer.title) agrees with Wine.")
        case .differs(let sentences):
            pill(symbol: "exclamationmark.triangle.fill", tint: .orange, help: sentences.joined(separator: "\n"))
        case .unknown(let whys):
            pill(symbol: "questionmark.circle", tint: .secondary, help: whys.joined(separator: "\n"))
        }
    }

    /// The layer's name and, where it was read, what it reports.
    private var title: String {
        tells.map { "\(layer.title) \($0)" } ?? layer.title
    }

    private func pill(symbol: String, tint: Color, help: String) -> some View {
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

    /// The pill's fill behind its tint.
    static let fill = 0.15
}
