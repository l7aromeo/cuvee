//! The launcher script's edits, on made-up scripts in temporary folders.

use super::*;
use crate::testing::tempdir;
use std::sync::Mutex;
use tempfile::TempDir;

/// A made-up launcher with both edits' anchors, as `bin/wine` has them.
const SCRIPT: &str = "#!/usr/bin/perl\nuse strict;\nCXBottle::set_environment($cxconfig, \"Bottle environment variables\");\nmy $cmd = \"wine\";\nexec $cmd, @wine_args, @args\n";

/// A second edit after another anchor, as the launcher variables' block
/// is, so the two are seen to leave each other alone.
const REOPEN: Edit = Edit {
    label: "reopen",
    anchor: "CXBottle::set_environment($cxconfig, \"Bottle environment variables\");",
    anchor_name: "the line that sets the bottle's variables",
    side: Side::After,
    lines: &["# reopen", "reopen_launcher();"],
    earlier: &[&["# reopen", "reopen_launcher_as_before();"]],
};

const HIDE: &Edit = &crate::wineloader::LAUNCHER_EDIT;

fn edits() -> Vec<&'static Edit> {
    vec![HIDE, &REOPEN]
}

const HIDDEN_LINE: &str = "delete $ENV{WINELOADER};";

fn hidden() -> String {
    SCRIPT.replace("exec $cmd", &format!("{HIDDEN_LINE}\nexec $cmd"))
}

fn reopened() -> String {
    SCRIPT.replace(
        "variables\");\n",
        "variables\");\n# reopen\nreopen_launcher();\n",
    )
}

/// [`SCRIPT`] with [`REOPEN`]'s earlier form, as an earlier version wrote it.
fn reopened_before() -> String {
    SCRIPT.replace(
        "variables\");\n",
        "variables\");\n# reopen\nreopen_launcher_as_before();\n",
    )
}

fn both() -> String {
    reopened().replace("exec $cmd", &format!("{HIDDEN_LINE}\nexec $cmd"))
}

/// A checker that records what it was given and refuses on demand.
#[derive(Default)]
struct FakeCheck {
    refuse: bool,
    seen: Mutex<Vec<Vec<u8>>>,
}

impl Checker for FakeCheck {
    fn check(&self, path: &Path) -> Result<(), String> {
        self.seen.lock().unwrap().push(fs::read(path).unwrap());
        if self.refuse {
            Err("syntax error at line 3".into())
        } else {
            Ok(())
        }
    }
}

struct Setup {
    _dir: TempDir,
    script: Script,
}

impl Setup {
    fn new(installed: &str) -> Setup {
        let dir = tempdir();
        let script = Script {
            installed: dir.path().join("app/bin/wine"),
            keep: dir.path().join("keep/bin/wine"),
        };
        fs::create_dir_all(dir.path().join("app/bin")).unwrap();
        fs::write(&script.installed, installed).unwrap();
        Setup { _dir: dir, script }
    }

    fn installed(&self) -> String {
        String::from_utf8(fs::read(&self.script.installed).unwrap()).unwrap()
    }

    fn kept(&self) -> Option<String> {
        fs::read(&self.script.keep)
            .ok()
            .map(|k| String::from_utf8(k).unwrap())
    }

    fn put_kept(&self, text: &str) {
        fs::create_dir_all(self.script.keep.parent().unwrap()).unwrap();
        fs::write(&self.script.keep, text).unwrap();
    }

    fn set(&self, index: usize, on: bool) -> FileReport {
        set(&self.script, &edits(), index, on, &FakeCheck::default())
    }
}

fn refusal(report: &FileReport) -> &str {
    match &report.outcome {
        Outcome::Refused { reason } => reason,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn render_with(edits: &[&Edit], wanted: &[Option<Form>]) -> String {
    String::from_utf8(render(SCRIPT.as_bytes(), edits, wanted).unwrap()).unwrap()
}

#[test]
fn a_script_reads_as_its_original_and_the_edits_it_holds() {
    for (text, present) in [
        (SCRIPT.to_owned(), vec![None, None]),
        (hidden(), vec![Some(Form::Current), None]),
        (reopened(), vec![None, Some(Form::Current)]),
        (both(), vec![Some(Form::Current), Some(Form::Current)]),
    ] {
        let reading = read(text.as_bytes(), &edits()).unwrap();
        assert_eq!(reading.held, present, "{text}");
        assert_eq!(reading.original, SCRIPT.as_bytes(), "{text}");
    }
}

#[test]
fn an_anchor_missing_or_found_twice_leaves_its_edit_unplaced_and_reads_the_others() {
    let missing = reopened().replace("exec $cmd, @wine_args, @args\n", "exec $cmd\n");
    let twice = format!("{}exec $cmd, @wine_args, @args\n", reopened());
    for (text, why) in [
        (missing, "the line that starts Wine was not found"),
        (twice, "the line that starts Wine was found more than once"),
    ] {
        let reading = read(text.as_bytes(), &edits()).unwrap();
        assert!(
            reading.unplaced[0]
                .as_deref()
                .is_some_and(|r| r.contains(why)),
            "{text}: {reading:?}"
        );
        assert_eq!(reading.unplaced[1], None, "{text}");
        assert_eq!(reading.held, [None, Some(Form::Current)], "{text}");
    }
}

#[test]
fn an_unplaced_edit_reads_unsupported_and_is_refused_while_the_other_turns() {
    let without = SCRIPT.replace("exec $cmd, @wine_args, @args\n", "exec $cmd\n");
    let setup = Setup::new(&without);
    let state = status(&setup.script, &edits(), 0).after;
    assert!(
        matches!(&state, FileState::Unrecognised { reason, .. } if reason.contains("was not found")),
        "{state:?}"
    );
    // A kept file in the way is not what stops it, so it is not told.
    setup.put_kept("#!/usr/bin/perl\n");
    assert_eq!(keep_refusal(&setup.script, &edits(), 0), None);
    let report = setup.set(0, true);
    assert!(refusal(&report).contains("not supported"), "{report:?}");
    assert_eq!(setup.installed(), without);
    fs::remove_file(&setup.script.keep).unwrap();
    assert_eq!(setup.set(1, true).outcome, Outcome::Patched);
    assert_eq!(status(&setup.script, &edits(), 1).after, FileState::Patched);
}

#[test]
fn an_edit_line_anywhere_else_is_refused() {
    // Before the wrong line, after its own anchor, within a line, a second
    // copy beside a real edit, and another edit's line out of place.
    for text in [
        SCRIPT.replace("my $cmd", &format!("{HIDDEN_LINE}\nmy $cmd")),
        format!("{SCRIPT}{HIDDEN_LINE}\n"),
        SCRIPT.replace("use strict;", &format!("use strict; {HIDDEN_LINE}")),
        hidden().replace("use strict;", &format!("use strict; {HIDDEN_LINE}")),
        SCRIPT.replace("exec $cmd", "reopen_launcher();\nexec $cmd"),
    ] {
        let error = read(text.as_bytes(), &edits()).unwrap_err().to_string();
        assert!(
            error.contains("away from where Cuvee writes it"),
            "{text}: {error}"
        );
    }
}

/// An edit at its anchor in a form this version doesn't know, as one an
/// earlier or later version of Cuvee wrote: a line of its own changed,
/// added or left out.
fn reopened_otherwise() -> [String; 3] {
    [
        reopened().replace("reopen_launcher();", "reopen_launcher_from_elsewhere();"),
        reopened().replace("# reopen\n", "# reopen\nreopen_more();\n"),
        SCRIPT.replace("variables\");\n", "variables\");\n# reopen\n"),
    ]
}

#[test]
fn an_edit_at_its_anchor_in_a_form_not_known_is_another_versions() {
    for text in reopened_otherwise() {
        let Err(Unread::AnotherVersion(error)) = read(text.as_bytes(), &edits()) else {
            panic!("{text}: {:?}", read(text.as_bytes(), &edits()));
        };
        assert!(error.contains("for the reopen"), "{error}");
        assert!(
            error.contains("turn that switch off in the version of Cuvee that wrote")
                && error.contains("reinstall"),
            "{error}"
        );
    }
}

#[test]
fn an_edit_line_away_from_its_anchor_is_not_another_versions() {
    // Its anchor's next line is the vendor's, so nothing of it sits where
    // Cuvee writes it.
    let text = SCRIPT.replace("exec $cmd", "# reopen\nexec $cmd");
    let Err(Unread::Unknown(error)) = read(text.as_bytes(), &edits()) else {
        panic!("{:?}", read(text.as_bytes(), &edits()));
    };
    assert!(error.contains("`# reopen` away from where"), "{error}");
}

#[test]
fn another_versions_edit_is_never_written() {
    for text in reopened_otherwise() {
        let setup = Setup::new(&text);
        for (index, on) in [(0, true), (1, true), (1, false)] {
            let report = setup.set(index, on);
            assert!(
                matches!(&report.after, FileState::AnotherVersion { .. }),
                "{report:?}"
            );
            let refusal = refusal(&report);
            assert!(refusal.contains("another version of Cuvee"), "{refusal}");
            assert!(!refusal.contains("build is not supported"), "{refusal}");
        }
        assert_eq!(setup.installed(), text);
        assert_eq!(setup.kept(), None);
    }
}

#[test]
fn an_edit_at_the_top_of_the_file_has_no_room_and_is_no_edit() {
    let top: Edit = Edit {
        anchor: "#!/usr/bin/perl",
        ..crate::wineloader::LAUNCHER_EDIT
    };
    let reading = read(SCRIPT.as_bytes(), &[&top]).unwrap();
    assert_eq!(reading.held, [None]);
}

#[test]
fn what_is_not_unix_utf8_text_is_refused() {
    let crlf = SCRIPT.replace('\n', "\r\n");
    let error = read(crlf.as_bytes(), &edits()).unwrap_err().to_string();
    assert!(error.contains("Windows line endings"), "{error}");
    let mut binary = SCRIPT.as_bytes().to_vec();
    binary.push(0xff);
    let error = read(&binary, &edits()).unwrap_err().to_string();
    assert!(error.contains("not UTF-8"), "{error}");
}

#[test]
fn each_edit_is_written_at_its_anchor_whatever_the_others() {
    let all = edits();
    let on = Some(Form::Current);
    assert_eq!(render_with(&all, &[None, None]), SCRIPT);
    assert_eq!(render_with(&all, &[on, None]), hidden());
    assert_eq!(render_with(&all, &[None, on]), reopened());
    assert_eq!(render_with(&all, &[on, on]), both());
    // The order edits are listed in does not change where they go.
    assert_eq!(render_with(&[&REOPEN, HIDE], &[on, on]), both());
}

#[test]
fn writing_from_a_file_that_holds_an_edit_is_refused() {
    let error = render(hidden().as_bytes(), &edits(), &[Some(Form::Current), None]).unwrap_err();
    assert!(error.contains("holds an edit already"), "{error}");
}

#[test]
fn hiding_keeps_the_original_once_and_writes_the_line() {
    let setup = Setup::new(SCRIPT);
    let check = FakeCheck::default();
    let report = set(&setup.script, &edits(), 0, true, &check);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(
        (report.before, report.after),
        (FileState::Original, FileState::Patched)
    );
    assert_eq!(setup.installed(), hidden());
    assert_eq!(setup.kept().as_deref(), Some(SCRIPT));
    // The copy checked is the copy that was put in place.
    assert_eq!(
        check.seen.lock().unwrap().as_slice(),
        [hidden().into_bytes()]
    );
    // Already hidden: nothing is written or checked again.
    let again = FakeCheck::default();
    let report = set(&setup.script, &edits(), 0, true, &again);
    assert_eq!(report.outcome, Outcome::Unchanged);
    assert!(again.seen.lock().unwrap().is_empty());
}

#[test]
fn turning_one_edit_on_or_off_leaves_the_other() {
    let setup = Setup::new(&reopened());
    // The installed file holds an edit, so it is not kept as the original.
    let report = setup.set(0, true);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(setup.installed(), both());
    assert_eq!(setup.kept(), None);
    setup.put_kept(SCRIPT);
    assert_eq!(setup.set(0, false).outcome, Outcome::Removed);
    assert_eq!(setup.installed(), reopened());
    assert_eq!(setup.set(1, false).outcome, Outcome::Removed);
    assert_eq!(setup.installed(), SCRIPT);
    assert_eq!(setup.set(0, true).outcome, Outcome::Patched);
    assert_eq!(setup.installed(), hidden());
}

#[test]
fn turning_off_without_a_kept_original_is_refused() {
    let setup = Setup::new(&hidden());
    let report = setup.set(0, false);
    assert!(
        refusal(&report).contains("no original of it was kept"),
        "{report:?}"
    );
    assert_eq!(setup.installed(), hidden());
}

#[test]
fn another_build_kept_is_never_replaced_nor_put_back() {
    let other = SCRIPT.replace("use strict;", "use strict; use warnings;");
    let setup = Setup::new(SCRIPT);
    setup.put_kept(&other);
    let report = setup.set(0, true);
    assert!(refusal(&report).contains("another build"), "{report:?}");
    assert_eq!(setup.installed(), SCRIPT);
    assert_eq!(setup.kept(), Some(other.clone()));
    let setup = Setup::new(&hidden());
    setup.put_kept(&other);
    let report = setup.set(0, false);
    assert!(
        refusal(&report).contains("not this build's original"),
        "{report:?}"
    );
    assert_eq!(setup.installed(), hidden());
}

#[test]
fn a_kept_file_holding_an_edit_is_no_original_and_never_replaced() {
    let setup = Setup::new(&hidden());
    setup.put_kept(&hidden());
    let report = setup.set(0, false);
    assert!(
        refusal(&report).contains("not this build's original"),
        "{report:?}"
    );
    let setup = Setup::new(SCRIPT);
    setup.put_kept(&hidden());
    let report = setup.set(0, true);
    assert!(
        refusal(&report).contains("holds a changed copy"),
        "{report:?}"
    );
    assert_eq!(setup.installed(), SCRIPT);
    assert_eq!(setup.kept(), Some(hidden()));
}

#[test]
fn a_kept_file_not_read_says_why() {
    let crlf = SCRIPT.replace('\n', "\r\n");
    let setup = Setup::new(SCRIPT);
    setup.put_kept(&crlf);
    let report = setup.set(0, true);
    assert!(
        refusal(&report).contains("no launcher Cuvee can read (it has Windows line endings)"),
        "{report:?}"
    );
    assert_eq!(setup.kept().as_deref(), Some(crlf.as_str()));
}

#[test]
fn a_kept_file_the_engine_cannot_read_is_never_replaced() {
    // Another build's launcher, without the anchor an edit needs.
    let other = "#!/usr/bin/perl\nexec \"wine\", @ARGV\n";
    let setup = Setup::new(SCRIPT);
    setup.put_kept(other);
    let report = setup.set(0, true);
    assert!(refusal(&report).contains("must not be lost"), "{report:?}");
    assert_eq!(setup.installed(), SCRIPT);
    assert_eq!(setup.kept().as_deref(), Some(other));
}

#[test]
fn a_kept_file_that_stops_the_edit_is_told_before_anything_is_written() {
    let setup = Setup::new(SCRIPT);
    assert_eq!(keep_refusal(&setup.script, &edits(), 0), None);
    for kept in [
        hidden(),
        "#!/usr/bin/perl\n".to_owned(),
        SCRIPT.replace("use strict;", ""),
    ] {
        setup.put_kept(&kept);
        let refusal = keep_refusal(&setup.script, &edits(), 0);
        assert!(
            refusal
                .as_deref()
                .is_some_and(|r| r.ends_with("Move it elsewhere, then try again.")),
            "{kept}: {refusal:?}"
        );
    }
    setup.put_kept(SCRIPT);
    assert_eq!(keep_refusal(&setup.script, &edits(), 0), None);
    // An edit already in place is not written again, so nothing stops it.
    let setup = Setup::new(&hidden());
    setup.put_kept("#!/usr/bin/perl\n");
    assert_eq!(keep_refusal(&setup.script, &edits(), 0), None);
}

#[test]
fn a_script_the_engine_does_not_know_is_left_untouched() {
    let unknown = format!("{SCRIPT}{HIDDEN_LINE}\n");
    let setup = Setup::new(&unknown);
    let report = setup.set(0, true);
    assert!(refusal(&report).contains("not supported"), "{report:?}");
    assert!(matches!(report.after, FileState::Unrecognised { .. }));
    assert_eq!(setup.installed(), unknown);
    assert_eq!(setup.kept(), None);
}

#[test]
fn a_copy_perl_refuses_is_never_put_in_place() {
    let setup = Setup::new(SCRIPT);
    let check = FakeCheck {
        refuse: true,
        ..FakeCheck::default()
    };
    let report = set(&setup.script, &edits(), 0, true, &check);
    match &report.outcome {
        Outcome::Failed { reason } => {
            assert!(reason.contains("syntax error at line 3"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(setup.installed(), SCRIPT);
    assert_eq!(report.after, FileState::Original);
    assert!(!crate::fsx::temp_path(&setup.script.installed).exists());
}

#[test]
fn the_installed_files_permissions_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let setup = Setup::new(SCRIPT);
    fs::set_permissions(&setup.script.installed, fs::Permissions::from_mode(0o755)).unwrap();
    setup.set(0, true);
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&setup.script.installed), 0o755);
    assert_eq!(mode(&setup.script.keep), 0o755);
}

#[test]
fn a_missing_script_reads_missing_and_is_not_created() {
    let setup = Setup::new(SCRIPT);
    fs::remove_file(&setup.script.installed).unwrap();
    assert_eq!(status(&setup.script, &edits(), 0).after, FileState::Missing);
    assert_eq!(setup.set(0, true).outcome, Outcome::Unchanged);
    assert!(!setup.script.installed.exists());
}

#[test]
fn status_reads_the_one_edit_asked_about() {
    let setup = Setup::new(&reopened());
    assert_eq!(
        status(&setup.script, &edits(), 0).after,
        FileState::Original
    );
    assert_eq!(status(&setup.script, &edits(), 1).after, FileState::Patched);
    assert_eq!(
        status(&setup.script, &edits(), 0).label,
        "bin/wine (WINELOADER)"
    );
}

/// `perl -c` on a script: macOS's Perl accepts one that compiles and
/// refuses one that does not. Skipped where that Perl is not.
#[test]
fn perl_check_tells_a_script_that_compiles_from_one_that_does_not() {
    if !Path::new(crate::fsx::PERL).exists() {
        eprintln!("skipped: {} is not on this Mac", crate::fsx::PERL);
        return;
    }
    let dir = tempdir();
    let good = dir.path().join("good.pl");
    let bad = dir.path().join("bad.pl");
    fs::write(&good, "my %e = %ENV;\ndelete $ENV{WINELOADER};\n").unwrap();
    fs::write(&bad, "sub broken {\n").unwrap();
    assert_eq!(PerlCheck.check(&good), Ok(()));
    let error = PerlCheck.check(&bad).unwrap_err();
    assert!(error.contains("Missing right curly"), "{error}");
}

#[test]
fn an_earlier_form_reads_as_patched_by_an_earlier_version_over_the_original() {
    let reading = read(reopened_before().as_bytes(), &edits()).unwrap();
    assert_eq!(reading.held, [None, Some(Form::Earlier(0))]);
    assert_eq!(reading.original, SCRIPT.as_bytes());
    let setup = Setup::new(&reopened_before());
    assert_eq!(
        status(&setup.script, &edits(), 1).after,
        FileState::PatchedEarlierIdentity
    );
}

#[test]
fn turning_an_earlier_form_on_writes_the_current_one() {
    let setup = Setup::new(&reopened_before());
    let report = setup.set(1, true);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(
        (report.before, report.after),
        (FileState::PatchedEarlierIdentity, FileState::Patched)
    );
    assert_eq!(setup.installed(), reopened());
    // A file holding an edit in any form is no original.
    assert_eq!(setup.kept(), None);
}

#[test]
fn turning_an_earlier_form_off_puts_the_original_back() {
    let setup = Setup::new(&reopened_before());
    setup.put_kept(SCRIPT);
    let report = setup.set(1, false);
    assert_eq!(report.outcome, Outcome::Removed);
    assert_eq!(report.after, FileState::Original);
    assert_eq!(setup.installed(), SCRIPT);
}

#[test]
fn turning_one_edit_leaves_the_others_earlier_form_as_found() {
    let setup = Setup::new(&reopened_before());
    setup.put_kept(SCRIPT);
    assert_eq!(setup.set(0, true).outcome, Outcome::Patched);
    let with_hidden = reopened_before().replace("exec $cmd", &format!("{HIDDEN_LINE}\nexec $cmd"));
    assert_eq!(setup.installed(), with_hidden);
    assert_eq!(setup.set(0, false).outcome, Outcome::Removed);
    assert_eq!(setup.installed(), reopened_before());
}

#[test]
fn an_earlier_forms_line_anywhere_else_is_refused() {
    for text in [
        SCRIPT.replace("exec $cmd", "reopen_launcher_as_before();\nexec $cmd"),
        // Beside the current form, which takes the anchor's place.
        reopened().replace("my $cmd", "reopen_launcher_as_before();\nmy $cmd"),
    ] {
        let error = read(text.as_bytes(), &edits()).unwrap_err().to_string();
        assert!(
            error.contains("reopen_launcher_as_before();") && error.contains("away from where"),
            "{text}: {error}"
        );
    }
}

#[test]
fn a_kept_file_holding_an_earlier_form_is_no_original() {
    let setup = Setup::new(SCRIPT);
    setup.put_kept(&reopened_before());
    let told = keep_refusal(&setup.script, &edits(), 1);
    assert!(
        told.as_deref()
            .is_some_and(|r| r.contains("holds a changed copy")),
        "{told:?}"
    );
    let report = setup.set(1, true);
    assert!(
        refusal(&report).contains("holds a changed copy"),
        "{report:?}"
    );
    assert_eq!(setup.installed(), SCRIPT);
    assert_eq!(setup.kept(), Some(reopened_before()));
    let setup = Setup::new(&reopened_before());
    setup.put_kept(&reopened_before());
    let report = setup.set(1, false);
    assert!(
        refusal(&report).contains("not this build's original"),
        "{report:?}"
    );
    assert_eq!(setup.installed(), reopened_before());
}

/// Writing the current form over an earlier one goes through the same
/// check of the kept file as writing it anew, so a kept file that stops
/// the one stops the other, and is told before anything is written.
#[test]
fn a_kept_file_that_stops_the_edit_stops_writing_over_an_earlier_form() {
    let setup = Setup::new(&reopened_before());
    setup.put_kept("#!/usr/bin/perl\n");
    let told = keep_refusal(&setup.script, &edits(), 1);
    assert!(
        told.as_deref()
            .is_some_and(|r| r.contains("must not be lost")),
        "{told:?}"
    );
    let report = setup.set(1, true);
    assert!(refusal(&report).contains("must not be lost"), "{report:?}");
    assert_eq!(setup.installed(), reopened_before());
}

#[test]
fn the_launcher_edit_is_where_its_index_says() {
    assert!(*EDITS[LAUNCHER_EDIT_INDEX] == crate::wineloader::LAUNCHER_EDIT);
}

/// A third edit after the same anchor as [`REOPEN`], so the two stack.
const STACKED: Edit = Edit {
    label: "stacked",
    anchor: REOPEN.anchor,
    anchor_name: REOPEN.anchor_name,
    side: Side::After,
    lines: &["# stacked"],
    earlier: &[],
};

/// Edits after one anchor stack outward in the order listed: the first next
/// to the anchor, then the next past it. Each reads back where it is
/// written, alone or with the other, and the other order is refused.
#[test]
fn edits_after_one_anchor_stack_outward_in_order() {
    let all: [&Edit; 2] = [&REOPEN, &STACKED];
    let on = Some(Form::Current);
    let anchor = format!("{}\n", REOPEN.anchor);
    let reopen = format!("{}\n{}\n", REOPEN.lines[0], REOPEN.lines[1]);
    let stacked = format!("{}\n", STACKED.lines[0]);
    for (wanted, after) in [
        ([on, None], reopen.clone()),
        ([None, on], stacked.clone()),
        ([on, on], format!("{reopen}{stacked}")),
    ] {
        let text = render_with(&all, &wanted);
        assert_eq!(text, SCRIPT.replace(&anchor, &format!("{anchor}{after}")));
        let reading = read(text.as_bytes(), &all).unwrap();
        assert_eq!(reading.held, wanted, "{text}");
        assert_eq!(reading.original, SCRIPT.as_bytes(), "{text}");
    }
    let swapped = SCRIPT.replace(&anchor, &format!("{anchor}{stacked}{reopen}"));
    assert!(read(swapped.as_bytes(), &all).is_err(), "{swapped}");
}
