import CuveeKit
import SwiftUI

/// Everything about one runner on one page: its header, its components
/// (GPU identity, GPTK, DXMT) and its family's bottles.
struct RunnerPage: View {
    @Bindable var model: AppModel
    let runner: Runner

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                header
                if let blocker = runner.blockers.first {
                    // Said once for the whole runner, not on every row.
                    Note(text: blocker.message, symbol: "exclamationmark.triangle.fill", tint: .orange)
                        .padding(.leading, -22)
                }
                Card(title: "Components") {
                    ForEach(Array(model.sections(of: runner).enumerated()), id: \.element) { index, section in
                        if index > 0 { Divider().overlay(Palette.hairline) }
                        ComponentRow(model: model, runner: runner, section: section)
                    }
                }
                if runner.kind.hasBottles {
                    BottlesCard(model: model, kind: runner.kind)
                }
            }
            .padding(24)
            .frame(maxWidth: 820, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Palette.page)
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(runner.name)
                    .font(BrandFont.serif(30, relativeTo: .largeTitle))
                    .foregroundStyle(Palette.ink)
                Text(RunnerText.detail(of: runner))
                    .font(.callout)
                    .foregroundStyle(Palette.secondaryInk)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
            }
            Spacer()
            Button("Restore Originals") { Task { await restoreAll() } }
                .disabled(restorable.isEmpty || model.run.isRunning)
                .help(
                    restorable.isEmpty
                        ? "Nothing of Cuvee's on this runner can be put back."
                        : "Put back the vendor's original files of every component Cuvee changed here.")
        }
    }

    /// The runner's components that Restore can put back.
    private var restorable: [PatchSection] {
        model.sections(of: runner).filter { model.canRestore(runner: runner, in: $0) }
    }

    private func restoreAll() async {
        for section in restorable {
            await model.restore(runner.path, in: section)
        }
    }
}

/// A titled group of rows on one surface, with hairlines between rows.
struct Card<Content: View>: View {
    let title: String
    var trailing: AnyView? = nil
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(title)
                    .font(.headline)
                    .foregroundStyle(Palette.ink)
                Spacer()
                trailing
            }
            VStack(alignment: .leading, spacing: 0) {
                content
            }
            .background(Palette.card, in: .rect(cornerRadius: 12))
            .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(Palette.hairline))
        }
    }
}

/// One component of a runner: its checkbox row and what belongs with it.
private struct ComponentRow: View {
    @Bindable var model: AppModel
    let runner: Runner
    let section: PatchSection

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let reason = model.unavailableReason(section) {
                NotYetNote(text: reason)
            }
            PatchRow(
                title: title,
                detail: detail,
                info: info,
                badge: badge,
                eligibility: model.eligibility(of: runner, in: section),
                isOn: Binding(
                    get: { model.isSelected(runner.path, in: section) },
                    set: { model.setSelected($0, runner.path, in: section) }),
                canRestore: model.canRestore(runner: runner, in: section),
                isBusy: model.run.isRunning,
                result: model.results[ResultKey(section, runner.path)],
                note: note,
                hidesReason: model.unavailableReason(section) != nil || !runner.blockers.isEmpty,
                restore: { Task { await model.restore(runner.path, in: section) } }
            )
            extras
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    @ViewBuilder private var extras: some View {
        switch section {
        case .wine:
            if runner.kind.hasBottles, model.bottles.contains(where: { $0.runner == runner.kind }) {
                BottleIdentityList(model: model, kind: runner.kind)
            }
        case .gptk:
            if model.unavailableReason(.gptk) == nil {
                GPTKVersionPicker(model: model).padding(.leading, 22)
                ChoiceScopeNote(text: "The version applies to every CrossOver install.")
            }
            if let progress = model.progress { DownloadRow(model: model, progress: progress).padding(.leading, 22) }
        case .dxmt:
            if model.unavailableReason(.dxmt) == nil {
                DXMTControls(model: model).padding(.leading, 22)
                ChoiceScopeNote(text: "The build and Direct3D 12 apply to every runner and bottle with DXMT.")
            }
        }
    }

    private var title: String {
        switch section {
        case .wine: "GPU identity"
        case .gptk: "Game Porting Toolkit"
        case .dxmt: "DXMT"
        }
    }

    private var detail: String {
        switch section {
        case .wine: "The graphics card games see"
        case .gptk: "D3DMetal for DirectX 11 and 12"
        case .dxmt: "DirectX 10 and 11 on Metal"
        }
    }

    private var info: String {
        switch section {
        case .wine: InfoText.wine(runner.kind)
        case .gptk: InfoText.gptkInstall
        case .dxmt: InfoText.dxmtInstall
        }
    }

    private var badge: StateBadge {
        switch section {
        case .wine: StateBadge.wine(runner.wine)
        case .gptk: StateBadge.component(runner.gptk, wanted: model.chosenGPTKVersion?.version)
        case .dxmt: StateBadge.component(runner.dxmt, wanted: model.chosenDXMTBuild?.shortName)
        }
    }

    private var note: String? {
        switch section {
        case .wine: RunnerText.lines([RunnerText.wineNote(runner.wine)] + runner.wineDetails)
        case .gptk: RunnerText.lines([RunnerText.gptkFoldersNote(runner.gptkFolders), RunnerText.gptkOriginalNote(runner)])
        case .dxmt: nil
        }
    }
}

/// The bottles of one runner family, each with a row per component it can
/// take. CrossOver's bottles are shared by every CrossOver install, so the
/// same bottles show on each CrossOver page.
struct BottlesCard: View {
    @Bindable var model: AppModel
    let kind: RunnerKind

    var body: some View {
        Card(
            title: "Bottles",
            trailing: AnyView(
                Button("Choose Bottle…") {
                    Task { if let url = await OpenPanel.chooseBottle() { await model.addBottle(at: url) } }
                }
                .controlSize(.small)
                .disabled(model.run.isRunning))
        ) {
            if bottles.isEmpty {
                Text("No \(kind.title) bottle uses D3DMetal or DXMT.")
                    .font(.callout)
                    .foregroundStyle(Palette.secondaryInk)
                    .padding(16)
            } else {
                Text("Shared by every \(kind.title) install.")
                    .font(.caption)
                    .foregroundStyle(Palette.secondaryInk)
                    .padding(.horizontal, 16)
                    .padding(.top, 10)
                ForEach(Array(bottles.enumerated()), id: \.element.id) { index, bottle in
                    if index > 0 { Divider().overlay(Palette.hairline) }
                    BottleRow(model: model, bottle: bottle)
                }
            }
        }
    }

    private var bottles: [Bottle] { model.pageBottles(of: kind) }
}

/// One bottle: a row per component it can take.
private struct BottleRow: View {
    @Bindable var model: AppModel
    let bottle: Bottle

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(bottle.name).font(.body.weight(.medium)).foregroundStyle(Palette.ink)
                Text("\(bottle.backend.title) · \(bottle.path.path(percentEncoded: false).abbreviatingHome)")
                    .font(.caption)
                    .foregroundStyle(Palette.secondaryInk)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            ForEach(sections, id: \.self) { section in
                PatchRow(
                    title: section == .gptk ? "Game Porting Toolkit" : "DXMT",
                    detail: section == .gptk ? "NVIDIA DLLs in system32" : "DXMT's DLLs in system32 and syswow64",
                    info: section == .gptk ? InfoText.gptkBottle : InfoText.dxmtBottle,
                    badge: badge(section),
                    eligibility: model.eligibility(of: bottle, in: section),
                    isOn: Binding(
                        get: { model.isSelected(bottle.path, in: section) },
                        set: { model.setSelected($0, bottle.path, in: section) }),
                    canRestore: model.canRestore(bottle: bottle, in: section),
                    isBusy: model.run.isRunning,
                    result: model.results[ResultKey(section, bottle.path)],
                    note: section == .gptk ? RunnerText.lines(bottle.gptkDetails) : nil,
                    hidesReason: model.unavailableReason(section) != nil,
                    restore: { Task { await model.restore(bottle.path, in: section) } }
                )
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    private var sections: [PatchSection] {
        PatchSection.allCases.filter { model.bottles(in: $0).contains(bottle) }
    }

    private func badge(_ section: PatchSection) -> StateBadge {
        switch section {
        case .gptk:
            bottle.gptkFiles.map(StateBadge.wine)
                ?? StateBadge.component(bottle.gptk, wanted: model.chosenGPTKVersion?.version)
        default:
            StateBadge.component(bottle.dxmt, wanted: model.chosenDXMTBuild?.shortName)
        }
    }
}

/// Says a picker's choice is shared by every page, not this runner's own.
private struct ChoiceScopeNote: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.caption)
            .foregroundStyle(Palette.secondaryInk)
            .padding(.leading, 22)
    }
}
