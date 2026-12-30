//! The library in front of D3DMetal and the switches with a part in it, on
//! made-up files in temporary folders. What a switch does alone is tested on
//! the ray tracing one, and what they do to each other on both.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::d3dmetal::testing as apple;
use super::*;
use crate::digest::sha256_hex;
use crate::library::NOT_OURS;
use crate::library::harness::{Install, RefusesOne, put};
use crate::library::testing::{current, d3dmetal, earlier, earlier_d3dmetal};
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

/// The settings with the switches' `lines`, naming the file D3DMetal is
/// opened through that holds `file`.
fn settings(file: &[u8], lines: &str) -> String {
    format!("d3dmetal={}\n{lines}", sha256_hex(file))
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
            Some(settings(&d3dmetal(), "ray_tracing=on\n"))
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
            Some(settings(&held, "ray_tracing=on\n"))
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
            "this CrossOver's D3DMetal is too old".into(),
        ),
        (
            Some((twice("D3DMETAL_FRAMEWORK_PATH"), overlap)),
            unknown("libd3dshared.dylib", pointers),
            format!("libd3dshared.dylib: {pointers}"),
        ),
        // Apple's other file is as known: without this check the library
        // would run with the GPU work D3DMetal then overlaps.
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
        ..install.front_files()
    };
    let view = view(&files, Feature::RayTracing, &install.signer);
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
    let cases: [(&str, Change, [FileState; 2], Summary); 8] = [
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
            "the file's name gone",
            |_, f| put(&f.settings, b"ray_tracing=on\n"),
            [Patched, PartlyPatched],
            Summary::PartlyPatched,
        ),
        (
            "another SHA-256",
            |_, f| put(&f.settings, b"d3dmetal=00\nray_tracing=on\n"),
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

/// Both switches turned on and off from every state: the file is there
/// while either is on, each reads as it was set, and neither changes the
/// other's line.
#[test]
fn each_switch_turns_on_and_off_with_the_other_as_it_is() {
    let reads = |on| {
        if on {
            Summary::Patched
        } else {
            Summary::Original
        }
    };
    for (was, turned, on) in [false, true]
        .into_iter()
        .flat_map(|a| [false, true].map(|b| [a, b]))
        .flat_map(|was| Feature::ALL.map(|feature| (was, feature)))
        .flat_map(|(was, feature)| [false, true].map(|on| (was, feature, on)))
    {
        let name = format!("{was:?}, then {turned:?} {on}");
        let install = Install::new();
        let turn = |feature, on| set(&install.front_files(), feature, on, &install.signer);
        for (feature, on) in Feature::ALL.into_iter().zip(was) {
            turn(feature, on);
        }
        let report = turn(turned, on);
        assert_eq!(report.summary, reads(on), "{name}: {report:#?}");
        let [ray_tracing, frame_generation] = match turned {
            Feature::RayTracing => [on, was[1]],
            Feature::FrameGeneration => [was[0], on],
        };
        assert_eq!(
            install.ray_tracing().report.summary,
            reads(ray_tracing),
            "{name}"
        );
        assert_eq!(
            install.frame_generation().front.report.summary,
            reads(frame_generation),
            "{name}"
        );
        let mut lines = String::new();
        if ray_tracing {
            lines.push_str("ray_tracing=on\n");
        }
        if frame_generation {
            lines.push_str("frame_generation=paced\n");
        }
        for arch in [Intel, Arm] {
            if lines.is_empty() {
                assert!(is_as_shipped(&install, arch), "{name}");
                continue;
            }
            assert_eq!(install.held_d3dmetal(arch), Some(d3dmetal()), "{name}");
            assert_eq!(install.held(arch)[1], Some(current(arch)), "{name}");
            let settings = settings(&d3dmetal(), &lines);
            assert_eq!(install.settings(arch), Some(settings), "{name}");
        }
    }
}

/// An earlier Cuvee's file is one both switches use, so each reads as an
/// earlier version's, and turning either on again puts it right for both.
#[test]
fn a_file_an_earlier_cuvee_wrote_is_put_right_by_either_switch_for_both() {
    for feature in Feature::ALL {
        let install = Install::new();
        install.set_ray_tracing(true);
        install.set_frame_generation(true);
        let current = install.snapshot();
        for arch in [Intel, Arm] {
            let folder = install.folder(arch);
            put(&folder.d3dmetal, &earlier_d3dmetal());
            install.sign(&folder.d3dmetal);
            let lines = "ray_tracing=on\nframe_generation=paced\n";
            let named = settings(&earlier_d3dmetal(), lines);
            put(&folder.settings, named.as_bytes());
        }
        let summaries = || {
            [
                install.ray_tracing().report.summary,
                install.frame_generation().front.report.summary,
            ]
        };
        assert_eq!(summaries(), [const { Summary::PatchedEarlierIdentity }; 2]);
        set(&install.front_files(), feature, true, &install.signer);
        assert_eq!(summaries(), [const { Summary::Patched }; 2], "{feature:?}");
        assert!(install.snapshot() == current, "{feature:?}");
    }
}

/// The file with no switch's line, as where the settings went missing: the
/// ray tracing switch shows it and takes it out, and it stays on where frame
/// generation is turned on over it.
#[test]
fn a_file_no_line_accounts_for_is_the_ray_tracing_switch_s() {
    let found = || {
        let install = Install::without_arm();
        install.set_ray_tracing(true);
        fs::remove_file(&install.files.intel.settings).unwrap();
        install
    };
    let install = found();
    let ray_tracing = install.ray_tracing().report.summary;
    assert_eq!(ray_tracing, Summary::PartlyPatched);
    let frame_generation = install.frame_generation().front.report.summary;
    assert_eq!(frame_generation, Summary::Original);
    install.set_ray_tracing(false);
    assert!(is_as_shipped(&install, Intel));

    let install = found();
    install.set_frame_generation(true);
    let lines = "ray_tracing=on\nframe_generation=paced\n";
    assert_eq!(install.settings(Intel), Some(settings(&d3dmetal(), lines)));
    assert_eq!(install.ray_tracing().report.summary, Summary::Patched);
}

/// Whatever is left of the library and its lines, a switch of its own shows
/// it and can take it out. The shader switch, which shows what is left of no
/// other, leaves it to them.
#[test]
fn whatever_is_left_in_front_of_d3dmetal_is_shown_by_one_of_its_switches() {
    let named = settings(&d3dmetal(), "");
    let parts = ["", &named, "ray_tracing=on\n", "frame_generation=paced\n"];
    // Each of the file and the three lines, there or not, but for nothing.
    for left in 1..1 << parts.len() {
        let has = |part: usize| left & (1 << part) != 0;
        let lines: String = (1..parts.len())
            .filter(|part| has(*part))
            .map(|part| parts[part])
            .collect();
        let at = format!("the file {}, {lines:?}", has(0));
        let install = Install::without_arm();
        let folder = &install.files.intel;
        if has(0) {
            put(&folder.d3dmetal, &d3dmetal());
            install.sign(&folder.d3dmetal);
        }
        if !lines.is_empty() {
            put(&folder.settings, lines.as_bytes());
        }
        let (ray_tracing, frame_generation) = (has(2), has(3));
        assert_eq!(
            install.ray_tracing().report.summary != Summary::Original,
            ray_tracing || !frame_generation,
            "{at}"
        );
        assert_eq!(
            install.frame_generation().front.report.summary != Summary::Original,
            frame_generation,
            "{at}"
        );
        assert_eq!(install.shader().report.summary, Summary::Original, "{at}");
        install.set_ray_tracing(false);
        install.set_frame_generation(false);
        assert!(is_as_shipped(&install, Intel), "{at}");
    }
}

/// A reason of the switch's own refuses it, on the file its part is in, and
/// nothing is written.
#[test]
fn a_switch_refused_for_a_reason_of_its_own_changes_nothing() {
    let install = Install::new();
    let before = install.snapshot();
    let report = refused(
        &install.front_files(),
        Feature::FrameGeneration,
        "Made up.",
        &install.signer,
    );
    for (at, file) in report.files.iter().enumerate() {
        let wanted = match at {
            2 => Outcome::Refused {
                reason: "Made up. Nothing was changed.".into(),
            },
            _ => Outcome::Unchanged,
        };
        assert_eq!(file.outcome, wanted, "{file:#?}");
    }
    assert_eq!(report.summary, Summary::Original);
    assert!(install.snapshot() == before);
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
    let report = set(&install.front_files(), Feature::RayTracing, true, &signer);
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
            let report = set(&install.front_files(), Feature::RayTracing, true, &signer);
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
        "Install the newest Game Porting Toolkit 4 to use this."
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
