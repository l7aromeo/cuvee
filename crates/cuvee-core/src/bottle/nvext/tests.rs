//! The switch in made-up bottles in a temporary folder.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;

const CONF: &str = r#";; CrossOver Bottle Configuration File
[Bottle]
"WineArch" = "win64"

;; User defined environment variables
[EnvironmentVariables]
"CX_GRAPHICS_BACKEND" = "dxmt"
;;"PROMPT" = "$p$g"

[ManagedUpdatePolicy]
"Enabled" = "1"
"#;

const HEADER: &str = "[EnvironmentVariables]\n";
const ON: &str = "\"DXMT_ENABLE_NVEXT\" = \"1\"\n";

struct B {
    _dir: tempfile::TempDir,
    switch: NvidiaSwitch,
}

impl B {
    fn new(conf: &str) -> B {
        let dir = tempfile::tempdir().unwrap();
        let bottle = dir.path().join("bottle");
        fs::create_dir_all(&bottle).unwrap();
        fs::write(bottle.join(CONFIG_FILE), conf).unwrap();
        let switch = NvidiaSwitch::new(&bottle, dir.path().join("keep").join("nvext.added"));
        B { _dir: dir, switch }
    }

    fn with(line: &str) -> B {
        B::new(&CONF.replace(HEADER, &format!("{HEADER}{line}")))
    }

    fn conf(&self) -> String {
        fs::read_to_string(self.switch.dir.join(CONFIG_FILE)).unwrap()
    }

    fn noted(&self) -> bool {
        self.switch.added_record.exists()
    }

    /// Makes the bottle's folder read-only, so cxbottle.conf cannot be
    /// replaced.
    fn lock(&self, locked: bool) {
        let mode = if locked { 0o555 } else { 0o755 };
        fs::set_permissions(&self.switch.dir, fs::Permissions::from_mode(mode)).unwrap();
    }
}

fn outcome(report: &FileReport) -> (FileState, FileState, Outcome) {
    (
        report.before.clone(),
        report.after.clone(),
        report.outcome.clone(),
    )
}

fn own() -> FileState {
    FileState::OwnValues {
        keys: vec!["DXMT_ENABLE_NVEXT".into()],
    }
}

#[test]
fn an_absent_switch_is_turned_on_and_noted() {
    let b = B::new(CONF);
    let report = b.switch.set();
    assert_eq!(
        outcome(&report),
        (FileState::Original, FileState::Patched, Outcome::Patched)
    );
    assert_eq!(report.label, "DXMT_ENABLE_NVEXT");
    assert_eq!(report.path, b.switch.dir.join(CONFIG_FILE));
    assert_eq!(report.note, None);
    assert_eq!(b.conf(), CONF.replace(HEADER, &format!("{HEADER}{ON}")));
    assert!(b.noted());
}

#[test]
fn restore_takes_out_only_the_switch_cuvee_added() {
    let b = B::new(CONF);
    b.switch.set();
    let report = b.switch.unset();
    assert_eq!(
        outcome(&report),
        (FileState::Patched, FileState::Original, Outcome::Removed)
    );
    assert_eq!(b.conf(), CONF);
    assert!(!b.noted());
}

#[test]
fn the_bottle_s_own_on_is_left_and_not_noted() {
    let b = B::with(ON);
    let before = b.conf();
    assert_eq!(
        outcome(&b.switch.set()),
        (FileState::Patched, FileState::Patched, Outcome::Unchanged)
    );
    assert!(!b.noted());
    assert_eq!(b.switch.unset().outcome, Outcome::Unchanged);
    assert_eq!(b.conf(), before);
}

#[test]
fn the_bottle_s_own_off_is_kept_and_said() {
    for value in ["0", "true"] {
        let b = B::with(&format!("\"DXMT_ENABLE_NVEXT\" = \"{value}\"\n"));
        let before = b.conf();
        let report = b.switch.set();
        assert_eq!(
            outcome(&report),
            (own(), own(), Outcome::Unchanged),
            "{value}"
        );
        assert_eq!(report.note.as_deref(), Some(TURNED_OFF));
        assert_eq!(b.switch.status().note.as_deref(), Some(TURNED_OFF));
        assert!(!b.noted());
        assert_eq!(b.switch.unset().outcome, Outcome::Unchanged);
        assert_eq!(b.conf(), before);
    }
}

#[test]
fn a_switch_turned_off_since_is_kept_and_forgotten() {
    let b = B::new(CONF);
    b.switch.set();
    let off = b.conf().replace(ON, "\"DXMT_ENABLE_NVEXT\" = \"0\"\n");
    fs::write(b.switch.dir.join(CONFIG_FILE), &off).unwrap();
    assert_eq!(b.switch.unset().outcome, Outcome::Unchanged);
    assert_eq!(b.conf(), off);
    assert!(!b.noted());
}

#[test]
fn a_switch_taken_out_since_is_forgotten() {
    let b = B::new(CONF);
    b.switch.set();
    fs::write(b.switch.dir.join(CONFIG_FILE), CONF).unwrap();
    assert_eq!(
        outcome(&b.switch.unset()),
        (FileState::Original, FileState::Original, Outcome::Unchanged)
    );
    assert!(!b.noted());
}

#[test]
fn a_bottle_without_an_environment_section_is_refused() {
    let conf = CONF
        .replace(HEADER, "")
        .replace("\"CX_GRAPHICS_BACKEND\" = \"dxmt\"\n", "");
    let b = B::new(&conf);
    assert_eq!(
        b.switch.set().outcome,
        Outcome::Refused {
            reason: "cxbottle.conf has no [EnvironmentVariables] section, so it was left \
                     untouched"
                .into()
        }
    );
    assert_eq!(b.conf(), conf);
    assert!(!b.noted());
}

#[test]
fn a_bottle_without_its_settings_is_refused() {
    let b = B::new(CONF);
    fs::remove_file(b.switch.dir.join(CONFIG_FILE)).unwrap();
    let report = b.switch.set();
    assert_eq!(
        outcome(&report),
        (
            FileState::Missing,
            FileState::Missing,
            Outcome::Refused {
                reason: format!("{} does not exist", report.path.display())
            }
        )
    );
    assert!(!b.noted());
}

#[test]
fn settings_that_are_not_text_are_refused() {
    let b = B::new(CONF);
    fs::write(b.switch.dir.join(CONFIG_FILE), [0xFF, 0xFE]).unwrap();
    let report = b.switch.set();
    let FileState::Unrecognised { reason } = &report.before else {
        panic!("{report:?}");
    };
    assert!(reason.contains("not UTF-8"), "{reason}");
    assert_eq!(
        report.outcome,
        Outcome::Refused {
            reason: reason.clone()
        }
    );
    assert!(!b.noted());
}

#[test]
fn a_write_that_fails_leaves_no_note() {
    let b = B::new(CONF);
    b.lock(true);
    let report = b.switch.set();
    b.lock(false);
    assert!(
        matches!(report.outcome, Outcome::Failed { .. }),
        "{report:?}"
    );
    assert_eq!(report.after, FileState::Original);
    assert_eq!(b.conf(), CONF);
    assert!(!b.noted());
}

#[test]
fn a_restore_that_fails_keeps_the_note_for_the_next() {
    let b = B::new(CONF);
    b.switch.set();
    b.lock(true);
    let report = b.switch.unset();
    b.lock(false);
    assert!(
        matches!(report.outcome, Outcome::Failed { .. }),
        "{report:?}"
    );
    assert!(b.noted());
    assert_eq!(b.switch.unset().outcome, Outcome::Removed);
    assert_eq!(b.conf(), CONF);
}

#[test]
fn windows_line_endings_are_kept() {
    let conf = CONF.replace('\n', "\r\n");
    let b = B::new(&conf);
    b.switch.set();
    assert!(b.conf().contains("\"DXMT_ENABLE_NVEXT\" = \"1\"\r\n"));
    b.switch.unset();
    assert_eq!(b.conf(), conf);
}

#[test]
fn added_is_only_a_switch_cuvee_turned_on_that_is_still_on() {
    let b = B::new(CONF);
    assert!(!b.switch.added());
    b.switch.set();
    assert!(b.switch.added());
    let off = b.conf().replace(ON, "\"DXMT_ENABLE_NVEXT\" = \"0\"\n");
    fs::write(b.switch.config(), &off).unwrap();
    assert!(!b.switch.added(), "turned off since");
    assert!(!B::with(ON).switch.added(), "the bottle's own");
}
