/// Why Cuvee's library in front of D3DMetal does nothing on this Mac.
///
/// It is its author's own, not open source, and works only where a Cuvee they
/// released is in the Applications folder, or in the one in the user's home.
/// The engine looks for one as the library does. The switches with a part in
/// the library can still be turned, as moving Cuvee is all it takes.
public enum LibraryHold: Sendable, Hashable {
    /// This Cuvee is a release, but it is somewhere else.
    case cuveeElsewhere
    /// This Cuvee is a development build, and no release is there.
    case noRelease

    /// Nil where the library works; `kind` is what this Cuvee is.
    init?(libraryWorks: Bool, kind: BuildKind) {
        guard !libraryWorks else { return nil }
        self = kind == .release ? .cuveeElsewhere : .noRelease
    }

    /// Said under each such switch while it is on, with the way out.
    public var warning: String {
        switch self {
        case .cuveeElsewhere:
            "It has no effect until Cuvee.app is in the Applications folder. Move it there, then start the game again."
        case .noRelease:
            "It has no effect with this development build alone. Put a released Cuvee.app in the Applications "
                + "folder too, then start the game again."
        }
    }
}
