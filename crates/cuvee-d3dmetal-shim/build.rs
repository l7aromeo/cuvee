//! Puts the library in front of Apple's D3DMetal.
//!
//! The library exports every name of D3DMetal's besides its own. The linker
//! takes D3DMetal's own name from `D3DMetal.tbd`, so nothing of Apple's is
//! needed to build.

fn main() {
    println!("cargo:rerun-if-changed=D3DMetal.tbd");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    println!("cargo:rustc-cdylib-link-arg=-Wl,-reexport_library,{folder}/D3DMetal.tbd");
    println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@loader_path/cuvee-d3dmetal.dylib");
}
