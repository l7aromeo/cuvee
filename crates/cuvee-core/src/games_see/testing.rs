//! Made-up binaries holding each form games_see knows at their sites, for
//! its tests and the sample disks.

use std::fs;
use std::path::{Path, PathBuf};

use super::{SitesFor, other_forms};
use crate::crossover::testing::crossover_bundle;
use crate::dxmt::nvapi::testing::Dll;
use crate::gptk::mirror::{PLACEHOLDER_AT, PLACEHOLDER_MARK};
use crate::identity::{CROSSOVER_EARLIER, GpuIdentity};
use crate::macho::testing::image;
use crate::patch::testing::VENDOR;
use crate::patch::{Inspection, Site};
use crate::sites::testing::{D3dmetalBuild, d3dmetal_image, win32u_data, yaagl_winemac_text};

const CROSSOVER: GpuIdentity = GpuIdentity::CROSSOVER;

/// What a site is made to hold, given the bytes there now.
pub(crate) type Form = fn(&Site, &[u8]) -> Vec<u8>;

pub(crate) fn current(site: &Site, _: &[u8]) -> Vec<u8> {
    site.current.clone()
}

/// The first other form, or the bytes there where it left the site alone.
pub(crate) fn first_other(site: &Site, now: &[u8]) -> Vec<u8> {
    site.earlier[0].clone().unwrap_or_else(|| now.to_vec())
}

/// The last other form, or the bytes there where it left the site alone.
pub(crate) fn last_other(site: &Site, now: &[u8]) -> Vec<u8> {
    site.earlier
        .last()
        .cloned()
        .flatten()
        .unwrap_or_else(|| now.to_vec())
}

/// `path` with each site of `sites` holding what `form` gives it.
pub(crate) fn put(path: &Path, sites: &[Site], form: Form) {
    put_some(path, sites, form, usize::MAX);
}

/// As [`put`], for the first `count` sites only.
pub(crate) fn put_some(path: &Path, sites: &[Site], form: Form, count: usize) {
    let mut data = fs::read(path).unwrap();
    let ranges = Inspection::of(data.clone(), sites).site_ranges();
    assert_eq!(ranges.len(), sites.len(), "every site is found");
    for (range, site) in ranges.into_iter().zip(sites).take(count) {
        let bytes = form(site, &data[range.clone()]);
        data[range].copy_from_slice(&bytes);
    }
    fs::write(path, data).unwrap();
}

/// A CrossOver binary's sites with the other forms games_see accepts:
/// Yaagl's identity first where it fits, then the earlier ones.
pub(crate) fn crossover_sites(sites_for: SitesFor) -> Vec<Site> {
    sites_for(
        &CROSSOVER,
        &other_forms(sites_for, &CROSSOVER, CROSSOVER_EARLIER),
    )
    .unwrap()
}

/// A Wine placeholder DLL, as CrossOver leaves in system32.
pub(crate) fn placeholder() -> Vec<u8> {
    let mut data = vec![0u8; 1032];
    data[..2].copy_from_slice(b"MZ");
    data[PLACEHOLDER_AT..PLACEHOLDER_AT + PLACEHOLDER_MARK.len()].copy_from_slice(PLACEHOLDER_MARK);
    data
}

/// A Mach-O image no form of any site explains.
pub(crate) fn unknown_build() -> Vec<u8> {
    image(&[0x90; 128], VENDOR)
}

/// Where a made-up CrossOver at `app` keeps its parts.
pub(crate) struct CrossOverAt<'a>(pub(crate) &'a Path);

impl CrossOverAt<'_> {
    pub(crate) fn lib(&self) -> PathBuf {
        self.0.join("Contents/SharedSupport/CrossOver/lib")
    }

    pub(crate) fn unix(&self, name: &str) -> PathBuf {
        self.lib().join("wine/x86_64-unix").join(name)
    }

    pub(crate) fn d3dmetal(&self, folder: &str) -> PathBuf {
        self.lib()
            .join(folder)
            .join("external/D3DMetal.framework/Versions/A/D3DMetal")
    }

    pub(crate) fn nvapi(&self) -> PathBuf {
        self.lib().join("dxmt/x86_64-windows/nvapi64.dll")
    }
}

/// The GPTK folders a CrossOver bundle has, in the order it uses them.
pub(crate) const GPTK_FOLDERS: [&str; 2] = ["apple_gptk", "apple_gptk3"];

/// A CrossOver bundle at `app` whose Wine is a build the engine knows, as
/// shipped, with the first `gptk` GPTK folders holding an original
/// D3DMetal 4.0b3, and DXMT's NVAPI as shipped when `dxmt`.
pub(crate) fn crossover(app: &Path, gptk: usize, dxmt: bool) {
    crossover_bundle(app, true);
    let at = CrossOverAt(app);
    for folder in GPTK_FOLDERS.into_iter().take(gptk) {
        write(
            &at.d3dmetal(folder),
            &d3dmetal_image(D3dmetalBuild::V4b3, 0, 0),
        );
    }
    if dxmt {
        write(&at.nvapi(), &Dll::shipped().bytes());
    }
}

/// Where a made-up Yaagl edition in `data` keeps its parts.
pub(crate) struct YaaglAt<'a>(pub(crate) &'a Path);

impl YaaglAt<'_> {
    pub(crate) fn unix(&self, name: &str) -> PathBuf {
        self.0.join("wine/lib/wine/x86_64-unix").join(name)
    }

    pub(crate) fn nvapi(&self) -> PathBuf {
        self.0.join("dxmt/nvapi64.dll")
    }

    pub(crate) fn conf(&self) -> PathBuf {
        self.0.join("dxmt.conf")
    }

    pub(crate) fn user_reg(&self) -> PathBuf {
        self.0.join("wineprefix/user.reg")
    }
}

/// A Wine prefix's user.reg as Yaagl's Wine writes it.
pub(crate) const YAAGL_USER_REG: &str = "WINE REGISTRY Version 2\n\n[Environment] 1781836210\n#time=1dcff938ce09c34\n\"TEMP\"=\"C:\\\\Temp\"\n";
/// The line that turns DXMT's NVIDIA switch on in a prefix.
pub(crate) const NVEXT: &str = "\"DXMT_ENABLE_NVEXT\"=\"1\"\n";

/// A Yaagl edition in `data` with original Wine, DXMT as shipped, and a
/// prefix whose NVIDIA switch is off.
pub(crate) fn yaagl(data: &Path) {
    let at = YaaglAt(data);
    write(
        &at.unix(super::WINEMAC),
        &image(&yaagl_winemac_text(YAAGL_DISPLACEMENT), VENDOR),
    );
    write(&at.unix(super::WIN32U), &image(&win32u_data(), VENDOR));
    write(&at.user_reg(), YAAGL_USER_REG.as_bytes());
    write(&at.nvapi(), &Dll::shipped().bytes());
}

/// The displacement Yaagl's made-up winemac.so carries: any value, since
/// the engine masks it.
const YAAGL_DISPLACEMENT: u8 = 0x5A;

/// A CrossOver bottle at `dir` with `env` in its environment and
/// CrossOver's placeholder as system32's nvapi64.dll.
pub(crate) fn bottle(dir: &Path, env: &str) {
    write(
        &dir.join("cxbottle.conf"),
        format!("[Bottle]\n\"WineArch\" = \"win64\"\n\n[EnvironmentVariables]\n{env}").as_bytes(),
    );
    write(&system32(dir).join("nvapi64.dll"), &placeholder());
}

/// A bottle's system32.
pub(crate) fn system32(dir: &Path) -> PathBuf {
    dir.join("drive_c/windows/system32")
}

/// `data` at `path`, making its folders.
fn write(path: &Path, data: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, data).unwrap();
}
