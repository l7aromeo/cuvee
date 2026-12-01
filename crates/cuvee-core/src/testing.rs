//! Made-up stand-ins for what the engine reaches outside this process, for
//! the tests of crates built on this one: a server on this Mac answering as
//! Apple, Apple's GPTK image, a CrossOver bundle, and fakes for the checks
//! that run macOS's tools. A process probe is left to the caller, as the
//! public `ProcessProbe` trait takes one line to fake. Built only with the
//! `test-support` feature, so no release carries them.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) mod server;

pub use crate::dmg::testing::hdiutil_lock;
pub use crate::patch::testing::FakeSigner;
pub use server::{Route, Seen, Server, answer, redirect};

use crate::dmg::testing::compressed;
use crate::gptk::Verifier;
use crate::gptk::install::testing::{Gptk, ORIGINAL_SITE};

/// Where GPTK's library folder is in Apple's image.
const IMAGE_LIB: &str = "redist/lib";
/// The volume name of the made-up image.
const IMAGE_NAME: &str = "GPTK";
/// Tells the made-up image's DLLs from CrossOver's own.
const IMAGE_BUILD: u8 = 2;
/// The made-up D3DMetal build in a CrossOver bundle's GPTK folders: the
/// current one, and CodeWeavers' D3DMetal 3 fallback.
const BUNDLE_BUILD: u8 = 1;
const FALLBACK_BUILD: u8 = 7;
/// Where a CrossOver bundle keeps its libraries.
const BUNDLE_LIB: &str = "Contents/SharedSupport/CrossOver/lib";

/// Accepts Apple's signature on any D3DMetal: the made-up one carries none.
#[derive(Debug, Default, Clone, Copy)]
pub struct AcceptApple;

impl Verifier for AcceptApple {
    fn verify_apple(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

/// Apple's GPTK image as a test serves it: a compressed disk image of a
/// made-up GPTK, its DLLs unsigned but DLSS, as Apple ships them. Made once
/// per process with hdiutil, which takes seconds.
pub fn gptk_image() -> Vec<u8> {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let _hdiutil = hdiutil_lock();
            let dir = scratch_dir();
            let image = compressed(&dir, IMAGE_NAME, |source| {
                Gptk::image(ORIGINAL_SITE, IMAGE_BUILD).write(&source.join(IMAGE_LIB));
            });
            let data = std::fs::read(image).unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
            data
        })
        .clone()
}

/// A made-up CrossOver bundle, `<dir>/Applications/<name>.app` of
/// `version`, holding CrossOver's own GPTK and its D3DMetal 3 fallback.
pub fn crossover_bundle(dir: &Path, name: &str, version: &str) -> PathBuf {
    let app = dir.join("Applications").join(format!("{name}.app"));
    let lib = app.join(BUNDLE_LIB);
    std::fs::create_dir_all(lib.join("wine/x86_64-unix")).unwrap();
    let mut info = plist::Dictionary::new();
    info.insert(
        "CFBundleIdentifier".into(),
        "com.codeweavers.CrossOver".into(),
    );
    info.insert("CFBundleVersion".into(), version.into());
    plist::Value::Dictionary(info)
        .to_file_xml(app.join("Contents/Info.plist"))
        .unwrap();
    Gptk::crossover(ORIGINAL_SITE, BUNDLE_BUILD).write(&lib.join("apple_gptk"));
    Gptk::crossover(ORIGINAL_SITE, FALLBACK_BUILD).write(&lib.join("apple_gptk3"));
    app
}

/// A new empty folder in the system's temporary folder, for this process
/// alone.
fn scratch_dir() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cuvee-test-support-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
