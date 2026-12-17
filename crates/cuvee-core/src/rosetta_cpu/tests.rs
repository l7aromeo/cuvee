//! The CPU switch, on made-up files in temporary folders.

use std::fs;
use std::sync::atomic::Ordering;

use super::*;
use crate::library::NOT_IN_APP;
use crate::library::harness::{Install, RefusesOne, put};
use crate::library::testing::{current, earlier, library, library_named};
use crate::ntdll::NO_ROOM;
use crate::ntdll::testing::{ntdll_with, shipped, with_room};
use crate::patch::testing::FakeSigner;
use crate::report::{Outcome, Summary};
use crate::rosetta_cpu::sites::testing::text_of;
use crate::runner::Arch::{Arm, Intel};
use crate::shader_cache::ShaderCacheSize;

/// The states of `ntdll.so`, the library and the settings.
fn held(report: &Report) -> [FileState; 3] {
    let states: Vec<FileState> = report.files.iter().map(|f| f.after.clone()).collect();
    states.try_into().unwrap()
}

/// An install with `ntdll` as its x86_64 ntdll.so.
fn with(ntdll: &[u8]) -> Install {
    let install = Install::without_arm();
    put(&install.files.intel.ntdll.installed, ntdll);
    install
}

#[test]
fn a_shipped_runner_holds_nothing_of_the_switch() {
    let report = Install::new().cpu();
    assert_eq!(report.summary, Summary::Original);
    let labels: Vec<&str> = report.files.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["ntdll.so (x86_64)", "cuvee.dylib", "cuvee.conf"]);
}

#[test]
fn turning_on_installs_the_library_and_its_settings_then_edits_ntdll() {
    let install = Install::new();
    let arm = install.held(Arm);
    let report = install.set_cpu(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert!(report.files.iter().all(|f| f.outcome == Outcome::Patched));
    assert_eq!(
        fs::read(&install.files.intel.library).unwrap(),
        current(Intel)
    );
    assert_eq!(
        install.settings(Intel).as_deref(),
        Some("cpu_features=on\n")
    );
    assert_eq!(
        *install.signer.identifiers.lock().unwrap(),
        [Some("cuvee".to_owned()), Some("ntdll".to_owned())]
    );
    assert_eq!(install.cpu().summary, Summary::Patched);
    assert_eq!(
        install.held(Arm),
        arm,
        "only Intel bottles run under Rosetta"
    );
}

#[test]
fn turning_off_puts_ntdll_back_then_removes_the_others() {
    let install = Install::new();
    install.set_cpu(true);
    let report = install.set_cpu(false);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
    assert_eq!(report.files[1].outcome, Outcome::Removed);
    assert_eq!(report.files[2].outcome, Outcome::Removed);
    assert_eq!(install.held(Intel), [Some(shipped()), None, None]);
}

#[test]
fn turning_off_what_is_off_does_nothing() {
    let install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    let before = install.snapshot();
    let report = install.set_cpu(false);
    assert_eq!(install.snapshot(), before);
    assert_eq!(report.summary, Summary::Original);
    assert!(report.files.iter().all(|f| f.outcome == Outcome::Unchanged));
}

#[test]
fn a_build_that_cannot_take_the_edit_gets_no_library() {
    let install = with(&ntdll_with(
        crate::wineloader::NAME,
        &text_of(&[vec![0x90; 32]]),
    ));
    let before = install.snapshot();
    let report = install.set_cpu(true);
    assert_eq!(install.snapshot(), before);
    assert_eq!(
        report.summary,
        Summary::Unsupported {
            reason: format!("ntdll.so (x86_64): {}", crate::ntdll::UNKNOWN_CONTEXT_CODE)
        }
    );
    assert!(matches!(report.files[0].outcome, Outcome::Refused { .. }));
    assert_eq!(report.files[1].outcome, Outcome::Unchanged);
}

#[test]
fn what_was_installed_for_an_edit_that_failed_comes_out_again() {
    let install = Install::new();
    let signer = RefusesOne {
        inner: &install.signer,
        refuse: "ntdll",
    };
    let report = set(&install.files.intel, true, &signer);
    assert!(
        matches!(report.files[0].outcome, Outcome::Failed { .. }),
        "{report:#?}"
    );
    assert_eq!(report.files[1].outcome, Outcome::Unchanged);
    assert_eq!(report.files[2].outcome, Outcome::Unchanged);
    assert_eq!(held(&report), [const { FileState::Original }; 3]);
    assert_eq!(install.held(Intel), [Some(shipped()), None, None]);
}

#[test]
fn a_library_that_cannot_be_signed_leaves_everything_alone() {
    let install = Install::new();
    let signer = RefusesOne {
        inner: &install.signer,
        refuse: "cuvee",
    };
    let before = install.snapshot();
    let report = set(&install.files.intel, true, &signer);
    assert!(
        matches!(&report.files[1].outcome, Outcome::Failed { reason } if reason.starts_with("it could not be signed")),
        "{report:#?}"
    );
    assert_eq!(install.snapshot(), before);
}

#[test]
fn an_install_from_before_the_settings_file_is_an_earlier_version() {
    let install = Install::new();
    install.set_cpu(true);
    put(&install.files.intel.library, &earlier(Intel));
    fs::remove_file(&install.files.intel.settings).unwrap();
    let report = install.cpu();
    assert_eq!(
        held(&report),
        [
            FileState::Patched,
            FileState::PatchedEarlierIdentity,
            FileState::PatchedEarlierIdentity
        ]
    );
    assert_eq!(report.summary, Summary::PatchedEarlierIdentity);
    let report = install.set_cpu(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(report.files[0].outcome, Outcome::Unchanged);
    assert_eq!(
        fs::read(&install.files.intel.library).unwrap(),
        current(Intel)
    );
}

#[test]
fn an_earlier_versions_install_is_taken_out_by_turning_off() {
    let install = Install::new();
    install.set_cpu(true);
    put(&install.files.intel.library, &earlier(Intel));
    fs::remove_file(&install.files.intel.settings).unwrap();
    let report = install.set_cpu(false);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
    assert_eq!(install.held(Intel), [Some(shipped()), None, None]);
}

#[test]
fn an_earlier_library_with_settings_is_replaced_by_this_apps() {
    let install = Install::new();
    install.set_cpu(true);
    put(&install.files.intel.library, &earlier(Intel));
    assert_eq!(install.cpu().summary, Summary::PatchedEarlierIdentity);
    let report = install.set_cpu(true);
    assert_eq!(report.files[1].outcome, Outcome::Patched, "{report:#?}");
    assert_eq!(report.files[2].outcome, Outcome::Unchanged);
    assert_eq!(report.summary, Summary::Patched);
}

#[test]
fn a_file_cuvee_did_not_write_is_never_written_over_or_removed() {
    for other in [
        b"a note".to_vec(),
        library_named(&[0xc3], "@rpath/libother.dylib"),
        // An executable rather than a library, named alike.
        {
            let mut exe = library(Intel, &[0xc3]);
            exe[12..16].copy_from_slice(&2_u32.to_le_bytes());
            exe
        },
    ] {
        for (was_on, on) in [(false, true), (true, false)] {
            let install = Install::new();
            if was_on {
                install.set_cpu(true);
            }
            put(&install.files.intel.library, &other);
            let before = install.snapshot();
            let report = install.set_cpu(on);
            assert_eq!(install.snapshot(), before, "{on}");
            assert_eq!(
                report.files[1].outcome,
                Outcome::Refused {
                    reason: "a file Cuvee did not write is in its place, so nothing was changed."
                        .into()
                }
            );
        }
    }
}

#[test]
fn a_library_whose_signature_fails_is_signed_again() {
    let install = Install::new();
    install.set_cpu(true);
    let fresh = FakeSigner::default();
    fresh
        .contents
        .lock()
        .unwrap()
        .push(fs::read(&install.files.intel.ntdll.installed).unwrap());
    assert_eq!(
        status(&install.files.intel, &fresh).files[1].after,
        FileState::PatchedUnsigned
    );
    let report = set(&install.files.intel, true, &fresh);
    assert_eq!(report.files[1].before, FileState::PatchedUnsigned);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(fresh.signed.load(Ordering::SeqCst), 1);
}

#[test]
fn an_app_without_its_library_changes_nothing() {
    let mut install = Install::new();
    install.files.intel.bundled = None;
    let before = install.snapshot();
    let report = install.set_cpu(true);
    assert_eq!(install.snapshot(), before);
    assert_eq!(
        report.files[1].outcome,
        Outcome::Refused {
            reason: NOT_IN_APP.into()
        }
    );
    // A library already installed cannot be judged without the app's.
    install.files.intel.bundled = Some(install.dir.path().join("nowhere/cuvee.dylib"));
    put(&install.files.intel.library, &current(Intel));
    assert!(matches!(
        install.cpu().files[1].after,
        FileState::Unrecognised { .. }
    ));
}

/// Settings changed by hand are partly on with this switch's line, and with
/// the shader switch's alone say nothing of this one.
#[test]
fn changed_settings_count_only_with_its_line() {
    let install = Install::new();
    install.set_cpu(true);
    put(&install.files.intel.settings, b"cpu_features=on\nmore=1\n");
    assert_eq!(
        held(&install.cpu()),
        [
            FileState::Patched,
            FileState::Patched,
            FileState::PartlyPatched
        ]
    );

    let install = Install::new();
    install.set_shader(Some(ShaderCacheSize::Gb5));
    put(
        &install.files.intel.settings,
        b"shader_cache_mib=5120\nmore=1\n",
    );
    let report = install.cpu();
    assert_eq!(held(&report), [const { FileState::Original }; 3]);
    assert_eq!(report.summary, Summary::Original);
}

/// Each file of the switch gone or changed by hand: partly on, completed
/// by turning on and taken out by turning off.
#[test]
fn a_share_that_is_not_whole_is_partly_on_and_goes_both_ways() {
    type Change = fn(&Install);
    let changes: [(&str, Change); 4] = [
        ("no library", |i| {
            fs::remove_file(&i.files.intel.library).unwrap();
        }),
        ("no settings", |i| {
            fs::remove_file(&i.files.intel.settings).unwrap();
        }),
        ("other settings", |i| {
            put(&i.files.intel.settings, b"cpu_features=on\nmore=1\n");
        }),
        ("ntdll.so put back", |i| {
            put(&i.files.intel.ntdll.installed, &shipped());
        }),
    ];
    for (name, change) in changes {
        for on in [true, false] {
            let install = Install::new();
            install.set_cpu(true);
            let whole = install.held(Intel);
            change(&install);
            assert_eq!(install.cpu().summary, Summary::PartlyPatched, "{name}");
            let report = install.set_cpu(on);
            let want = if on {
                whole
            } else {
                [Some(shipped()), None, None]
            };
            assert_eq!(install.held(Intel), want, "{name}, {on}: {report:#?}");
        }
    }
}

#[test]
fn a_runner_without_room_reads_as_unsupported_with_the_reason_as_a_clause() {
    let install = with(&with_room(&shipped(), 8));
    let report = install.cpu();
    assert_eq!(
        report.summary,
        Summary::Unsupported {
            reason: format!("ntdll.so (x86_64): {NO_ROOM}")
        }
    );
    assert_eq!(
        report.files[0].note.as_deref(),
        Some("the command needs 56 bytes after the load commands, and there are 8")
    );
}

#[test]
fn a_missing_ntdll_changes_nothing() {
    let install = Install::without_arm();
    fs::remove_file(&install.files.intel.ntdll.installed).unwrap();
    assert_eq!(install.cpu().summary, Summary::Missing);
    let report = install.set_cpu(true);
    assert!(
        matches!(&report.files[0].outcome, Outcome::Refused { reason } if reason.contains("was not found")),
        "{report:#?}"
    );
    assert_eq!(install.held(Intel), [None, None, None]);
}

/// Settings that claim the switch do not make the library read as there
/// when the Wine it would go beside is gone.
#[test]
fn settings_left_without_their_wine_leave_the_library_missing() {
    let install = Install::without_arm();
    fs::remove_file(&install.files.intel.ntdll.installed).unwrap();
    put(&install.files.intel.settings, b"cpu_features=on\n");
    assert_eq!(
        held(&install.cpu()),
        [FileState::Missing, FileState::Missing, FileState::Patched]
    );
}

#[test]
fn a_library_still_loaded_stays_when_ntdll_cannot_be_put_back() {
    let install = Install::new();
    install.set_hidden(Intel, true);
    install.set_cpu(true);
    let before = install.snapshot();
    // With WINELOADER still hidden, ntdll.so is written and signed again.
    let signer = RefusesOne {
        inner: &install.signer,
        refuse: "ntdll",
    };
    let report = set(&install.files.intel, false, &signer);
    assert!(
        matches!(report.files[0].outcome, Outcome::Failed { .. }),
        "{report:#?}"
    );
    assert_eq!(report.files[1].outcome, Outcome::Unchanged);
    assert_eq!(install.snapshot(), before);
}
