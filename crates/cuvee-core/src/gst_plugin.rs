//! The WMV and WMA decoder plugin for CrossOver's GStreamer, which the
//! switch that fixes in-game videos adds beside its `winegstreamer.dll`
//! change (see `video_decoder`).
//!
//! CrossOver ships no decoder for WMV video or WMA sound. The app carries
//! one, gst-libav with the WMV and WMA decoders of FFmpeg, built by
//! `tools/gst-plugin` as one file with a part for each processor. The
//! engine copies it into one folder of Cuvee's own that every runner
//! shares, and a line in each runner's `bin/wine` adds that folder to
//! `GST_PLUGIN_PATH`. The plugin names no library and binds to the
//! GStreamer `winegstreamer.so` has loaded, so the same file serves every
//! runner, and the line names neither a runner nor a processor.
//!
//! The rules, each tested in `gst_plugin::tests` or by the switch's tests:
//!
//! 1. A file at the plugin's place is Cuvee's only when it is a universal
//!    dylib of an x86_64 and an arm64 part, each carrying Cuvee's install
//!    name. Anything else is never written over or removed, from any
//!    runner.
//! 2. Cuvee's plugin with other code than this app's reads as written by an
//!    earlier version; turning the switch on writes this app's.
//! 3. The plugin is written as a new file beside its place, signed ad hoc
//!    and checked, then renamed over it: never written into. A game of
//!    another runner may have the old file loaded, and the rename leaves
//!    that file as it is.
//! 4. The plugin and its folder go only when no CrossOver the engine knows
//!    holds the line, each read from disk at that moment. One that cannot be
//!    read keeps them.

use std::path::{Path, PathBuf};

use crate::fsx::{self, fs};
use crate::macho::{self, HEADER_LEN, read_u32};
use crate::ntdll::cpu_type;
use crate::patch::Signer;
use crate::report::{FileState, Outcome};
use crate::runner::Arch;
use crate::script::{self, EDITS, Edit, GST_PLUGIN_EDIT_INDEX, Script, Side};

/// The plugins' folder below the home folder, for the line and the engine
/// alike.
macro_rules! folder_in_home {
    () => {
        "Library/Application Support/Cuvee/GStreamer"
    };
}

/// Where the plugin's folder is, below the home folder: in Cuvee's own
/// folder, so no file of CrossOver's app holds it and an update of
/// CrossOver leaves it.
pub(crate) const FOLDER_IN_HOME: &str = folder_in_home!();
/// The plugin's file name, as the app holds it and as it is installed.
pub(crate) const FILE: &str = "libgstlibav.dylib";
/// The install name `tools/gst-plugin` gives each part of the plugin
/// (`install-name.txt`), by which Cuvee's build is told from any other
/// gst-libav. Nothing loads it by this name.
pub(crate) const INSTALL_NAME: &str = "@rpath/cuvee-libgstlibav.dylib";
/// The identifier ad hoc signing gives the installed copy.
const IDENTIFIER: &str = "cuvee-gst-libav";
/// A Mach-O header's file type for a dynamic library (MH_DYLIB).
const MH_DYLIB: u32 = 6;
/// Offset of the file type in a Mach-O header.
const FILETYPE: usize = 12;
/// Offset of the number of load commands in a Mach-O header.
const NCMDS: usize = 16;
/// The load command that names a dylib itself (LC_ID_DYLIB).
const LC_ID_DYLIB: u32 = 0xD;

/// Why a file at the plugin's place is left alone, as a clause.
pub(crate) const NOT_OURS: &str = "a file Cuvee did not write is in its place";
/// Why the plugin cannot be added by a copy of Cuvee without it.
pub(crate) const NOT_IN_APP: &str = "Cuvee's WMV and WMA decoder is not in this copy of the app";

/// The line `bin/wine` sets GStreamer's own plugin folder with, which the
/// plugin's line goes after. It is the same in every CrossOver that ships
/// GStreamer, inside the block that runs only when the app holds it.
pub(crate) const ANCHOR: &str = "        $ENV{GST_PLUGIN_SYSTEM_PATH} = $gst_plugins_path;";

/// The edit that has a runner's GStreamer look in the plugins' folder too.
/// It adds the folder to `GST_PLUGIN_PATH` after any the bottle set, and
/// only where `HOME` is set, as it always is for a user's processes.
pub(crate) const LAUNCHER_EDIT: Edit = Edit {
    label: "WMV and WMA decoder",
    anchor: ANCHOR,
    anchor_name: "the line that sets GStreamer's own plugin folder",
    side: Side::After,
    lines: &[concat!(
        "        $ENV{GST_PLUGIN_PATH} = join(\":\", grep { defined and length } $ENV{GST_PLUGIN_PATH}, \"$ENV{HOME}/",
        folder_in_home!(),
        "\") if defined $ENV{HOME}; # Cuvee"
    )],
    earlier: &[],
};

/// The plugin of one home folder, and the app's own copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plugin {
    /// Where it is installed: [`FILE`] in [`FOLDER_IN_HOME`].
    pub installed: PathBuf,
    /// The app's own copy, when it has one.
    pub bundled: Option<PathBuf>,
}

impl Plugin {
    /// The plugin of the home folder `home`.
    pub(crate) fn under(home: &Path, bundled: Option<PathBuf>) -> Plugin {
        Plugin {
            installed: home.join(FOLDER_IN_HOME).join(FILE),
            bundled,
        }
    }

    /// The plugins' folder.
    pub(crate) fn folder(&self) -> &Path {
        self.installed.parent().unwrap_or(&self.installed)
    }

    /// The app's copy, read, when it is Cuvee's plugin.
    fn bundled_data(&self) -> Option<Vec<u8>> {
        let data = fs::read(self.bundled.as_ref()?).ok()?;
        is_plugin(&data).then_some(data)
    }

    /// Whether the app holds its plugin.
    pub(crate) fn in_app(&self) -> bool {
        self.bundled_data().is_some()
    }

    /// What is at the plugin's place: `Original` when nothing is.
    pub(crate) fn state(&self, signer: &dyn Signer) -> FileState {
        if !self.installed.exists() {
            return FileState::Original;
        }
        let data = match fs::read(&self.installed) {
            Ok(data) => data,
            Err(e) => {
                return FileState::Unrecognised {
                    reason: format!("it could not be read: {e}"),
                };
            }
        };
        if !is_plugin(&data) {
            return FileState::Unrecognised {
                reason: NOT_OURS.into(),
            };
        }
        let Some(bundled) = self.bundled_data() else {
            return FileState::Unrecognised {
                reason: format!("{NOT_IN_APP} to compare it with"),
            };
        };
        // Signing the installed copy changes each part's signature, which
        // the comparison sets aside.
        match macho::same_build_masked(&data, &bundled, &[], &[]) {
            Err(_) => FileState::PatchedEarlierIdentity,
            Ok(()) if signer.verify(&self.installed).is_ok() => FileState::Patched,
            Ok(()) => FileState::PatchedUnsigned,
        }
    }

    /// Signs a copy of the app's plugin beside its place and renames it
    /// over whatever is there, creating the folder.
    pub(crate) fn install(&self, signer: &dyn Signer) -> Outcome {
        let Some(bundled) = self.bundled_data() else {
            return Outcome::Refused {
                reason: format!("{NOT_IN_APP}, so nothing was changed."),
            };
        };
        let copy = fsx::temp_path(&self.installed);
        let done = (|| -> Result<(), String> {
            fs::create_dir_all(self.folder())
                .map_err(|e| format!("{} could not be created: {e}", self.folder().display()))?;
            let permissions = self
                .bundled
                .as_deref()
                .map(fs::metadata)
                .transpose()
                .map_err(|e| e.to_string())?
                .map(|m| m.permissions());
            fsx::write_new(&copy, &bundled, permissions).map_err(|e| e.to_string())?;
            signer.sign(&copy, Some(IDENTIFIER))?;
            signer.verify(&copy)?;
            fsx::rename(&copy, &self.installed).map_err(|e| e.to_string())
        })();
        match done {
            Ok(()) => Outcome::Patched,
            Err(why) => {
                let _ = fs::remove_file(&copy);
                Outcome::Failed {
                    reason: format!("it could not be put in place ({why}), so nothing was changed"),
                }
            }
        }
    }

    /// Removes the plugin, then its folder when nothing else is in it.
    pub(crate) fn remove(&self) -> Outcome {
        if !self.installed.exists() {
            return Outcome::Unchanged;
        }
        if let Err(reason) = fsx::remove_if_present(&self.installed) {
            return Outcome::Failed { reason };
        }
        // A folder holding anything else stays, with it.
        let _ = fs::remove_dir(self.folder());
        Outcome::Removed
    }
}

/// Whether the launcher `script` holds the plugin's line, in any form. A
/// launcher that is not there, or that has no place for the line, does
/// not; one that cannot be read, or is no launcher the engine knows, may,
/// so it says why instead.
pub(crate) fn holds_line(script: &Script) -> Result<bool, String> {
    if !script.installed.exists() {
        return Ok(false);
    }
    let data = fs::read(&script.installed)
        .map_err(|e| format!("{} could not be read: {e}", script.installed.display()))?;
    let reading = script::read(&data, EDITS).map_err(|reason| {
        format!(
            "{} is no launcher Cuvee knows: {reason}",
            script.installed.display()
        )
    })?;
    Ok(reading
        .held
        .get(GST_PLUGIN_EDIT_INDEX)
        .copied()
        .flatten()
        .is_some())
}

/// Whether `data` is Cuvee's plugin: a universal file of exactly an x86_64
/// and an arm64 dylib, each named [`INSTALL_NAME`].
pub(crate) fn is_plugin(data: &[u8]) -> bool {
    if !macho::is_universal(data) {
        return false;
    }
    let Ok(slices) = macho::slices(data) else {
        return false;
    };
    let mut cpus: Vec<u32> = slices.iter().map(|s| s.cpu).collect();
    cpus.sort_unstable();
    let mut wanted = vec![cpu_type(Arch::Intel), cpu_type(Arch::Arm)];
    wanted.sort_unstable();
    cpus == wanted
        && slices
            .iter()
            .all(|s| data.get(s.range.clone()).is_some_and(is_named_dylib))
}

/// Whether thin `data` is a dylib named [`INSTALL_NAME`].
fn is_named_dylib(data: &[u8]) -> bool {
    if macho::Image::parse(data).is_err() || read_u32(data, FILETYPE) != Some(MH_DYLIB) {
        return false;
    }
    let count = read_u32(data, NCMDS).unwrap_or_default();
    let mut at = HEADER_LEN;
    for _ in 0..count {
        let (Some(cmd), Some(size)) = (read_u32(data, at), read_u32(data, at + 4)) else {
            return false;
        };
        if cmd == LC_ID_DYLIB {
            return dylib_name(data, at, size as usize) == Some(INSTALL_NAME.as_bytes());
        }
        at += size as usize;
    }
    false
}

/// The name a dylib command at `at` of `size` bytes holds.
fn dylib_name(data: &[u8], at: usize, size: usize) -> Option<&[u8]> {
    let offset = read_u32(data, at + 8)? as usize;
    let name = data.get(at + offset..at + size)?;
    let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    name.get(..len)
}

/// Made-up plugins, for tests and the sample disk.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some parts serve only core's own tests")
)]
pub(crate) mod testing {
    use super::INSTALL_NAME;
    use crate::library::testing::named;
    use crate::macho::testing::{for_cpu, image, universal, unsigned};
    use crate::ntdll::cpu_type;
    use crate::runner::Arch;

    /// `CPU_SUBTYPE_ARM64_ALL`, which codesign needs on an arm64 part.
    const ARM64_ALL: u32 = 0;

    /// A plugin whose parts hold `code` and are named `name`, which
    /// codesign signs as it does the real one.
    pub(crate) fn plugin_named(code: &[u8], name: &str) -> Vec<u8> {
        let part = || named(unsigned(&image(code, &[])), name);
        let mut arm = for_cpu(part(), cpu_type(Arch::Arm));
        arm[8..12].copy_from_slice(&ARM64_ALL.to_le_bytes());
        universal(&[for_cpu(part(), cpu_type(Arch::Intel)), arm])
    }

    /// Puts the launcher with GStreamer's lines in the CrossOver at `app`.
    pub(crate) fn put_launcher(app: &std::path::Path) {
        let path = app
            .join(crate::crossover::SHARED_SUPPORT_DIR)
            .join(crate::crossover::LAUNCHER_FILE);
        crate::fsx::fs::create_dir_all(path.parent().unwrap()).unwrap();
        crate::fsx::fs::write(path, launcher()).unwrap();
    }

    /// Cuvee's plugin as this app holds it.
    pub(crate) fn current() -> Vec<u8> {
        plugin_named(b"current plugin", INSTALL_NAME)
    }

    /// Cuvee's plugin as an earlier version held it.
    pub(crate) fn earlier() -> Vec<u8> {
        plugin_named(b"earlier plugin", INSTALL_NAME)
    }

    /// Another gst-libav, as GStreamer's own packages name theirs.
    pub(crate) fn foreign() -> Vec<u8> {
        plugin_named(b"current plugin", "@rpath/libgstlibav.dylib")
    }

    /// The launcher the other launcher patches are tested on, with the
    /// lines that set GStreamer's own plugin folder, which the plugin's
    /// line goes after.
    pub(crate) fn launcher() -> String {
        let launcher = crate::launcher_env::testing::LAUNCHER;
        let end = "\n}\nmy $cmd";
        assert_eq!(
            launcher.matches(end).count(),
            1,
            "the fixture changed shape"
        );
        launcher.replace(
            end,
            &format!(
                "\n    my $gst_plugins_path = \"/cx/lib64/gstreamer-1.0\";\n    if (-d \"$gst_plugins_path\")\n    {{\n{}\n    }}{end}",
                super::ANCHOR
            ),
        )
    }
}

#[cfg(test)]
mod tests;
