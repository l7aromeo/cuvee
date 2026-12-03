import AppKit
import CuveeKit
import SwiftUI

/// What games are told about the graphics card: the card Wine names, its
/// driver, and a pill per layer saying what that layer reports. Why a layer
/// could not be read is said in words under the pills. A layer that tells
/// games something else is the most important thing a page can show, so it
/// heads the card in the engine's words.
struct GamesSeeCard: View {
    let model: AppModel
    /// The runner whose page shows the card, whose rows its remedies tick.
    let runner: Runner
    let seen: Loadable<GamesSee>?
    /// A bottle's row shows a smaller card.
    var compact = false

    /// The card name's size: large on a runner's page, smaller in a row.
    private var headlineSize: CGFloat { compact ? 16 : 22 }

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

    @ViewBuilder private func content(_ games: GamesSee) -> some View {
        VStack(alignment: .leading, spacing: compact ? 6 : 10) {
            VStack(alignment: .leading, spacing: compact ? 6 : 10) {
                if !compact {
                    Text("Games see").font(PageType.secondary).foregroundStyle(Palette.secondaryInk)
                }
                // The pills go under the card's name when one line cannot
                // hold both.
                ViewThatFits(in: .horizontal) {
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        headline(games)
                        Spacer(minLength: 8)
                        pills(games)
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        headline(games)
                        pills(games)
                    }
                }
                if games.card == nil, let why = games.readings.first(where: { $0.layer == .wine })?.whyUnknown {
                    Text(why).font(PageType.secondary).foregroundStyle(Palette.secondaryInk)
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
                DisagreementBlock(model: model, runner: runner, disagreements: games.disagreeing, compact: compact)
            }
        }
        // On a page the card spans the column like the cards below it.
        .frame(maxWidth: compact ? nil : .infinity, alignment: .leading)
        .padding(compact ? 0 : 16)
        .background {
            if !compact { Palette.card.clipShape(.rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous)) }
        }
    }

    /// The card Wine names and its driver, read as one element.
    private func headline(_ games: GamesSee) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(games.card ?? "No NVIDIA card")
                .font(.system(size: headlineSize, weight: .semibold))
                .tracking(PageType.titleTracking)
                .foregroundStyle(Palette.ink)
            if let driver = games.driver {
                Text("Driver \(driver)").font(PageType.secondary).foregroundStyle(Palette.secondaryInk)
            }
        }
        .accessibilityElement(children: .combine)
    }

    private func pills(_ games: GamesSee) -> some View {
        HStack(spacing: 6) {
            ForEach(GamesSeeLayer.allCases, id: \.self) { layer in
                LayerPill(layer: layer, tells: games.tells(of: layer), status: games.status(of: layer))
            }
        }
    }
}

/// The warning that layers disagree: orange, above everything else in the
/// card's body, with each of the engine's sentences and what fixes it: a
/// button that queues the row whose Apply makes it agree, or the setting
/// and file to change where Cuvee changes nothing.
private struct DisagreementBlock: View {
    let model: AppModel
    let runner: Runner
    let disagreements: [Disagreement]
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
                    ForEach(disagreement.remedies, id: \.self) { remedy in
                        RemedyLine(model: model, runner: runner, remedy: remedy)
                    }
                }
                .padding(.leading, 22)
            }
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
