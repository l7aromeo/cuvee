/// The Rust patching engine as Swift sees it. The functions themselves are
/// the UniFFI bindings in `Generated/`, written by `just ffi`.
public enum Engine {
    /// Version of the engine the app was built with.
    public static var version: String { coreVersion() }
}
