//! The multi frame generation switch, on made-up launchers and runners in
//! temporary folders.

use std::fs;
use std::process::Command;

use super::*;
use crate::library::harness::{Install, RefusesOne, put};
use crate::report::{FileState, Outcome, Summary};
use crate::script::PerlCheck;
use crate::testing::tempdir;

/// A made-up launcher and where its original is kept.
struct L {
    _dir: tempfile::TempDir,
    script: Script,
}

impl L {
    fn new(text: &str) -> L {
        let dir = tempdir();
        let installed = dir.path().join("bin").join("wine");
        put(&installed, text.as_bytes());
        let script = Script {
            installed,
            keep: dir.path().join("keep").join("bin").join("wine"),
        };
        L { _dir: dir, script }
    }

    fn text(&self) -> String {
        fs::read_to_string(&self.script.installed).unwrap()
    }

    fn set(&self, view: &FrameGenerationView, on: bool) -> crate::report::FileReport {
        set(&self.script, view, on, &PerlCheck).files.remove(0)
    }

    /// Paces frames or not, as the launcher reads now.
    fn pace(&self, paced: bool) -> crate::report::FileReport {
        set_pacing(&self.script, &offered(&self.script), paced, &PerlCheck)
            .files
            .remove(0)
    }
}

/// The switch where both kinds of bottle can use it.
fn offered(script: &Script) -> FrameGenerationView {
    FrameGenerationView {
        report: status(script),
        unpaced: pacing_status(script),
        intel: None,
        arm: None,
        earlier_library: false,
    }
}

/// The switch where neither kind can, for `why`.
fn held(script: &Script, why: &str) -> FrameGenerationView {
    FrameGenerationView {
        report: status(script),
        unpaced: pacing_status(script),
        intel: Some(why.to_owned()),
        arm: Some(why.to_owned()),
        earlier_library: false,
    }
}

/// A launcher that sets the bottle's variables as CrossOver's does, from
/// the value given as its argument, then prints the variable Cuvee's
/// library reads.
const PRINTS: &str = "#!/usr/bin/perl\nsub CXBottle::set_environment { $ENV{CUVEE_MFG} = $_[0] if length $_[0]; }\nmy $cxconfig = $ARGV[0];\n{\n    CXBottle::set_environment($cxconfig, \"Bottle environment variables\");\n}\nprint $ENV{CUVEE_MFG} // \"unset\";\n";

/// What the launcher `l` hands the game, for a bottle that sets
/// `CUVEE_MFG` to `own`, or not at all where it is empty.
fn handed(l: &L, own: &str) -> String {
    let out = Command::new("/usr/bin/perl")
        .arg(&l.script.installed)
        .arg(own)
        .env_remove("CUVEE_MFG")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn the_line_goes_right_before_the_bottle_s_variables_and_comes_out_again() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    let on = l.set(&offered(&l.script), true);
    assert_eq!(
        (on.before, on.after, on.outcome),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    let placed = format!("{}\n{}\n", LAUNCHER_EDIT.lines[0], LAUNCHER_EDIT.anchor);
    assert_eq!(l.text().matches(&placed).count(), 1, "{}", l.text());
    assert_eq!(status(&l.script).summary, Summary::Patched);
    assert_eq!(l.set(&offered(&l.script), true).outcome, Outcome::Unchanged);
    let off = l.set(&offered(&l.script), false);
    assert_eq!(off.outcome, Outcome::Removed);
    assert_eq!(l.text(), shipped);
}

/// The launcher's value reaches the game, and a bottle's own beats it.
#[test]
fn every_bottle_gets_the_variable_and_one_that_sets_it_keeps_its_own() {
    let l = L::new(PRINTS);
    assert_eq!(handed(&l, ""), "unset");
    l.set(&offered(&l.script), true);
    assert_eq!(handed(&l, ""), "1");
    assert_eq!(handed(&l, "0"), "0");
    l.set(&offered(&l.script), false);
    assert_eq!(handed(&l, ""), "unset");
}

/// The launcher variables' block sits on the other side of the same line,
/// and each switch leaves the other's lines alone.
#[test]
fn it_turns_on_and_off_beside_the_launcher_variables_block() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    let env = crate::launcher_env::Files {
        script: l.script.clone(),
        kinds: vec![Arch::Intel],
    };
    let block = crate::launcher_env::set(&env, true, &PerlCheck);
    assert_eq!(block.files[0].outcome, Outcome::Patched);
    assert_eq!(l.set(&offered(&l.script), true).outcome, Outcome::Patched);
    let both = l.text();
    assert!(both.contains(crate::launcher_env::MARKER));
    let line = both.find(LAUNCHER_EDIT.lines[0]).unwrap();
    let anchor = both.find(LAUNCHER_EDIT.anchor).unwrap();
    let marker = both.find(crate::launcher_env::MARKER).unwrap();
    assert!(line < anchor && anchor < marker, "{both}");
    assert_eq!(l.set(&offered(&l.script), false).outcome, Outcome::Removed);
    assert!(l.text().contains(crate::launcher_env::MARKER));
    assert!(!l.text().contains(LAUNCHER_EDIT.lines[0]));
    assert_eq!(
        crate::launcher_env::set(&env, false, &PerlCheck).files[0].outcome,
        Outcome::Removed
    );
    assert_eq!(l.text(), shipped);
}

#[test]
fn turning_on_where_no_bottle_can_use_it_writes_nothing() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    let report = l.set(&held(&l.script, RAY_TRACING_OFF), true);
    assert_eq!(
        report.outcome,
        Outcome::Refused {
            reason: format!("{RAY_TRACING_OFF} Nothing was changed.")
        }
    );
    assert_eq!(l.text(), shipped);
    assert!(!l.script.keep.exists());
}

/// A line Cuvee wrote always comes out, also once no bottle can use it.
#[test]
fn turning_off_where_no_bottle_can_use_it_still_takes_the_line_out() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    l.set(&offered(&l.script), true);
    let off = l.set(&held(&l.script, RAY_TRACING_OFF), false);
    assert_eq!(off.outcome, Outcome::Removed);
    assert_eq!(l.text(), shipped);
}

#[test]
fn a_launcher_without_the_line_it_goes_beside_is_refused() {
    let shipped = "#!/usr/bin/perl\nexec $cmd, @wine_args, @args\n";
    let l = L::new(shipped);
    let report = l.set(&offered(&l.script), true);
    assert!(
        matches!(&report.outcome, Outcome::Refused { reason }
            if reason.contains("the line that sets the bottle's variables was not found")),
        "{report:?}"
    );
    assert_eq!(l.text(), shipped);
}

#[test]
fn one_kind_that_can_use_it_is_enough_to_turn_it_on() {
    let l = L::new(crate::launcher_env::testing::LAUNCHER);
    let mut view = offered(&l.script);
    view.arm = Some(NO_D3DMETAL_ARM.to_owned());
    assert_eq!(view.refusal(), None);
    assert_eq!(l.set(&view, true).outcome, Outcome::Patched);
}

#[test]
fn kinds_held_back_for_different_reasons_say_both() {
    let l = L::new(crate::launcher_env::testing::LAUNCHER);
    let mut view = held(&l.script, NO_D3DMETAL_INTEL);
    view.arm = Some(NO_D3DMETAL_ARM.to_owned());
    assert_eq!(
        view.refusal().as_deref(),
        Some(format!("Intel bottles: {NO_D3DMETAL_INTEL} Arm bottles: {NO_D3DMETAL_ARM}").as_str())
    );
}

/// Where one kind waits on the ray tracing switch and the other cannot use
/// it at all, turning that switch on is what to do.
#[test]
fn a_kind_waiting_on_ray_tracing_is_the_reason_given() {
    let l = L::new(crate::launcher_env::testing::LAUNCHER);
    for (intel, arm) in [
        (RAY_TRACING_OFF, NO_D3DMETAL_ARM),
        (NO_D3DMETAL_INTEL, RAY_TRACING_OFF),
    ] {
        let mut view = held(&l.script, intel);
        view.arm = Some(arm.to_owned());
        assert!(view.waits_on_ray_tracing());
        assert_eq!(view.refusal().as_deref(), Some(RAY_TRACING_OFF));
    }
}

// MARK: who can use it, as the ray tracing switch reads

fn view_of(install: &Install, dlss_off: Option<&str>) -> FrameGenerationView {
    let l = L::new(crate::launcher_env::testing::LAUNCHER);
    view(&l.script, &install.ray_tracing(), dlss_off)
}

#[test]
fn a_runner_without_the_ray_tracing_switch_waits_on_it() {
    let view = view_of(&Install::new(), None);
    let off = Some(RAY_TRACING_OFF.to_owned());
    assert_eq!((view.intel.clone(), view.arm.clone()), (off.clone(), off));
    assert!(view.waits_on_ray_tracing());
    let reach = reach(&view);
    assert_eq!((reach.intel, reach.arm), (true, true));
    assert_eq!(reach.layer, Some(GraphicsLayer::D3dMetal));
}

#[test]
fn a_runner_with_the_ray_tracing_switch_on_offers_it_to_both_kinds() {
    let install = Install::new();
    install.set_ray_tracing(true);
    let view = view_of(&install, None);
    assert_eq!((view.intel.clone(), view.arm.clone()), (None, None));
    assert_eq!(view.unavailable(Arch::Intel), None);
    assert!(!view.waits_on_ray_tracing());
    assert_eq!(view.refusal(), None);
}

/// Where the settings name some other file, the library does nothing.
#[test]
fn a_ray_tracing_switch_only_partly_on_is_waited_on_again() {
    let install = Install::new();
    install.set_ray_tracing(true);
    let other = format!("ray_tracing={}\n", "0".repeat(64));
    put(&install.folder(Arch::Intel).settings, other.as_bytes());
    let view = view_of(&install, None);
    assert_eq!(view.unavailable(Arch::Intel), Some(RAY_TRACING_OFF));
    assert_eq!(view.unavailable(Arch::Arm), None);
    assert!(!view.waits_on_ray_tracing(), "Arm bottles can use it now");
}

#[test]
fn kinds_of_bottle_the_runner_does_not_run_with_d3dmetal_say_so() {
    let mut install = Install::new();
    install.d3dmetal_in_arm = false;
    fs::remove_file(&install.folder(Arch::Intel).ntdll.installed).unwrap();
    let view = view_of(&install, None);
    assert_eq!(view.unavailable(Arch::Intel), Some(NO_D3DMETAL_INTEL));
    assert_eq!(view.unavailable(Arch::Arm), Some(NO_D3DMETAL_ARM));
    assert!(!view.waits_on_ray_tracing());
    let reach = reach(&view);
    assert_eq!((reach.intel, reach.arm, reach.layer), (false, false, None));
}

/// Files of the ray tracing switch still there do nothing where D3DMetal
/// cannot be opened through them.
#[test]
fn a_runner_left_out_of_the_ray_tracing_fix_says_why_even_with_it_on() {
    let install = Install::new();
    install.set_ray_tracing(true);
    fs::remove_dir_all(&install.gptk).unwrap();
    let view = view_of(&install, None);
    for arch in Arch::ALL {
        let why = view.unavailable(arch).unwrap();
        assert!(
            why.starts_with("Multi frame generation needs Cuvee's D3DMetal library")
                && why.ends_with("this CrossOver has no D3DMetal."),
            "{why}"
        );
    }
}

/// Below the macOS CrossOver turns DLSS on for, D3DMetal makes no
/// interpolator, whatever the ray tracing switch reads.
#[test]
fn a_mac_that_keeps_dlss_off_cannot_use_it() {
    let install = Install::new();
    install.set_ray_tracing(true);
    let why = "DLSS stays off on this Mac.";
    let view = view_of(&install, Some(why));
    assert_eq!(
        (view.intel.as_deref(), view.arm.as_deref()),
        (Some(why), Some(why))
    );
    assert_eq!(view.refusal().as_deref(), Some(why));
    assert!(!view.waits_on_ray_tracing());
    let reach = reach(&view);
    assert_eq!((reach.intel, reach.arm), (false, false));
}

// MARK: a library an earlier Cuvee wrote

/// The switch as the disk reads, on the launcher `l` of `install`.
fn read(l: &L, install: &Install) -> FrameGenerationView {
    view(&l.script, &install.ray_tracing(), None)
}

/// Turns it on where an earlier library makes the frames, signing as
/// `signer` does.
fn update(l: &L, install: &Install, signer: &dyn crate::patch::Signer) -> Report {
    let update = crate::ray_tracing::update(&install.ray_tracing_files(), signer);
    turn_on_updated(&l.script, &read(l, install), update, &PerlCheck)
}

#[test]
fn the_line_with_an_earlier_library_reads_as_an_earlier_version_until_updated() {
    let l = L::new(crate::launcher_env::testing::LAUNCHER);
    let install = Install::new();
    install.set_ray_tracing(true);
    l.set(&offered(&l.script), true);
    let text = l.text();
    assert!(!read(&l, &install).earlier_library);
    install.put_earlier_d3dmetal(Arch::Arm);
    let earlier = read(&l, &install);
    assert!(earlier.earlier_library);
    assert_eq!(earlier.report.summary, Summary::PatchedEarlierIdentity);
    let labels: Vec<&str> = earlier
        .report
        .files
        .iter()
        .map(|f| f.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "bin/wine (Multi frame generation)",
            "cuvee-d3dmetal.dylib (arm64)"
        ]
    );
    // It can be used, so it can be turned on without the ray tracing switch.
    assert_eq!(earlier.refusal(), None);
    assert_eq!(l.pace(false).outcome, Outcome::Patched);
    assert_eq!(l.pace(true).outcome, Outcome::Removed);

    let report = update(&l, &install, &install.signer);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(report.files.last().unwrap().outcome, Outcome::Unchanged);
    assert_eq!(l.text(), text);
    let now = read(&l, &install);
    assert_eq!(now.report.summary, Summary::Patched);
    assert!(!now.earlier_library);
}

/// Without the line the switch is off, whatever library is there.
#[test]
fn an_earlier_library_without_the_line_reads_as_off_and_both_come_with_turning_on() {
    let l = L::new(crate::launcher_env::testing::LAUNCHER);
    let install = Install::new();
    install.set_ray_tracing(true);
    install.put_earlier_d3dmetal(Arch::Intel);
    let off = read(&l, &install);
    assert_eq!(off.report.summary, Summary::Original);
    assert!(off.earlier_library);
    let report = update(&l, &install, &install.signer);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    assert_eq!(report.files.last().unwrap().outcome, Outcome::Patched);
    assert_eq!(read(&l, &install).report.summary, Summary::Patched);
}

#[test]
fn a_library_that_cannot_be_replaced_leaves_the_line_as_it_is() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    let install = Install::new();
    install.set_ray_tracing(true);
    install.put_earlier_d3dmetal(Arch::Intel);
    let before = install.snapshot();
    let refuses = RefusesOne {
        inner: &install.signer,
        refuse: crate::library::D3DMETAL_IDENTIFIER,
    };
    let report = update(&l, &install, &refuses);
    assert!(
        report
            .files
            .iter()
            .any(|f| matches!(f.outcome, Outcome::Failed { .. })),
        "{report:#?}"
    );
    assert_eq!(l.text(), shipped);
    assert_eq!(install.snapshot(), before);
}

/// Held back by the Mac, the switch reads by its line alone, so it can
/// still be turned off.
#[test]
fn an_earlier_library_no_bottle_can_use_does_not_count() {
    let l = L::new(crate::launcher_env::testing::LAUNCHER);
    l.set(&offered(&l.script), true);
    let install = Install::new();
    install.set_ray_tracing(true);
    install.put_earlier_d3dmetal(Arch::Intel);
    let held = view(&l.script, &install.ray_tracing(), Some("DLSS stays off."));
    assert!(!held.earlier_library);
    assert_eq!(held.report.summary, Summary::Patched);
}

#[test]
fn an_unknown_launcher_reaches_nothing() {
    let l = L::new(
        "#!/usr/bin/perl\n    $ENV{CUVEE_MFG} = \"1\"; # Cuvee: multi frame generation; a bottle's own value, set next, wins\n",
    );
    let install = Install::new();
    let view = view(&l.script, &install.ray_tracing(), None);
    assert!(
        matches!(view.report.summary, Summary::Unsupported { .. }),
        "{:?}",
        view.report
    );
    assert_eq!(reach(&view), Reach::NOTHING);
}

/// A launcher that sets the bottle's variables as CrossOver's does, from
/// the value given as its argument, then prints the pacing the library
/// reads.
const PRINTS_PACING: &str = "#!/usr/bin/perl\nsub CXBottle::set_environment { $ENV{CUVEE_MFG_PACING} = $_[0] if length $_[0]; }\nmy $cxconfig = $ARGV[0];\n{\n    CXBottle::set_environment($cxconfig, \"Bottle environment variables\");\n}\nprint $ENV{CUVEE_MFG_PACING} // \"unset\";\n";

/// The pacing the launcher `l` hands the game, for a bottle that sets
/// `CUVEE_MFG_PACING` to `own`, or not at all where it is empty.
fn pacing_handed(l: &L, own: &str) -> String {
    let out = Command::new("/usr/bin/perl")
        .arg(&l.script.installed)
        .arg(own)
        .env_remove("CUVEE_MFG_PACING")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn frames_left_unpaced_get_a_second_line_beside_the_first_and_paced_again_lose_it() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    l.set(&offered(&l.script), true);
    let on = l.text();
    let off = l.pace(false);
    assert_eq!(
        (off.before, off.after, off.outcome),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    // Outward from the anchor in the order the edits are listed.
    let placed = format!(
        "{}\n{}\n{}\n",
        PACING_EDIT.lines[0], LAUNCHER_EDIT.lines[0], LAUNCHER_EDIT.anchor
    );
    assert_eq!(l.text().matches(&placed).count(), 1, "{}", l.text());
    assert_eq!(status(&l.script).summary, Summary::Patched);
    assert_eq!(pacing_status(&l.script).summary, Summary::Patched);
    assert_eq!(l.pace(false).outcome, Outcome::Unchanged);
    let paced = l.pace(true);
    assert_eq!(paced.outcome, Outcome::Removed);
    assert_eq!(l.text(), on);
    assert_eq!(l.pace(true).outcome, Outcome::Unchanged);
}

/// Unpaced, every game gets `uncapped`, and a bottle's own value wins.
#[test]
fn every_bottle_gets_uncapped_and_one_that_sets_pacing_keeps_its_own() {
    let l = L::new(PRINTS_PACING);
    l.set(&offered(&l.script), true);
    assert_eq!(pacing_handed(&l, ""), "unset");
    l.pace(false);
    assert_eq!(pacing_handed(&l, ""), "uncapped");
    assert_eq!(pacing_handed(&l, "paced"), "paced");
    l.pace(true);
    assert_eq!(pacing_handed(&l, ""), "unset");
}

#[test]
fn frames_cannot_be_left_unpaced_while_frame_generation_is_off() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    let off = l.pace(false);
    assert_eq!(
        off.outcome,
        Outcome::Refused {
            reason: format!("{PACING_NEEDS_FRAME_GENERATION} Nothing was changed.")
        }
    );
    assert_eq!(l.text(), shipped);
    // Pacing them, the default, needs nothing.
    assert_eq!(l.pace(true).outcome, Outcome::Unchanged);
}

/// Turning frame generation off takes the pacing line out too, and the
/// launcher is the shipped one again.
#[test]
fn turning_frame_generation_off_takes_both_lines_out() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    l.set(&offered(&l.script), true);
    l.pace(false);
    assert_eq!(script::restorable(&l.script, script::EDITS), Ok(()));
    let off = set(&l.script, &offered(&l.script), false, &PerlCheck);
    let outcomes: Vec<_> = off.files.iter().map(|f| f.outcome.clone()).collect();
    assert_eq!(outcomes, [Outcome::Removed, Outcome::Removed]);
    assert_eq!(l.text(), shipped);
    assert_eq!(pacing_status(&l.script).summary, Summary::Original);
}

/// A pacing line left on its own, with frame generation's line taken out
/// alone, still reads next to the anchor and comes out.
#[test]
fn a_pacing_line_without_frame_generation_s_still_reads_and_comes_out() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let l = L::new(shipped);
    l.set(&offered(&l.script), true);
    l.pace(false);
    let line = script::turn(&l.script, FRAME_GENERATION_EDIT_INDEX, false, &PerlCheck);
    assert_eq!(line.outcome, Outcome::Removed);
    let alone = format!("{}\n{}\n", PACING_EDIT.lines[0], LAUNCHER_EDIT.anchor);
    assert_eq!(l.text().matches(&alone).count(), 1, "{}", l.text());
    assert_eq!(status(&l.script).summary, Summary::Original);
    assert_eq!(pacing_status(&l.script).summary, Summary::Patched);
    assert_eq!(l.pace(true).outcome, Outcome::Removed);
    assert_eq!(l.text(), shipped);
}

/// The two lines the other way round are no order Cuvee writes: the file
/// is refused rather than guessed at.
#[test]
fn the_two_lines_in_the_other_order_are_refused() {
    let shipped = crate::launcher_env::testing::LAUNCHER;
    let swapped = shipped.replace(
        LAUNCHER_EDIT.anchor,
        &format!(
            "{}\n{}\n{}",
            LAUNCHER_EDIT.lines[0], PACING_EDIT.lines[0], LAUNCHER_EDIT.anchor
        ),
    );
    let l = L::new(&swapped);
    assert!(
        matches!(status(&l.script).summary, Summary::Unsupported { .. }),
        "{:?}",
        status(&l.script)
    );
    assert!(matches!(l.pace(true).outcome, Outcome::Refused { .. }));
    assert_eq!(l.text(), swapped);
}
