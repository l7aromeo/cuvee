//! The shader switch, on made-up files in temporary folders.

use std::fs;

use super::*;
use crate::library::harness::{Install, put};
use crate::library::testing::{current, earlier};
use crate::ntdll::UNKNOWN_CONTEXT_CODE;
use crate::ntdll::testing::{ntdll_with, shipped, shipped_for, with_room};
use crate::report::{Outcome, Summary};
use crate::rosetta_cpu::sites::testing::text_of;
use crate::runner::Arch::{Arm, Intel};

const GONE: &str = "no call Cuvee knows opens the shader cache there";

fn gone() -> Limit {
    Limit::NotFound(GONE.into())
}

fn unknown(file: &str, reason: &str) -> Cover {
    Cover::LeftOut(LeftOut::UnknownFile {
        file: file.into(),
        reason: reason.into(),
    })
}

/// The states of the files of `report`, three for each kind listed.
fn states(report: &Report) -> Vec<FileState> {
    report.files.iter().map(|f| f.after.clone()).collect()
}

#[test]
fn the_sizes_are_5_10_and_20_gb_and_no_other_is_taken() {
    assert_eq!(
        ShaderCacheSize::ALL.map(ShaderCacheSize::mib),
        [5120, 10240, 20480]
    );
    for size in ShaderCacheSize::ALL {
        assert_eq!(ShaderCacheSize::from_mib(size.mib()).unwrap(), size);
    }
    for mib in [0, 1024, 5119, 5121] {
        assert!(matches!(
            ShaderCacheSize::from_mib(mib),
            Err(Error::NotShaderCacheSize { mib: refused }) if refused == mib
        ));
    }
}

#[test]
fn a_shipped_runner_is_off_and_lists_each_kinds_files() {
    let view = Install::new().shader();
    assert_eq!(view.report.summary, Summary::Original);
    assert_eq!(view.size, None);
    assert_eq!((view.intel, view.arm), (Cover::Covered, Cover::Covered));
    let labels: Vec<&str> = view.report.files.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "ntdll.so (x86_64)",
            "cuvee.dylib",
            "cuvee.conf",
            "ntdll.so (arm64)",
            "cv",
            "cuvee.conf (arm64)"
        ]
    );
}

#[test]
fn turning_on_covers_both_kinds_and_off_takes_everything_out() {
    let install = Install::new();
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert!(report.files.iter().all(|f| f.outcome == Outcome::Patched));
    for arch in [Intel, Arm] {
        assert_eq!(
            install.settings(arch).as_deref(),
            Some("shader_cache_mib=10240\n")
        );
        assert_eq!(install.held(arch)[1], Some(current(arch)));
    }
    let view = install.shader();
    assert_eq!(view.report.summary, Summary::Patched);
    assert_eq!(view.size, Some(ShaderCacheSize::Gb10));
    let report = install.set_shader(None);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
    for arch in [Intel, Arm] {
        assert_eq!(install.held(arch), [Some(shipped_for(arch)), None, None]);
    }
}

#[test]
fn another_size_writes_the_settings_alone() {
    let install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    let report = install.set_shader(Some(ShaderCacheSize::Gb20));
    let outcomes: Vec<&Outcome> = report.files.iter().map(|f| &f.outcome).collect();
    assert_eq!(
        outcomes,
        [
            &Outcome::Unchanged,
            &Outcome::Unchanged,
            &Outcome::Patched,
            &Outcome::Unchanged,
            &Outcome::Unchanged,
            &Outcome::Patched
        ]
    );
    assert_eq!(install.shader().size, Some(ShaderCacheSize::Gb20));
}

#[test]
fn a_runner_without_arm_bottles_lists_and_writes_intels_files_only() {
    let install = Install::without_arm();
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(report.files.len(), 3);
    assert_eq!(install.held(Arm), [None, None, None]);
    let view = install.shader();
    assert_eq!((view.intel, view.arm), (Cover::Covered, Cover::Absent));
    assert_eq!(view.size, Some(ShaderCacheSize::Gb10));
    let (existing, created) = install.files.paths();
    assert!(
        existing
            .iter()
            .chain(&created)
            .all(|p| !p.to_string_lossy().contains("aarch64"))
    );
}

#[test]
fn a_runner_without_wine_reads_as_missing_and_is_refused() {
    let install = Install::without_arm();
    fs::remove_file(&install.files.intel.ntdll.installed).unwrap();
    let view = install.shader();
    assert_eq!(view.report.summary, Summary::Missing);
    assert_eq!((view.intel, view.arm), (Cover::Absent, Cover::Absent));
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert!(
        matches!(&report.files[0].outcome, Outcome::Refused { reason } if reason.contains("was not found at")),
        "{report:#?}"
    );
    assert_eq!(install.held(Intel), [None, None, None]);
}

/// Each way a kind is left out, on the Arm one: Intel is still changed,
/// the summary is Intel's, and nothing of Arm's is written.
#[test]
fn a_kind_left_out_says_why_and_the_other_still_gets_it() {
    type Change = fn(&mut Install);
    let set: [(&str, Change, Cover); 6] = [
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
            unknown("cv", crate::library::NOT_OURS),
        ),
        (
            "no library in the app",
            |i| i.files.arm.bundled = None,
            unknown("cv", NOT_BUNDLED),
        ),
        (
            "no limit",
            |i| i.mac.arm = gone(),
            Cover::LeftOut(LeftOut::LimitNotFound {
                reason: GONE.into(),
            }),
        ),
        (
            "not looked at",
            |i| i.mac.arm = Limit::NotChecked("it did not run".into()),
            Cover::LeftOut(LeftOut::NotChecked {
                reason: "it did not run".into(),
            }),
        ),
        (
            "an ntdll.so that is no library",
            |i| put(&i.files.arm.ntdll.installed, b"no library"),
            Cover::Absent,
        ),
    ];
    for (name, change, why) in set {
        let mut install = Install::new();
        change(&mut install);
        let before = install.held(Arm);
        let report = install.set_shader(Some(ShaderCacheSize::Gb10));
        assert_eq!(report.summary, Summary::Patched, "{name}: {report:#?}");
        assert_eq!(install.held(Arm), before, "{name}");
        let view = install.shader();
        assert_eq!(view.intel, Cover::Covered, "{name}");
        if why == Cover::Absent {
            assert!(
                matches!(&view.arm, Cover::LeftOut(LeftOut::UnknownFile { file, .. }) if file == "ntdll.so (arm64)"),
                "{name}: {view:#?}"
            );
        } else {
            assert_eq!(view.arm, why, "{name}");
        }
        assert_eq!(view.size, Some(ShaderCacheSize::Gb10), "{name}");
        assert!(
            states(&view.report)[3..]
                .iter()
                .all(|s| matches!(s, FileState::Unrecognised { .. })),
            "{name}: {view:#?}"
        );
        install.set_shader(None);
        assert_eq!(install.held(Intel), [Some(shipped()), None, None]);
        assert_eq!(install.held(Arm), before, "{name}");
    }
}

#[test]
fn settings_that_cannot_be_read_leave_their_kind_out() {
    let install = Install::new();
    fs::create_dir(&install.files.arm.settings).unwrap();
    let view = install.shader();
    assert!(
        matches!(&view.arm, Cover::LeftOut(LeftOut::UnknownFile { file, reason }) if file == "cuvee.conf (arm64)" && reason.starts_with("it could not be read")),
        "{view:#?}"
    );
}

#[test]
fn with_no_kind_covered_it_is_unsupported_for_intels_reason_and_refused() {
    let mut install = Install::new();
    install.mac.intel = gone();
    install.mac.arm = Limit::NotChecked("it did not run".into());
    let before = install.snapshot();
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(install.snapshot(), before);
    assert_eq!(
        report.summary,
        Summary::Unsupported {
            reason: GONE.into()
        }
    );
    assert_eq!(
        report.files[0].outcome,
        Outcome::Refused {
            reason: format!("{GONE}, so nothing was changed.")
        }
    );
    assert!(
        report.files[1..]
            .iter()
            .all(|f| f.outcome == Outcome::Unchanged)
    );
}

/// A file Cuvee did not write leaves Intel out and is the reason given,
/// not the app's missing library.
#[test]
fn with_no_kind_covered_a_foreign_intel_library_is_the_reason_refused() {
    let mut install = Install::new();
    put(&install.files.intel.library, b"a note");
    install.mac.arm = gone();
    let before = install.snapshot();
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(install.snapshot(), before);
    assert_eq!(
        report.files[0].outcome,
        Outcome::Refused {
            reason: format!(
                "cuvee.dylib: {}, so nothing was changed.",
                crate::library::NOT_OURS
            )
        }
    );
    assert_eq!(report.files[1].outcome, Outcome::Unchanged);
}

/// Turning the shader switch off leaves a folder it is not on in alone,
/// such as one where only the CPU switch is, with settings of its own.
#[test]
fn turning_off_leaves_a_folder_it_is_not_on_in_alone() {
    let install = Install::new();
    install.set_cpu(true);
    put(&install.files.intel.settings, b"cpu_features=on\nmore=1\n");
    let before = install.snapshot();
    let report = install.set_shader(None);
    assert_eq!(install.snapshot(), before);
    assert!(
        report.files.iter().all(|f| f.outcome == Outcome::Unchanged),
        "{report:#?}"
    );
}

#[test]
fn an_app_without_the_libraries_is_refused() {
    let mut install = Install::new();
    install.files.intel.bundled = None;
    install.files.arm.bundled = None;
    let before = install.snapshot();
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(install.snapshot(), before);
    assert_eq!(
        report.files[1].outcome,
        Outcome::Refused {
            reason: NOT_IN_APP.into()
        }
    );
}

/// A macOS update moved the limit out of reach: what is on stays on, can
/// be given another size, and can be turned off.
#[test]
fn what_is_on_can_be_changed_and_taken_out_though_the_limit_is_gone() {
    let mut install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    install.mac.intel = gone();
    install.mac.arm = gone();
    let view = install.shader();
    assert_eq!(view.report.summary, Summary::Patched);
    assert_eq!(view.size, Some(ShaderCacheSize::Gb5));
    assert_eq!(
        view.intel,
        Cover::LeftOut(LeftOut::LimitNotFound {
            reason: GONE.into()
        })
    );
    install.set_shader(Some(ShaderCacheSize::Gb20));
    assert_eq!(install.shader().size, Some(ShaderCacheSize::Gb20));
    let report = install.set_shader(None);
    for arch in [Intel, Arm] {
        assert_eq!(install.held(arch), [Some(shipped_for(arch)), None, None]);
    }
    assert_eq!(
        report.summary,
        Summary::Unsupported {
            reason: GONE.into()
        }
    );
}

#[test]
fn two_sizes_are_partly_on_until_one_is_picked() {
    let install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    put(&install.files.arm.settings, b"shader_cache_mib=20480\n");
    let view = install.shader();
    assert_eq!(view.report.summary, Summary::PartlyPatched);
    assert_eq!(view.size, None);
    let held = states(&view.report);
    assert_eq!(
        [&held[2], &held[5]],
        [&FileState::PartlyPatched, &FileState::PartlyPatched]
    );
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(install.shader().size, Some(ShaderCacheSize::Gb10));
}

/// A settings file left where a Wine for Arm bottles was is no size in use.
#[test]
fn a_size_left_without_its_wine_is_not_compared() {
    let install = Install::without_arm();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    put(&install.files.arm.settings, b"shader_cache_mib=20480\n");
    let view = install.shader();
    assert_eq!(view.report.summary, Summary::Patched, "{view:#?}");
    assert_eq!(view.size, Some(ShaderCacheSize::Gb5));
}

#[test]
fn a_size_cuvee_never_writes_is_partly_on() {
    let install = Install::without_arm();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    put(&install.files.intel.settings, b"shader_cache_mib=7000\n");
    let view = install.shader();
    assert_eq!(view.report.summary, Summary::PartlyPatched);
    assert_eq!(view.size, None);
    install.set_shader(None);
    assert_eq!(install.held(Intel), [Some(shipped()), None, None]);
}

#[test]
fn one_kind_on_and_the_other_off_is_partly_on_with_the_size_it_has() {
    let install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    put(&install.files.arm.ntdll.installed, &shipped_for(Arm));
    fs::remove_file(&install.files.arm.library).unwrap();
    fs::remove_file(&install.files.arm.settings).unwrap();
    let view = install.shader();
    assert_eq!(view.report.summary, Summary::PartlyPatched);
    assert_eq!(view.size, Some(ShaderCacheSize::Gb5));
    let report = install.set_shader(Some(ShaderCacheSize::Gb5));
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
}

#[test]
fn an_earlier_library_is_replaced() {
    let install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    put(&install.files.arm.library, &earlier(Arm));
    assert_eq!(
        install.shader().report.summary,
        Summary::PatchedEarlierIdentity
    );
    install.set_shader(Some(ShaderCacheSize::Gb5));
    assert_eq!(install.held(Arm)[1], Some(current(Arm)));
}

/// The library, or an ntdll.so that loads it, with no sign of either
/// switch: this one's to take out, and nothing the CPU switch shows.
#[test]
fn a_leftover_no_switch_marked_is_this_ones_to_take_out() {
    for loads in [false, true] {
        let install = Install::new();
        install.set_shader(Some(ShaderCacheSize::Gb5));
        fs::remove_file(&install.files.intel.settings).unwrap();
        if loads {
            fs::remove_file(&install.files.intel.library).unwrap();
        } else {
            put(&install.files.intel.ntdll.installed, &shipped());
        }
        assert_eq!(install.cpu().summary, Summary::Original, "{loads}");
        assert_eq!(
            install.shader().report.summary,
            Summary::PartlyPatched,
            "{loads}"
        );
        install.set_shader(None);
        assert_eq!(install.held(Intel), [Some(shipped()), None, None]);
    }
}

/// An ntdll.so whose CPU code Cuvee does not know can still load the
/// library for the shader cache.
#[test]
fn it_goes_on_where_the_cpu_switch_cannot() {
    let other = ntdll_with(crate::wineloader::NAME, &text_of(&[vec![0x90; 32]]));
    let install = Install::without_arm();
    put(&install.files.intel.ntdll.installed, &other);
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(
        install.cpu().summary,
        Summary::Unsupported {
            reason: format!("ntdll.so (x86_64): {UNKNOWN_CONTEXT_CODE}")
        }
    );
    install.set_shader(None);
    assert_eq!(install.held(Intel), [Some(other), None, None]);
}

/// One kind that fails is left as it was, and the other is on.
#[test]
fn a_failure_in_one_kind_leaves_the_other_on() {
    use std::os::unix::fs::PermissionsExt;
    let install = Install::new();
    let arm = install.files.arm.settings.parent().unwrap().to_owned();
    fs::set_permissions(&arm, fs::Permissions::from_mode(0o555)).unwrap();
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    fs::set_permissions(&arm, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(report.files[5].outcome, Outcome::Failed { .. }),
        "{report:#?}"
    );
    assert_eq!(report.summary, Summary::PartlyPatched);
    assert_eq!(install.held(Arm), [Some(shipped_for(Arm)), None, None]);
    assert_eq!(install.shader().size, Some(ShaderCacheSize::Gb10));
}

#[test]
fn an_arm_ntdll_without_room_says_what_was_found() {
    let install = Install::new();
    put(
        &install.files.arm.ntdll.installed,
        &with_room(&shipped_for(Arm), 39),
    );
    assert_eq!(
        install.shader().report.files[3].note.as_deref(),
        Some("the command needs 40 bytes after the load commands, and there are 39")
    );
}

#[test]
fn the_free_space_is_passed_on() {
    let install = Install::new();
    let limits = Limits::new(&install.mac);
    for free in [None, Some(7)] {
        let view = view(&install.files, None, &limits, free, &install.signer);
        assert_eq!(view.free_bytes, free);
    }
}

/// D3DMetal's folder for Metal's cache, as its strings give it.
const FOLDER: &str = "%s/d3dm/%s/shaders.cache/";

/// The settings of a switch on at 10 GB, with D3DMetal's folder or none.
fn on_10_gb(folder: Option<&str>) -> String {
    let line = folder.map_or(String::new(), |f| format!("shader_cache_folder={f}\n"));
    format!("shader_cache_mib=10240\n{line}")
}

#[test]
fn where_d3dmetal_gives_its_folder_turning_on_writes_it_beside_the_size() {
    let install = Install::new();
    install.give_shader_folder(Some(FOLDER));
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    for arch in [Intel, Arm] {
        assert_eq!(install.settings(arch), Some(on_10_gb(Some(FOLDER))));
    }
    assert_eq!(install.shader().report.summary, Summary::Patched);
    let report = install.set_shader(None);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
    for arch in [Intel, Arm] {
        assert_eq!(install.held(arch), [Some(shipped_for(arch)), None, None]);
    }
}

#[test]
fn settings_without_the_folder_d3dmetal_gives_are_an_earlier_version_until_turned_on() {
    let install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb10));
    install.give_shader_folder(Some(FOLDER));
    let view = install.shader();
    let states = states(&view.report);
    assert_eq!(
        [&states[2], &states[5]],
        [&FileState::PatchedEarlierIdentity; 2],
        "{view:#?}"
    );
    assert_eq!(view.size, Some(ShaderCacheSize::Gb10));
    let report = install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    for arch in [Intel, Arm] {
        assert_eq!(install.settings(arch), Some(on_10_gb(Some(FOLDER))));
    }
}

#[test]
fn a_folder_d3dmetal_no_longer_gives_is_an_earlier_version_and_turning_on_drops_it() {
    let install = Install::new();
    install.give_shader_folder(Some(FOLDER));
    install.set_shader(Some(ShaderCacheSize::Gb10));
    install.give_shader_folder(None);
    let states = states(&install.shader().report);
    assert_eq!(
        [&states[2], &states[5]],
        [&FileState::PatchedEarlierIdentity; 2]
    );
    install.set_shader(Some(ShaderCacheSize::Gb10));
    for arch in [Intel, Arm] {
        assert_eq!(install.settings(arch), Some(on_10_gb(None)));
    }
}

#[test]
fn turning_off_beside_the_cpu_switch_keeps_its_line_and_drops_the_folder() {
    let install = Install::new();
    install.give_shader_folder(Some(FOLDER));
    install.set_cpu(true);
    install.set_shader(Some(ShaderCacheSize::Gb10));
    assert_eq!(
        install.settings(Intel),
        Some(format!("cpu_features=on\n{}", on_10_gb(Some(FOLDER))))
    );
    install.set_shader(None);
    assert_eq!(
        install.settings(Intel).as_deref(),
        Some("cpu_features=on\n")
    );
}
