import Foundation

/// A note a runner's page shows over its foot, above the footer: what
/// keeps its controls from working now, or what is left to do outside them.
public enum RunnerNote: Sendable, Hashable {
    /// The last check of the disk failed; every state shown is an earlier
    /// check's. With Try Again.
    case checkFailed(String)
    /// A run is going; every control waits for it.
    case busy(String)
    /// macOS will not let Cuvee change this CrossOver's bundle. With Open
    /// Settings and Check Again.
    case appManagement(String)
    /// What keeps the whole runner from being changed, said once for it.
    case blocker(String)
    /// Wine processes a removed CrossOver left running. With Force Quit.
    case leftover(String)

    /// The note's sentence, as shown and as VoiceOver announces it.
    public var text: String {
        switch self {
        case .checkFailed(let text), .busy(let text), .appManagement(let text), .blocker(let text),
            .leftover(let text):
            text
        }
    }

    /// True for a warning; a run going on is only a note.
    public var isWarning: Bool {
        if case .busy = self { false } else { true }
    }
}

extension AppModel {
    /// The notes `runner`'s page shows, most pressing first: a failed check
    /// first, since every state under it is an earlier check's; then a run
    /// going on; then what keeps this runner from being changed, App
    /// Management before any other blocker; then leftover processes.
    public func notes(of runner: Runner) -> [RunnerNote] {
        var notes: [RunnerNote] = []
        if let failed = checkFailedNote { notes.append(.checkFailed(failed)) }
        if let busy = busyNote { notes.append(.busy(busy)) }
        if runner.kind == .crossover, needsAppManagement {
            notes.append(.appManagement("Cuvee needs App Management to change \(runner.name)."))
        } else if let blocker = runner.blockers.first {
            notes.append(.blocker(blocker.message))
        }
        if let leftover = leftoverNote(of: runner) { notes.append(.leftover(leftover)) }
        return notes
    }
}
