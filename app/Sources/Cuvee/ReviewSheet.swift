import CuveeKit
import SwiftUI

/// Every queued change in full before Apply: what it does, what it
/// downloads, what it replaces, what it keeps for Restore and what it
/// cannot keep. Each line is what the engine read; none is guessed.
struct ReviewSheet: View {
    let model: AppModel
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Review").font(.title3.weight(.semibold)).foregroundStyle(Palette.ink)
                Text(model.queuedSummary).foregroundStyle(Palette.secondaryInk)
                if let consequences = model.consequences {
                    Text(consequences).font(PageType.secondary).foregroundStyle(Palette.secondaryInk)
                }
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(model.reviewItems) { item in ReviewCard(item: item) }
                    ForEach(model.leftOutReasons, id: \.self) { reason in
                        Label(reason, systemImage: "minus.circle")
                            .font(PageType.secondary)
                            .foregroundStyle(Palette.secondaryInk)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(minHeight: 160, maxHeight: 420)
            HStack {
                Spacer()
                Button("Cancel", action: close)
                    .keyboardShortcut(.cancelAction)
                // Return applies here: the sheet is what the footer opened
                // to confirm the plan.
                Button("Apply") {
                    close()
                    Task { await model.apply() }
                }
                .primaryButton()
                .keyboardShortcut(.defaultAction)
                .disabled(model.applyBlockedReason != nil)
                .help(model.applyBlockedReason ?? "Make the queued changes")
            }
        }
        .padding(20)
        .frame(width: 540)
        .background(Palette.page)
    }
}

/// One queued change: its section and target, then a line for each thing
/// the engine knows of it.
private struct ReviewCard: View {
    let item: ReviewItem

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(item.title).font(PageType.body.weight(.medium)).foregroundStyle(Palette.ink)
                Text(item.target).font(PageType.body).foregroundStyle(Palette.secondaryInk)
            }
            line(item.does, symbol: "arrow.right.circle.fill", tint: Palette.goldInk)
            line(item.downloads ?? "Downloads nothing.", symbol: "arrow.down.circle", tint: .secondary)
            if let replaces = item.replaces { line(replaces, symbol: "arrow.left.arrow.right", tint: .secondary) }
            if let keeps = item.keeps { line(keeps, symbol: "archivebox", tint: .secondary) }
            if let cannotKeep = item.cannotKeep {
                line(cannotKeep, symbol: "exclamationmark.triangle.fill", tint: .orange)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.card, in: .rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
    }

    private func line(_ text: String, symbol: String, tint: Color) -> some View {
        Label {
            Text(text).foregroundStyle(Palette.ink).fixedSize(horizontal: false, vertical: true)
        } icon: {
            Image(systemName: symbol).foregroundStyle(tint)
        }
        .font(PageType.secondary)
    }
}
