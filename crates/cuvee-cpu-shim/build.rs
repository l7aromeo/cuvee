//! Names the library the way Wine's patched `ntdll.so` loads it.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    // ntdll.so's load command names @loader_path and this file, and the
    // engine knows the library by this install name. The arm64 ntdll.so has
    // room for a short one only.
    let file = match (os.as_str(), arch.as_str()) {
        ("macos", "x86_64") => "cuvee.dylib",
        ("macos", "aarch64") => "cv",
        _ => return,
    };
    println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@loader_path/{file}");
}
