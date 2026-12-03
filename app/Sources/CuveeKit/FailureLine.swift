/// How a row says that a change failed. The engine names every file and
/// why, with full paths, which can run to many lines; the row says it in one
/// sentence and keeps the engine's words behind Details.
public enum FailureLine {
    /// The row's sentence for a failure too long to show whole. Each file is
    /// written whole or not at all and put back when signing fails, so a
    /// file it could not change is as it was.
    public static let summary = "Failed; the files it could not change are as they were."

    /// The longest failure the row shows whole: about two lines of the row
    /// at the window's narrowest.
    static let longestShown = 120

    /// True when `why` is too long to show whole on the row.
    public static func hasDetails(_ why: String) -> Bool {
        why.count > longestShown || why.contains("\n")
    }

    /// The row's sentence for a failure of `why`: the reason itself when it
    /// is short, which keeps a way forward such as "Sign in again" in view.
    public static func headline(_ why: String) -> String {
        hasDetails(why) ? summary : "Failed: \(why)"
    }
}
