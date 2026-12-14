//! Names the library the way CrossOver's patched `ntdll.so` loads it.

fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if os == "macos" && arch == "x86_64" {
        // ntdll.so's load command names @loader_path/cuvee.dylib, and the
        // engine knows the library by this install name.
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@loader_path/cuvee.dylib");
    }
}
