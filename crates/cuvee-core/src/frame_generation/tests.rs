//! The multi frame generation switch and the pacing one under it, on made-up
//! runners in temporary folders. What it shares with the other switches of
//! the library in front of D3DMetal is tested in `front::tests`.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;
use crate::digest::sha256_hex;
use crate::front::Cover;
use crate::library::harness::{Install, put};
use crate::library::testing::d3dmetal;
use crate::reach::GraphicsLayer;
use crate::report::Summary;
use crate::runner::Arch::{Arm, Intel};

/// The settings with `lines` of the switches in front of D3DMetal.
fn settings(lines: &str) -> Option<String> {
    Some(format!("d3dmetal={}\n{lines}", sha256_hex(&d3dmetal())))
}

/// How the pacing switch reads.
fn unpaced(install: &Install) -> Summary {
    install.frame_generation().unpaced.summary
}

#[test]
fn it_turns_on_alone_and_brings_the_library_itself() {
    let install = Install::new();
    let shipped = install.snapshot();
    let report = install.set_frame_generation(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    let view = install.frame_generation();
    assert_eq!(view.front.report.summary, Summary::Patched);
    assert_eq!(view.unpaced.summary, Summary::Original);
    assert_eq!(view.dlss_off, None);
    for arch in [Intel, Arm] {
        assert_eq!(install.held_d3dmetal(arch), Some(d3dmetal()));
        assert_eq!(install.settings(arch), settings("frame_generation=paced\n"));
    }
    assert_eq!(install.ray_tracing().report.summary, Summary::Original);
    install.set_frame_generation(false);
    let left: Vec<_> = install
        .snapshot()
        .into_iter()
        .zip(shipped)
        // The kept original of ntdll.so stays, as after any change.
        .filter(|((path, now), (_, before))| now != before && !path.starts_with(install.kept()))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Below the macOS CrossOver turns DLSS on for, D3DMetal makes no frames
/// between real ones: it cannot turn on and reaches nothing. One that is on,
/// as from before, can still be taken out.
#[test]
fn a_mac_that_keeps_dlss_off_cannot_turn_it_on_but_can_turn_it_off() {
    let why = "DLSS stays off on this Mac.";
    let install = Install::new();
    let files = install.front_files();
    let before = install.snapshot();
    let view = view(&files, Some(why), &install.signer);
    assert_eq!(view.dlss_off.as_deref(), Some(why));
    assert_eq!(reach(&view), Reach::NOTHING);
    let report = set(&files, true, Some(why), &install.signer);
    assert!(
        matches!(&report.files[2].outcome, Outcome::Refused { reason }
            if *reason == format!("{why} Nothing was changed.")),
        "{report:#?}"
    );
    assert!(install.snapshot() == before);

    install.set_frame_generation(true);
    let off = set(&files, false, Some(why), &install.signer);
    assert_eq!(off.summary, Summary::Original, "{off:#?}");
    assert_eq!(install.settings(Intel), None);
}

/// It reaches the kinds of bottle it covers, on or not, in D3DMetal alone.
#[test]
fn it_reaches_the_kinds_of_bottle_it_covers() {
    let mut install = Install::new();
    let reached = |install: &Install| {
        let reach = reach(&install.frame_generation());
        (reach.intel, reach.arm, reach.layer)
    };
    let d3dmetal = Some(GraphicsLayer::D3dMetal);
    assert_eq!(reached(&install), (true, true, d3dmetal));
    install.set_frame_generation(true);
    assert_eq!(reached(&install), (true, true, d3dmetal));
    install.d3dmetal_in_arm = false;
    assert_eq!(reached(&install), (true, false, d3dmetal));
    fs::remove_dir_all(&install.gptk).unwrap();
    assert_eq!(reached(&install), (false, false, None));
    assert!(matches!(
        install.frame_generation().front.intel,
        Cover::LeftOut(_)
    ));
}

// MARK: pacing the frames to the display

/// Under frame generation the frames stop being paced and are paced again,
/// for both kinds of bottle, with the ray tracing switch's line as it is.
#[test]
fn frames_go_out_unpaced_and_paced_again_beside_the_other_lines() {
    let install = Install::new();
    install.set_ray_tracing(true);
    install.set_frame_generation(true);
    for (paced, outcome, summary) in [
        (false, Outcome::Patched, Summary::Patched),
        (false, Outcome::Unchanged, Summary::Patched),
        (true, Outcome::Removed, Summary::Original),
        (true, Outcome::Unchanged, Summary::Original),
    ] {
        let report = install.set_pacing(paced);
        let labels: Vec<_> = report.files.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["cuvee.conf", "cuvee.conf (arm64)"]);
        for file in &report.files {
            assert_eq!(file.outcome, outcome, "{file:#?}");
        }
        assert_eq!(report.summary, summary);
        assert_eq!(unpaced(&install), summary);
        let how = if paced { "paced" } else { "uncapped" };
        for arch in [Intel, Arm] {
            assert_eq!(
                install.settings(arch),
                settings(&format!("ray_tracing=on\nframe_generation={how}\n"))
            );
        }
        for on in [
            install.ray_tracing().report,
            install.frame_generation().front.report,
        ] {
            assert_eq!(on.summary, Summary::Patched, "{on:#?}");
        }
    }
}

/// The choice is part of the switch above: it goes with it, and stays where
/// that is turned on again to be put right.
#[test]
fn the_pacing_choice_goes_with_frame_generation_and_stays_as_it_is_updated() {
    let install = Install::new();
    install.set_frame_generation(true);
    install.set_pacing(false);
    install.set_frame_generation(true);
    assert_eq!(unpaced(&install), Summary::Patched);
    install.set_frame_generation(false);
    assert_eq!(unpaced(&install), Summary::Original);
    install.set_frame_generation(true);
    assert_eq!(unpaced(&install), Summary::Original);
}

#[test]
fn frames_cannot_be_left_unpaced_while_frame_generation_is_off() {
    let install = Install::new();
    install.set_ray_tracing(true);
    let before = install.snapshot();
    let report = install.set_pacing(false);
    let [file] = &report.files[..] else {
        panic!("{report:#?}");
    };
    assert_eq!(file.label, "cuvee.conf");
    assert_eq!(
        file.outcome,
        Outcome::Refused {
            reason: format!("{PACING_NEEDS_FRAME_GENERATION} Nothing was changed.")
        }
    );
    // Pacing them is the default, so there is nothing to do.
    let paced = install.set_pacing(true);
    assert_eq!(paced.files[0].outcome, Outcome::Unchanged);
    assert!(install.snapshot() == before);
}

/// Each kind of bottle has settings of its own: two that differ read as
/// partly done, and a kind the switch is off in is not asked.
#[test]
fn kinds_of_bottle_that_differ_read_as_partly_unpaced_and_one_that_is_off_is_left_out() {
    let mut install = Install::new();
    install.set_frame_generation(true);
    let mixed = settings("frame_generation=uncapped\n").unwrap();
    put(&install.files.arm.settings, mixed.as_bytes());
    assert_eq!(unpaced(&install), Summary::PartlyPatched);
    assert_eq!(install.set_pacing(false).summary, Summary::Patched);

    install.set_frame_generation(false);
    install.d3dmetal_in_arm = false;
    install.set_frame_generation(true);
    install.d3dmetal_in_arm = true;
    let report = install.set_pacing(false);
    assert_eq!(report.files.len(), 1, "{report:#?}");
    assert_eq!(report.summary, Summary::Patched);
    assert_eq!(install.settings(Arm), None);
}

#[test]
fn settings_that_cannot_be_written_keep_the_pacing_they_hold() {
    let install = Install::without_arm();
    install.set_frame_generation(true);
    let dir = install.files.intel.settings.parent().unwrap().to_owned();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let report = install.set_pacing(false);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&report.files[0].outcome, Outcome::Failed { reason }
            if reason.ends_with("nothing was changed")),
        "{report:#?}"
    );
    assert_eq!(unpaced(&install), Summary::Original);
}
