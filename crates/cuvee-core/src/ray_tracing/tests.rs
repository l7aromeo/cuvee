//! The ray tracing switch, on made-up files in temporary folders.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::d3dmetal::testing as apple;
use super::*;
use crate::digest::sha256_hex;
use crate::library::NOT_OURS;
use crate::library::harness::{Install, RefusesOne, put};
use crate::library::testing::{d3dmetal, earlier, earlier_d3dmetal};
use crate::ntdll::testing::{shipped, shipped_for, with_room};
use crate::patch::testing::FakeSigner;
use crate::report::Summary;
use crate::runner::Arch::{Arm, Intel};
use crate::shader_cache::ShaderCacheSize;

fn unknown(file: &str, reason: &str) -> Cover {
    Cover::LeftOut(LeftOut::UnknownFile {
        file: file.into(),
        reason: reason.into(),
    })
}

fn states(report: &Report) -> Vec<FileState> {
    report.files.iter().map(|f| f.after.clone()).collect()
}

/// Nothing of the switch, or of any other, is in the folder of `arch`.
fn is_as_shipped(install: &Install, arch: Arch) -> bool {
    install.held(arch) == [Some(shipped_for(arch)), None, None]
        && install.held_d3dmetal(arch).is_none()
}

#[test]
fn a_shipped_runner_is_off_and_lists_each_kinds_files() {
    let view = Install::new().ray_tracing();
    assert_eq!(view.report.summary, Summary::Original);
    assert_eq!((view.intel, view.arm), (Cover::Covered, Cover::Covered));
    let labels: Vec<&str> = view.report.files.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "ntdll.so (x86_64)",
            "cuvee.dylib",
            "cuvee-d3dmetal.dylib",
            "cuvee.conf",
            "ntdll.so (arm64)",
            "cv",
            "cuvee-d3dmetal.dylib (arm64)",
            "cuvee.conf (arm64)"
        ]
    );
}

#[test]
fn turning_on_covers_both_kinds_and_off_takes_everything_out() {
    let install = Install::new();
    let report = install.set_ray_tracing(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert!(report.files.iter().all(|f| f.outcome == Outcome::Patched));
    for file in &report.files {
        assert!(file.path.exists(), "{file:?}");
        assert_eq!(file.before, FileState::Original);
    }
    for arch in [Intel, Arm] {
        assert_eq!(install.held_d3dmetal(arch), Some(d3dmetal()));
        assert_eq!(
            install.settings(arch),
            Some(format!("ray_tracing={}\n", sha256_hex(&d3dmetal())))
        );
    }
    let again = install.set_ray_tracing(true);
    assert!(again.files.iter().all(|f| f.outcome == Outcome::Unchanged));
    let report = install.set_ray_tracing(false);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
    assert!(report.files.iter().all(|f| f.outcome != Outcome::Unchanged));
    assert!(is_as_shipped(&install, Intel) && is_as_shipped(&install, Arm));
}

/// Signing changes the file, so a SHA-256 taken before would name one that
/// is nowhere, and the library would do nothing.
#[test]
fn the_settings_name_the_file_as_it_is_once_signed() {
    let mut install = Install::new();
    install.signer.restamps = true;
    install.set_ray_tracing(true);
    for arch in [Intel, Arm] {
        let held = install.held_d3dmetal(arch).unwrap();
        assert_ne!(held, d3dmetal(), "signing left the file as it was");
        assert_eq!(
            install.settings(arch),
            Some(format!("ray_tracing={}\n", sha256_hex(&held)))
        );
    }
}

#[test]
fn a_runner_without_arm_bottles_lists_and_writes_intels_files_only() {
    let install = Install::without_arm();
    let report = install.set_ray_tracing(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(report.files.len(), 4);
    assert_eq!(install.held_d3dmetal(Arm), None);
    let view = install.ray_tracing();
    assert_eq!((view.intel, view.arm), (Cover::Covered, Cover::Absent));
}

#[test]
fn arm_bottles_that_load_no_d3dmetal_are_left_as_they_are() {
    let mut install = Install::new();
    install.d3dmetal_in_arm = false;
    let report = install.set_ray_tracing(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(report.files.len(), 4);
    assert!(is_as_shipped(&install, Arm));
    assert_eq!(install.ray_tracing().arm, Cover::Absent);
    // What is there all the same is listed and comes out.
    install.d3dmetal_in_arm = true;
    install.set_ray_tracing(true);
    install.d3dmetal_in_arm = false;
    let view = install.ray_tracing();
    assert_eq!(view.report.files.len(), 8);
    assert_eq!(view.report.summary, Summary::Patched);
    install.set_ray_tracing(false);
    assert!(is_as_shipped(&install, Intel) && is_as_shipped(&install, Arm));
}

#[test]
fn a_runner_without_wine_reads_as_missing_and_is_refused() {
    let install = Install::without_arm();
    fs::remove_file(&install.files.intel.ntdll.installed).unwrap();
    let view = install.ray_tracing();
    assert_eq!(view.report.summary, Summary::Missing);
    assert_eq!((view.intel, view.arm), (Cover::Absent, Cover::Absent));
    let report = install.set_ray_tracing(true);
    assert!(
        matches!(&report.files[0].outcome, Outcome::Refused { reason } if reason.contains("was not found at")),
        "{report:#?}"
    );
    assert_eq!(install.held(Intel), [None, None, None]);
    assert_eq!(install.held_d3dmetal(Intel), None);
}

/// Each way a kind is left out, on the Arm one: Intel is still changed,
/// the summary is Intel's, and nothing of Arm's is written.
#[test]
fn a_kind_left_out_says_why_and_the_other_still_gets_it() {
    type Change = fn(&mut Install);
    let intel_alone = || {
        let intel = crate::macho::testing::calling(
            crate::macho::CPU_TYPE_X86_64,
            &["MPL_ALLOW_ENCODERS_OVERLAP"],
            &["_getenv"],
        );
        crate::macho::testing::universal(&[intel])
    };
    let cases: [(&str, Change, Cover); 6] = [
        (
            "no room",
            |i| {
                put(
                    &i.files.arm.ntdll.installed,
                    &with_room(&shipped_for(Arm), 39),
                );
            },
            Cover::LeftOut(LeftOut::NoRoom),
        ),
        (
            "a foreign library",
            |i| put(&i.files.arm.library, b"a note"),
            unknown("cv", NOT_OURS),
        ),
        (
            "no library in the app",
            |i| i.files.arm.bundled = None,
            unknown("cv", NOT_BUNDLED),
        ),
        (
            "a foreign file to open D3DMetal through",
            |i| put(&i.files.arm.d3dmetal, b"a note"),
            unknown("cuvee-d3dmetal.dylib (arm64)", NOT_OURS),
        ),
        (
            "none in the app",
            |i| i.files.arm.bundled_d3dmetal = None,
            unknown("cuvee-d3dmetal.dylib (arm64)", NOT_BUNDLED),
        ),
        (
            "settings that cannot be read",
            |i| fs::create_dir(&i.files.arm.settings).unwrap(),
            unknown(
                "cuvee.conf (arm64)",
                "it could not be read: Is a directory (os error 21)",
            ),
        ),
    ];
    for (name, change, why) in cases {
        let mut install = Install::new();
        change(&mut install);
        let before = (install.held(Arm), install.held_d3dmetal(Arm));
        let report = install.set_ray_tracing(true);
        assert_eq!(report.summary, Summary::Patched, "{name}: {report:#?}");
        let view = install.ray_tracing();
        assert_eq!((view.intel, view.arm), (Cover::Covered, why), "{name}");
        assert!(
            states(&view.report)[4..]
                .iter()
                .all(|s| matches!(s, FileState::Unrecognised { .. })),
            "{name}: {:#?}",
            view.report
        );
        install.set_ray_tracing(false);
        assert!(is_as_shipped(&install, Intel), "{name}");
        let after = (install.held(Arm), install.held_d3dmetal(Arm));
        assert_eq!(after, before, "{name}");
    }

    let install = Install::new();
    apple::write(
        &install.gptk,
        &apple::asking("D3DMETAL_FRAMEWORK_PATH"),
        &intel_alone(),
    );
    assert_eq!(install.set_ray_tracing(true).summary, Summary::Patched);
    assert!(is_as_shipped(&install, Arm));
    assert_eq!(
        install.ray_tracing().arm,
        Cover::LeftOut(LeftOut::UnknownD3dMetal {
            file: "D3DMetal".into(),
            reason: "it has no arm64 code".into()
        })
    );
}

/// Each D3DMetal Cuvee's library cannot stand in front of, for both kinds
/// alike: the switch stays off and says why. A D3DMetal missing or too old
/// also says what to install, as one a GPTK install just put in may be.
#[test]
fn with_a_d3dmetal_that_cannot_take_it_the_switch_stays_off_with_the_reason() {
    let shared = apple::asking("D3DMETAL_FRAMEWORK_PATH");
    let overlap = apple::asking("MPL_ALLOW_ENCODERS_OVERLAP");
    let unknown = |file: &str, reason: &str| LeftOut::UnknownD3dMetal {
        file: file.into(),
        reason: reason.into(),
    };
    let twice = |variable| apple::both(&[variable], &["_getenv", "_getenv"]);
    let pointers = "its x86_64 code has 2 pointers to getenv, not one";
    for (files, why, reason) in [
        (
            None,
            LeftOut::NoD3dMetal,
            "this CrossOver has no D3DMetal".to_owned(),
        ),
        (
            Some((apple::both(&[], &[]), overlap.clone())),
            LeftOut::TooOld,
            "this CrossOver's D3DMetal is too old for this fix".into(),
        ),
        (
            Some((twice("D3DMETAL_FRAMEWORK_PATH"), overlap)),
            unknown("libd3dshared.dylib", pointers),
            format!("libd3dshared.dylib: {pointers}"),
        ),
        // Apple's other file is as known: without this check the fix would
        // run with the GPU work D3DMetal then overlaps.
        (
            Some((shared, twice("MPL_ALLOW_ENCODERS_OVERLAP"))),
            unknown("D3DMetal", pointers),
            format!("D3DMetal: {pointers}"),
        ),
    ] {
        let install = Install::new();
        fs::remove_dir_all(&install.gptk).unwrap();
        if let Some((shared, d3dmetal)) = files {
            apple::write(&install.gptk, &shared, &d3dmetal);
        }
        let report = install.set_ray_tracing(true);
        assert!(is_as_shipped(&install, Intel) && is_as_shipped(&install, Arm));
        assert_eq!(
            report.summary,
            Summary::Unsupported {
                reason: reason.clone()
            }
        );
        let hint = match why {
            LeftOut::NoD3dMetal | LeftOut::TooOld => format!(" {INSTALL_GPTK}"),
            _ => String::new(),
        };
        assert_eq!(
            report.files[0].outcome,
            Outcome::Refused {
                reason: format!("{reason}, so nothing was changed.{hint}")
            }
        );
        assert!(
            report.files[1..]
                .iter()
                .all(|f| f.outcome == Outcome::Unchanged)
        );
        assert_eq!(install.ray_tracing().intel, Cover::LeftOut(why));
    }
}

#[test]
fn a_runner_with_no_place_for_gptk_has_no_d3dmetal() {
    let install = Install::new();
    let files = Files {
        gptk: None,
        ..install.ray_tracing_files()
    };
    let view = view(&files, &install.signer);
    assert_eq!(view.intel, Cover::LeftOut(LeftOut::NoD3dMetal));
}

#[test]
fn an_app_without_its_libraries_is_refused() {
    type Change = fn(&mut Folder);
    let changes: [Change; 2] = [|f| f.bundled = None, |f| f.bundled_d3dmetal = None];
    for change in changes {
        let mut install = Install::new();
        change(&mut install.files.intel);
        change(&mut install.files.arm);
        let report = install.set_ray_tracing(true);
        assert!(is_as_shipped(&install, Intel) && is_as_shipped(&install, Arm));
        assert_eq!(
            report.files[1].outcome,
            Outcome::Refused {
                reason: NOT_IN_APP.into()
            }
        );
    }
}

/// Another D3DMetal was installed: what is on stays on, says that it
/// reaches no bottle, and can be turned off.
#[test]
fn what_is_on_can_be_taken_out_though_d3dmetal_no_longer_takes_it() {
    let install = Install::new();
    install.set_ray_tracing(true);
    apple::write(
        &install.gptk,
        &apple::both(&[], &[]),
        &apple::both(&[], &[]),
    );
    let view = install.ray_tracing();
    assert_eq!(view.report.summary, Summary::Patched);
    let cannot = Cover::LeftOut(LeftOut::TooOld);
    assert_eq!((view.intel, view.arm), (cannot.clone(), cannot));
    install.set_ray_tracing(false);
    assert!(is_as_shipped(&install, Intel) && is_as_shipped(&install, Arm));
}

/// The file or its line lost or changed: the switch reads as partly on, or
/// as written by an earlier Cuvee, and turning it on again puts it right.
#[test]
fn a_file_the_settings_do_not_name_is_put_right() {
    use FileState::{Original, PartlyPatched, Patched, PatchedEarlierIdentity, PatchedUnsigned};
    type Change = fn(&Install, &Folder);
    let cases: [(&str, Change, [FileState; 2], Summary); 7] = [
        (
            "the file gone",
            |_, f| fs::remove_file(&f.d3dmetal).unwrap(),
            [Original, PartlyPatched],
            Summary::PartlyPatched,
        ),
        (
            "the settings gone",
            |_, f| fs::remove_file(&f.settings).unwrap(),
            [Patched, Original],
            Summary::PartlyPatched,
        ),
        (
            "its line gone",
            |_, f| put(&f.settings, b"shader_cache_mib=5120\n"),
            [Patched, PartlyPatched],
            Summary::PartlyPatched,
        ),
        (
            "another SHA-256",
            |_, f| put(&f.settings, b"ray_tracing=00\n"),
            [Patched, PartlyPatched],
            Summary::PartlyPatched,
        ),
        (
            "a line beside it",
            |_, f| {
                let text = [&fs::read(&f.settings).unwrap()[..], b"log=1\n"].concat();
                put(&f.settings, &text);
            },
            [Patched, PartlyPatched],
            Summary::PartlyPatched,
        ),
        (
            "an earlier file the settings do not name",
            |i, f| {
                put(&f.d3dmetal, &earlier_d3dmetal());
                i.sign(&f.d3dmetal);
            },
            [PatchedEarlierIdentity, PartlyPatched],
            Summary::PartlyPatched,
        ),
        (
            "no signature",
            |i, _| {
                i.signer
                    .contents
                    .lock()
                    .unwrap()
                    .retain(|c| *c != d3dmetal())
            },
            [PatchedUnsigned, Patched],
            Summary::PatchedUnsigned,
        ),
    ];
    for (name, change, held, summary) in cases {
        let install = Install::without_arm();
        install.set_ray_tracing(true);
        change(&install, &install.files.intel);
        let view = install.ray_tracing();
        assert_eq!(view.report.summary, summary, "{name}");
        assert_eq!(states(&view.report)[2..], held, "{name}");
        let report = install.set_ray_tracing(true);
        assert_eq!(report.summary, Summary::Patched, "{name}: {report:#?}");
        install.set_ray_tracing(false);
        assert_eq!(install.held_d3dmetal(Intel), None, "{name}");
    }

    let install = Install::new();
    install.set_ray_tracing(true);
    install.put_earlier_d3dmetal(Arm);
    let found = install.ray_tracing().report.summary;
    assert_eq!(found, Summary::PatchedEarlierIdentity);
    install.set_ray_tracing(true);
    assert_eq!(install.held_d3dmetal(Arm), Some(d3dmetal()));
    assert_eq!(install.settings(Arm), install.settings(Intel));
    assert_eq!(install.ray_tracing().report.summary, Summary::Patched);
}

/// The other kind's current files stay, and so does one that is off.
#[test]
fn only_a_kind_with_an_earlier_file_is_updated() {
    use FileState::{Patched, PatchedEarlierIdentity};
    let install = Install::new();
    install.set_ray_tracing(true);
    let current = install.snapshot();
    assert_eq!(install.ray_tracing().earlier, []);
    install.put_earlier_d3dmetal(Arm);
    let view = install.ray_tracing();
    assert_eq!((view.intel_on, view.arm_on), (true, true));
    let [earlier] = &view.earlier[..] else {
        panic!("{:?}", view.earlier);
    };
    assert_eq!(earlier.label, "cuvee-d3dmetal.dylib (arm64)");
    assert_eq!(earlier.path, install.files.arm.d3dmetal);
    assert_eq!(earlier.after, PatchedEarlierIdentity);
    let report = update(&install.ray_tracing_files(), &install.signer);
    let changed: Vec<_> = report
        .files
        .iter()
        .filter(|f| f.outcome != Outcome::Unchanged)
        .map(|f| (f.label.as_str(), &f.before, &f.after))
        .collect();
    assert_eq!(
        changed[0],
        (earlier.label.as_str(), &earlier.after, &Patched)
    );
    assert!(
        changed.iter().all(|(label, ..)| label.contains("arm64")),
        "{changed:?}"
    );
    assert_eq!(install.snapshot(), current);
    assert_eq!(install.ray_tracing().earlier, []);

    let mut install = Install::new();
    install.d3dmetal_in_arm = false;
    install.set_ray_tracing(true);
    install.d3dmetal_in_arm = true;
    install.put_earlier_d3dmetal(Intel);
    update(&install.ray_tracing_files(), &install.signer);
    assert_eq!(install.held_d3dmetal(Intel), Some(d3dmetal()));
    assert!(
        is_as_shipped(&install, Arm),
        "a kind that was off turned on"
    );
}

/// Files that are not whole, or reach no bottle, are the ray tracing
/// switch's to put right.
#[test]
fn an_earlier_file_no_game_opens_is_not_updated() {
    type Change = fn(&Install);
    let cases: [(&str, Change); 3] = [
        ("no earlier file", |_| {}),
        ("not named by the settings", |i| {
            i.put_earlier_d3dmetal(Intel);
            put(&i.files.intel.settings, b"ray_tracing=00\n");
        }),
        ("no D3DMetal", |i| {
            i.put_earlier_d3dmetal(Intel);
            fs::remove_dir_all(&i.gptk).unwrap();
        }),
    ];
    for (name, change) in cases {
        let install = Install::without_arm();
        install.set_ray_tracing(true);
        change(&install);
        let before = install.snapshot();
        assert_eq!(install.ray_tracing().earlier, [], "{name}");
        let report = update(&install.ray_tracing_files(), &install.signer);
        assert!(
            report.files.iter().all(|f| f.outcome == Outcome::Unchanged),
            "{name}: {report:#?}"
        );
        assert_eq!(install.snapshot(), before, "{name}");
    }
}

/// Games still open D3DMetal through this Cuvee's file where only the
/// library they load first is an earlier one's.
#[test]
fn an_earlier_library_beside_a_current_file_leaves_the_kind_on() {
    let install = Install::without_arm();
    install.set_ray_tracing(true);
    put(&install.files.intel.library, &earlier(Intel));
    let view = install.ray_tracing();
    assert_eq!(view.report.summary, Summary::PatchedEarlierIdentity);
    assert!(view.intel_on);
    assert_eq!(view.earlier, []);
}

#[test]
fn one_kind_on_and_the_other_off_is_partly_on() {
    let mut install = Install::new();
    install.d3dmetal_in_arm = false;
    install.set_ray_tracing(true);
    install.d3dmetal_in_arm = true;
    let found = install.ray_tracing().report.summary;
    assert_eq!(found, Summary::PartlyPatched);
    assert_eq!(install.set_ray_tracing(true).summary, Summary::Patched);
}

/// A file that is not Cuvee's took the place of the one that was there.
#[test]
fn a_foreign_file_in_its_place_is_never_changed() {
    let install = Install::without_arm();
    install.set_ray_tracing(true);
    put(&install.files.intel.d3dmetal, b"a note");
    let before = install.snapshot();
    for on in [true, false] {
        let report = install.set_ray_tracing(on);
        assert_eq!(
            report.files[2].outcome,
            Outcome::Refused {
                reason: format!("{NOT_OURS}, so nothing was changed.")
            },
            "{on}"
        );
        assert!(install.snapshot() == before, "{on}");
    }
}

/// The same where the switch was never on: on is refused for what is there,
/// and off has nothing to do.
#[test]
fn a_foreign_file_where_the_switch_is_off_is_left_as_it_is() {
    let install = Install::without_arm();
    put(&install.files.intel.d3dmetal, b"a note");
    let before = install.snapshot();
    let on = install.set_ray_tracing(true);
    assert_eq!(
        on.files[0].outcome,
        Outcome::Refused {
            reason: format!("cuvee-d3dmetal.dylib: {NOT_OURS}, so nothing was changed.")
        }
    );
    let off = install.set_ray_tracing(false);
    for file in on.files[1..].iter().chain(&off.files) {
        assert_eq!(file.outcome, Outcome::Unchanged, "{file:#?}");
    }
    assert!(install.snapshot() == before);
}

/// Signs as [`FakeSigner`] does, and leaves the file D3DMetal is opened
/// through unreadable once it is checked.
struct Unreadable<'a>(&'a FakeSigner);

impl Signer for Unreadable<'_> {
    fn sign(&self, path: &Path, identifier: Option<&str>) -> Result<(), String> {
        self.0.sign(path, identifier)
    }

    fn verify(&self, path: &Path) -> Result<(), String> {
        let ours = fs::read(path).is_ok_and(|data| data == d3dmetal());
        self.0.verify(path)?;
        if ours {
            fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        }
        Ok(())
    }
}

/// The settings name the file by what it holds, so nothing can name one
/// that cannot be read.
#[test]
fn a_file_that_cannot_be_read_back_is_taken_out_and_reported() {
    let install = Install::without_arm();
    let signer = Unreadable(&install.signer);
    let report = set(&install.ray_tracing_files(), true, &signer);
    assert!(
        matches!(&report.files[2].outcome, Outcome::Failed { reason } if reason.starts_with("it could not be read: ") && reason.ends_with("; nothing was changed")),
        "{report:#?}"
    );
    assert!(!install.files.intel.d3dmetal.exists());
    assert_eq!(install.held(Intel), [Some(shipped()), None, None]);
}

/// Whatever cannot be signed, each file is as it was, an earlier one of
/// Cuvee's included.
#[test]
fn a_step_that_fails_puts_the_ones_before_it_back() {
    for (refuse, failed) in [("cuvee-d3dmetal", 2), ("cuvee", 1), ("ntdll", 0)] {
        for was_on in [false, true] {
            let install = Install::without_arm();
            if was_on {
                install.set_ray_tracing(true);
                put(&install.files.intel.d3dmetal, &earlier_d3dmetal());
                put(&install.files.intel.library, &earlier(Intel));
                put(&install.files.intel.ntdll.installed, &shipped());
            }
            // The kept original stays, as after any change.
            let files = || (install.held(Intel), install.held_d3dmetal(Intel));
            let before = files();
            let signer = RefusesOne {
                inner: &install.signer,
                refuse,
            };
            let report = set(&install.ray_tracing_files(), true, &signer);
            for (i, file) in report.files.iter().enumerate() {
                assert_eq!(
                    matches!(file.outcome, Outcome::Failed { .. }),
                    i == failed,
                    "{refuse}, {was_on}: {file:#?}"
                );
            }
            assert!(files() == before, "{refuse}, {was_on}");
        }
    }
}

#[test]
fn the_install_hint_names_the_gptk_that_brings_d3dmetal() {
    assert_eq!(
        INSTALL_GPTK,
        "Install the newest Game Porting Toolkit 4 to use this fix."
    );
}

#[test]
fn a_folder_that_cannot_be_written_keeps_what_it_holds() {
    let install = Install::without_arm();
    install.set_ray_tracing(true);
    install.set_shader(Some(ShaderCacheSize::Gb5));
    let dir = install.files.intel.settings.parent().unwrap().to_owned();
    let before = install.snapshot();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let report = install.set_ray_tracing(false);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(report.files[3].outcome, Outcome::Failed { .. }));
    assert_eq!(report.files[2].outcome, Outcome::Unchanged);
    assert!(install.snapshot() == before);
}
