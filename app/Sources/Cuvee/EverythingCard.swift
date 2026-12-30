import CuveeIdentifiers
import CuveeKit
import SwiftUI

/// The switch at the top of a runner's page that turns on everything the
/// page has, on a surface of its own above what it turns on, with one line
/// under it that names the parts.
struct EverythingCard: View {
    @Bindable var model: AppModel
    let runner: Runner

    var body: some View {
        let hint = model.everythingHint(on: runner)
        SwitchRow(
            title: AppModel.everythingTitle, info: InfoText.everything(runner.kind),
            isOn: Binding(
                get: { model.everythingShown(on: runner) },
                set: { model.setEverythingShown($0, on: runner) }),
            isHeld: hint != nil, hint: hint, identifier: AccessibilityID.everythingSwitch
        ) {
            EmptyView()
        } lines: {
            Text(model.everythingLine(on: runner))
                .font(PageType.secondary)
                .foregroundStyle(Palette.secondaryInk)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier(AccessibilityID.everythingLine)
        }
        .font(PageType.body)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Palette.card, in: .rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
    }
}
