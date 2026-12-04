import Foundation

/// The part of the window that holds keyboard focus when Return is pressed.
public enum KeyArea: Sendable, CaseIterable {
    case sidebar
    /// A runner's page or Activity: its pickers, switches and checkboxes.
    case page
    /// The footer, where Apply is.
    case footer
    /// The Review sheet the footer opened, which confirms the plan.
    case review
}

/// What Return does.
public enum ReturnAction: Sendable, Equatable {
    case apply
    case nothing
}

extension AppModel {
    /// What Return does in `area`: Apply only in the footer and the Review
    /// sheet it opens. Elsewhere Return belongs to the control in focus and
    /// must never start downloads and patching.
    public func returnAction(in area: KeyArea) -> ReturnAction {
        switch area {
        case .footer, .review: applyBlockedReason == nil ? .apply : .nothing
        case .sidebar, .page: .nothing
        }
    }

    /// Return pressed in `area`; true when it applied.
    @discardableResult
    public func pressReturn(in area: KeyArea) async -> Bool {
        guard returnAction(in: area) == .apply else { return false }
        await apply()
        return true
    }
}
