/// The accessibility identifiers the window gives the elements its UI tests
/// find, each set by a view and read by a test from here, so the two cannot
/// drift apart. An element a test can find by a label nothing else carries
/// needs none.
///
/// A target of its own, with no dependencies, so the UI test bundle links it
/// without the engine.
public enum AccessibilityID {
    /// A runner page's title. It reads the runner's name, as the sidebar
    /// row that opens the page does.
    public static let runnerPageTitle = "runner-page.title"
}
