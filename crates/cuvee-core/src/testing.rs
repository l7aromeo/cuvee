//! Made-up stand-ins for what the engine reaches outside this process, for
//! the tests of crates built on this one: a server on this Mac answering as
//! Apple, Apple's GPTK image, a CrossOver bundle, and fakes for the checks
//! that run macOS's tools. A process probe is left to the caller, as the
//! public `ProcessProbe` trait takes one line to fake. It also gives every
//! test its folders ([`tempdir`]). Built only with the `test-support`
//! feature, so no release carries them.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub mod sample;
mod scratch;
pub(crate) mod server;

pub use crate::patch::testing::FakeSigner;
pub(crate) use scratch::holds;
pub use scratch::{sample_tempdir, tempdir};
pub use server::{Route, Seen, Server, answer, redirect};

use crate::dmg::testing::compressed;

/// The owner's immutable flag on a file, which no one may then remove,
/// cleared when dropped, so a test that fails still leaves a folder the
/// sweep can remove.
#[cfg(test)]
pub(crate) struct Immutable(PathBuf);

#[cfg(test)]
impl Immutable {
    pub(crate) fn set(path: &Path) -> Immutable {
        chflags("uchg", path);
        Immutable(path.to_path_buf())
    }
}

#[cfg(test)]
impl Drop for Immutable {
    fn drop(&mut self) {
        chflags("nouchg", &self.0);
    }
}

#[cfg(test)]
fn chflags(flag: &str, path: &Path) {
    let status = std::process::Command::new("chflags")
        .arg(flag)
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success(), "chflags {flag} {}", path.display());
}
use crate::gptk::Verifier;
use crate::gptk::install::testing::{Gptk, ORIGINAL_SITE};

/// Where GPTK's library folder is in Apple's image.
const IMAGE_LIB: &str = "redist/lib";
/// The volume name of the made-up image.
const IMAGE_NAME: &str = "GPTK";
/// The made-up images' files among what a test run shares: without the
/// Arm half, and with it.
const IMAGE_FILE: &str = "gptk.dmg";
const ARM_IMAGE_FILE: &str = "gptk-arm.dmg";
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
/// made-up GPTK, its DLLs unsigned but DLSS, as Apple ships them. Making
/// it takes about a second, so a test run makes it once and every test of
/// the run reads that.
pub fn gptk_image() -> Vec<u8> {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    IMAGE
        .get_or_init(|| made_up_image(IMAGE_FILE, false))
        .clone()
}

/// [`gptk_image`] with the Arm half, CrossArchitecture included, as from
/// 4.0 beta 4.
pub fn gptk_arm_image() -> Vec<u8> {
    static IMAGE: OnceLock<Vec<u8>> = OnceLock::new();
    IMAGE
        .get_or_init(|| made_up_image(ARM_IMAGE_FILE, true))
        .clone()
}

fn made_up_image(file: &str, arm: bool) -> Vec<u8> {
    scratch::shared(file, |path| {
        let dir = tempdir();
        let image = compressed(dir.path(), IMAGE_NAME, |source| {
            let lib = source.join(IMAGE_LIB);
            let gptk = Gptk::image(ORIGINAL_SITE, IMAGE_BUILD);
            gptk.write(&lib);
            if arm {
                gptk.write_arm(&lib, true);
            }
        });
        std::fs::rename(image, path).unwrap();
    })
}

/// Gives the made-up CrossOver at `app` an arm64 Wine, whose library loads
/// D3DMetal in Arm bottles when `hooked`, as from CrossOver 27.0.0.41428,
/// and does not otherwise, as in 27.0.0.41303.
pub fn arm_wine(app: &Path, hooked: bool) {
    let wine = app.join(BUNDLE_LIB).join("wine/aarch64-unix");
    std::fs::create_dir_all(&wine).unwrap();
    let mut library = b"made-up arm64 Wine library, naming none of GPTK's variables ".to_vec();
    if hooked {
        library.extend_from_slice(crate::crossover::GPTK_HOOK);
    }
    std::fs::write(wine.join(crate::crossover::ARM_GPTK_HOOK_LIBRARY), library).unwrap();
}

/// Leaves a throwaway signing chain's root where an engine with `home` as
/// its home folder keeps its chain.
pub fn keep_signing_chain(home: &Path) {
    let paths = crate::Paths::under_home(home);
    crate::signing::testing::keep_root(&paths.signing(), crate::signing::testing::identity());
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
