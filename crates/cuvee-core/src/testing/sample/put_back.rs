//! putBack and putBackWaiting: a D3DMetal and a DXMT bottle that took
//! Cuvee's GPTK and DXMT from CrossOver 26.3, whose copies CrossOver then
//! put its own placeholders over when it updated the bottles. In putBack
//! the CrossOver still has Cuvee's builds, so ticking a bottle's row copies
//! them again; in putBackWaiting its own are back, so the row says which
//! Component to tick first.

use super::*;
use crate::apple::{AppleCookies, GPTK_NAME_PREFIX, GptkRelease, ListingDate};
use crate::gptk::GptkVersion;
use crate::gptk::install::testing::DLSS_IN_IMAGE;
use crate::gptk::mirror::MIRRORED;
use crate::jobs::{DxmtBottles, GptkBottles};
use crate::testing::AcceptApple;

/// The bottles, named for the backend each runs.
const D3DMETAL_BOTTLE: &str = "D3DMetal";
const DXMT_BOTTLE: &str = "DXMT";
/// The GPTK release Cuvee installs, as Apple's listing writes its version,
/// and the D3DMetal it carries.
pub(super) const GPTK_RELEASE: &str = "4.0 beta 3";
const GPTK_D3DMETAL: D3dmetalBuild = D3dmetalBuild::V4b3;
/// When Apple's listing last changed the release's entry; any date does.
const GPTK_LISTED: ListingDate = ListingDate {
    year: 2026,
    month: 11,
    day: 30,
    hour: 18,
    minute: 19,
};
/// The image's path on Apple's host, in the listing's shape. Its file's
/// name is what Downloads keeps the image under.
const GPTK_REMOTE_PATH: &str = "/Developer_Tools/Sample_Kit/Sample_Kit.dmg";
/// The image's volume, and where GPTK's library folder is in it.
const GPTK_VOLUME: &str = "GPTK";
const GPTK_IMAGE_LIB: &str = "redist/lib";
/// The image's file system, as Apple's GPTK images have it.
const IMAGE_FS: &str = "HFS+";
/// Tells the image's DLLs from CrossOver's own, which are variant 1.
const GPTK_IMAGE_VARIANT: u8 = 2;

pub(super) fn put_back(disk: &Disk) {
    copied_then_put_back(disk, false);
}

pub(super) fn put_back_waiting(disk: &Disk) {
    copied_then_put_back(disk, true);
}

/// [`CuveesBuilds`]; CrossOver's own put back first when `restored`; then
/// CrossOver's update of both bottles.
fn copied_then_put_back(disk: &Disk, restored: bool) {
    let CuveesBuilds {
        engine,
        crossover,
        bottles,
        ..
    } = CuveesBuilds::install(disk);
    if restored {
        let record = Record::default();
        engine
            .restore_gptk(std::slice::from_ref(&crossover), &[], &record)
            .unwrap();
        record.done("CrossOver's own GPTK");
        let record = Record::default();
        engine.restore_dxmt(&[crossover], &[], &record).unwrap();
        record.done("CrossOver's own DXMT");
    }
    for bottle in &bottles {
        crossover_update(disk, bottle);
    }
}

/// CrossOver 26.3 given Cuvee's GPTK and DXMT, which the D3DMetal and the
/// DXMT bottle copied.
pub(super) struct CuveesBuilds {
    /// The engine that installed them, which takes the disk's D3DMetal.
    pub(super) engine: Engine,
    pub(super) crossover: PathBuf,
    /// The D3DMetal bottle, then the DXMT one.
    pub(super) bottles: [PathBuf; 2],
    pub(super) dxmt: DxmtBuild,
}

impl CuveesBuilds {
    /// Makes them on `disk`, signing every vendor file there first.
    pub(super) fn install(disk: &Disk) -> CuveesBuilds {
        let crossover = disk.crossover(&CrossOverSpec {
            name: CROSSOVER,
            version: RELEASE_VERSION,
            wine: RELEASE_WINE,
            known_wine: true,
            gptk: &[(APPLE_GPTK, D3dmetal::Known(D3dmetalBuild::V3))],
            dxmt: Some(Dll::shipped()),
        });
        let bottles = [
            disk.crossover_bottle(D3DMETAL_BOTTLE, D3DMETAL_ENV),
            disk.crossover_bottle(DXMT_BOTTLE, &format!("{DXMT_ENV}{NVEXT_ENV}")),
        ];
        disk.sign_vendor_files();
        // The made-up D3DMetal carries no signature of Apple's to check.
        let engine = disk.engine().with_verifier(Box::new(AcceptApple));
        let release = keep_gptk(disk, &engine);
        let record = Record::default();
        engine
            .install_gptk(
                &[(crossover.clone(), Card::Rtx4090)],
                Some(GptkBottles {
                    source: &crossover,
                    bottles: &bottles[..1],
                }),
                &release,
                &mut AppleCookies::default(),
                &record,
                &CancelToken::new(),
            )
            .unwrap();
        record.done("GPTK into CrossOver and its D3DMetal bottle");
        let build = disk.keep_dxmt(&engine, &Dll::shipped());
        let record = Record::default();
        engine
            .install_dxmt(
                Some(&build),
                &[(crossover.clone(), Card::Rtx4090)],
                Some(DxmtBottles {
                    source: &crossover,
                    bottles: &bottles[1..],
                }),
                false,
                &record,
                &CancelToken::new(),
            )
            .unwrap();
        record.done("DXMT into CrossOver and its DXMT bottle");
        CuveesBuilds {
            engine,
            crossover,
            bottles,
            dxmt: build,
        }
    }
}

/// Apple's GPTK image of GPTK_RELEASE, kept in Downloads by `engine` as an
/// install that downloaded it keeps it.
pub(super) fn keep_gptk(disk: &Disk, engine: &Engine) -> GptkRelease {
    let release = gptk_release();
    let image = apples_image(disk, |source| {
        apples_gptk(disk, &source.join(GPTK_IMAGE_LIB));
    });
    engine.keep_gptk(&release, &image).unwrap();
    std::fs::remove_dir_all(&disk.scratch).unwrap();
    release
}

/// GPTK_RELEASE as Apple's listing gives it.
fn gptk_release() -> GptkRelease {
    GptkRelease {
        name: format!("{GPTK_NAME_PREFIX}{GPTK_RELEASE}"),
        version: GptkVersion::parse(GPTK_RELEASE).unwrap(),
        date: GPTK_LISTED,
        remote_path: GPTK_REMOTE_PATH.into(),
    }
}

/// A compressed image of the folder `fill` fills, in the disk's scratch
/// folder. Made with `hdiutil create` as Apple's are: `diskutil image
/// create` makes no HFS+ image, and `makehybrid` gives every file Finder
/// information, which codesign refuses when the engine signs D3DMetal's
/// framework.
fn apples_image(disk: &Disk, fill: impl FnOnce(&Path)) -> PathBuf {
    let dir = disk.scratch.join("gptk-image");
    let source = dir.join("source");
    std::fs::create_dir_all(&source).unwrap();
    fill(&source);
    let plain = dir.join("plain.dmg");
    let mut create = Command::new(crate::fsx::HDIUTIL);
    create
        .args(["create", "-fs", IMAGE_FS, "-volname", GPTK_VOLUME])
        .arg("-srcfolder")
        .arg(&source)
        .arg(&plain);
    crate::dmg::testing::run(create);
    let image = dir.join(format!("{GPTK_VOLUME}.dmg"));
    crate::dmg::testing::compress(&plain, &image);
    image
}

/// GPTK's library folder as Apple's image holds it: its DLLs unsigned but
/// DLSS, under its MetalFX name, and D3DMetal in a framework codesign
/// signs as a bundle, as the engine does when it installs it.
fn apples_gptk(disk: &Disk, dir: &Path) {
    let d3dmetal = D3dmetal::Known(GPTK_D3DMETAL);
    let tree = Gptk {
        modules: None,
        d3dmetal: unsigned(&d3dmetal.bytes()),
        opens_another: d3dmetal.opens_another(),
        dlss: DLSS_IN_IMAGE,
        variant: GPTK_IMAGE_VARIANT,
    };
    std::fs::create_dir_all(dir).unwrap();
    tree.write(dir);
    let framework = dir.join(D3DMETAL_FRAMEWORK);
    // codesign writes the framework's own when it signs it.
    std::fs::remove_dir_all(framework.join("Versions/A/_CodeSignature")).unwrap();
    let mut info = plist::Dictionary::new();
    for (key, value) in [
        ("CFBundleExecutable", D3DMETAL),
        ("CFBundleIdentifier", D3DMETAL_ID),
        ("CFBundlePackageType", FRAMEWORK_TYPE),
        ("CFBundleShortVersionString", d3dmetal.version()),
    ] {
        info.insert(key.into(), value.into());
    }
    let mut plist = Vec::new();
    plist::Value::Dictionary(info)
        .to_writer_xml(&mut plist)
        .unwrap();
    disk.write(&framework.join("Versions/A/Resources/Info.plist"), &plist);
    std::os::unix::fs::symlink("Versions/Current/Resources", framework.join("Resources")).unwrap();
}

/// What CrossOver does to a bottle when it updates it for another Wine:
/// every NVIDIA DLL in its system32 becomes Wine's placeholder again.
fn crossover_update(disk: &Disk, bottle: &Path) {
    for dll in MIRRORED {
        let path = system32(bottle).join(dll);
        if path.exists() {
            disk.write(&path, &placeholder());
        }
    }
}

#[cfg(test)]
mod tests;
