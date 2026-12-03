//! dxmt.conf and NVIDIA mode on made-up files.

use super::*;
use tempfile::TempDir;

const ID: GpuIdentity = GpuIdentity::YAAGL;
/// [`OURS`] moved to the RTX 5090: the values that differ are written
/// again ahead of the vendor, which every card shares.
const MOVED_TO_5090: &str = "dxgi.customDeviceId = 2B85\ndxgi.customDeviceDesc = \"NVIDIA GeForce RTX 5090\"\ndxgi.customVendorId = 10DE\n";
const OURS: &str = "dxgi.customVendorId = 10DE\ndxgi.customDeviceId = 2684\ndxgi.customDeviceDesc = \"NVIDIA GeForce RTX 4090\"\n";

struct Conf {
    _dir: TempDir,
    conf: DxmtConf,
}

impl Conf {
    fn new(content: Option<&[u8]>) -> Conf {
        let dir = TempDir::new().unwrap();
        let conf = DxmtConf {
            path: dir.path().join(DXMT_CONF),
            created_marker: dir.path().join("keep/Settings/dxmt.conf.created"),
            added_record: dir.path().join("keep/Settings/dxmt.conf.added"),
        };
        if let Some(content) = content {
            fs::write(&conf.path, content).unwrap();
        }
        Conf { _dir: dir, conf }
    }

    fn text(&self) -> Option<String> {
        fs::read_to_string(&self.conf.path).ok()
    }
}

#[test]
fn absent_file_is_created_and_removed_again() {
    let c = Conf::new(None);
    assert_eq!(c.conf.state(&ID), FileState::Original);
    let report = c.conf.set(&ID);
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(c.text().as_deref(), Some(OURS));
    assert!(c.conf.created_marker.exists());
    let report = c.conf.unset(&ID);
    assert_eq!(report.outcome, Outcome::Removed);
    assert_eq!(report.after, FileState::Original);
    assert!(!c.conf.path.exists());
    assert!(!c.conf.created_marker.exists());
    assert!(!c.conf.added_record.exists());
}

#[test]
fn existing_content_stays_byte_for_byte() {
    let mine = "# my settings\r\nd3d11.preferredMaxFrameRate = 60\r\n\r\n[GenshinImpact.exe]\r\ndxgi.forceSDR = True\r\n";
    let c = Conf::new(Some(mine.as_bytes()));
    c.conf.set(&ID);
    let text = c.text().unwrap();
    assert!(text.starts_with("dxgi.customVendorId = 10DE\r\n"));
    assert!(text.ends_with(mine));
    assert!(!c.conf.created_marker.exists());
    assert_eq!(c.conf.set(&ID).outcome, Outcome::Unchanged);
    c.conf.unset(&ID);
    assert_eq!(c.text().as_deref(), Some(mine));
}

#[test]
fn own_values_win_and_survive_removal() {
    let mine = "dxgi.customDeviceId = 1234\n";
    let c = Conf::new(Some(mine.as_bytes()));
    assert_eq!(c.conf.state(&ID), FileState::PartlyPatched);
    c.conf.set(&ID);
    assert_eq!(
        c.conf.state(&ID),
        FileState::OwnValues {
            keys: vec![DEVICE_OPTION.into()]
        }
    );
    assert_eq!(c.text().unwrap().matches(DEVICE_OPTION).count(), 1);
    c.conf.unset(&ID);
    assert_eq!(c.text().as_deref(), Some(mine));
}

#[test]
fn the_identity_s_values_set_by_the_user_are_theirs_and_survive_removal() {
    let c = Conf::new(Some(OURS.as_bytes()));
    let all = vec![
        VENDOR_OPTION.to_owned(),
        DEVICE_OPTION.to_owned(),
        NAME_OPTION.to_owned(),
    ];
    assert_eq!(c.conf.state(&ID), FileState::OwnValues { keys: all });
    assert_eq!(c.conf.set(&ID).outcome, Outcome::Unchanged);
    assert!(!c.conf.added_record.exists());
    assert_eq!(c.conf.unset(&ID).outcome, Outcome::Unchanged);
    assert_eq!(c.text().as_deref(), Some(OURS));
}

#[test]
fn only_the_options_the_engine_added_are_removed() {
    let mine = "dxgi.customVendorId = 10DE\n";
    let c = Conf::new(Some(mine.as_bytes()));
    c.conf.set(&ID);
    assert_eq!(
        fs::read_to_string(&c.conf.added_record).unwrap(),
        format!("{DEVICE_OPTION}\n{NAME_OPTION}\n")
    );
    assert_eq!(
        c.conf.state(&ID),
        FileState::OwnValues {
            keys: vec![VENDOR_OPTION.into()]
        }
    );
    assert_eq!(c.conf.unset(&ID).outcome, Outcome::Removed);
    assert_eq!(c.text().as_deref(), Some(mine));
    assert!(!c.conf.added_record.exists());
}

#[test]
fn without_its_record_nothing_counts_as_the_engine_s() {
    let c = Conf::new(Some(b"# mine\n"));
    c.conf.set(&ID);
    fs::remove_file(&c.conf.added_record).unwrap();
    assert!(matches!(c.conf.state(&ID), FileState::OwnValues { .. }));
    assert_eq!(c.conf.unset(&ID).outcome, Outcome::Unchanged);
    assert!(c.text().unwrap().starts_with(OURS));
}

#[test]
fn an_option_the_user_changed_after_apply_is_theirs() {
    let c = Conf::new(Some(b"# mine\n"));
    c.conf.set(&ID);
    let changed = c.text().unwrap().replace("= 2684", "= 1234");
    fs::write(&c.conf.path, &changed).unwrap();
    c.conf.unset(&ID);
    assert_eq!(
        c.text().as_deref(),
        Some("dxgi.customDeviceId = 1234\n# mine\n")
    );
    assert!(!c.conf.added_record.exists());
}

/// Yaagl's identity for the RTX 5090.
fn rtx5090() -> &'static GpuIdentity {
    crate::RunnerKind::Yaagl.identity(crate::Card::Rtx5090)
}

#[test]
fn moving_to_another_card_replaces_only_the_values_that_differ() {
    let c = Conf::new(None);
    c.conf.set(&ID);
    let report = c.conf.set(rtx5090());
    assert_eq!(report.outcome, Outcome::Patched);
    assert_eq!(report.after, FileState::Patched);
    assert_eq!(
        c.text().as_deref(),
        Some(MOVED_TO_5090),
        "the vendor, the same for every card, stays where it was"
    );
    c.conf.unset(rtx5090());
    assert!(!c.conf.path.exists());
}

#[test]
fn moving_to_another_card_keeps_a_value_the_user_changed() {
    let c = Conf::new(Some(b"# mine\n"));
    c.conf.set(&ID);
    let changed = c.text().unwrap().replace("= 2684", "= 1234");
    fs::write(&c.conf.path, &changed).unwrap();
    c.conf.set(rtx5090());
    let text = c.text().unwrap();
    assert!(text.contains("dxgi.customDeviceId = 1234\n"), "{text}");
    assert!(!text.contains("2B85"), "{text}");
    assert!(text.contains("RTX 5090"), "{text}");
}

#[test]
fn moving_to_another_card_keeps_an_own_option_holding_a_third_card_s_value() {
    // The user's own device id is the RTX 4070's; the engine never added
    // it, so no move takes it out.
    let c = Conf::new(Some(b"dxgi.customDeviceId = 2786\n"));
    c.conf.set(&ID);
    c.conf.set(rtx5090());
    let text = c.text().unwrap();
    assert!(text.contains("dxgi.customDeviceId = 2786\n"), "{text}");
    assert!(!text.contains("2B85"), "{text}");
}

#[test]
fn reapplying_keeps_the_record_of_earlier_additions() {
    let c = Conf::new(None);
    c.conf.set(&ID);
    let without_device = c
        .text()
        .unwrap()
        .replace("dxgi.customDeviceId = 2684\n", "");
    fs::write(&c.conf.path, without_device).unwrap();
    assert_eq!(c.conf.set(&ID).outcome, Outcome::Patched);
    assert_eq!(c.conf.state(&ID), FileState::Patched);
    c.conf.unset(&ID);
    assert!(!c.conf.path.exists());
}

#[test]
fn notes_are_dropped_when_nothing_of_the_engine_s_is_left() {
    let c = Conf::new(Some(b"# mine\n"));
    c.conf.set(&ID);
    let theirs = "dxgi.customVendorId = 1002\ndxgi.customDeviceId = 1234\ndxgi.customDeviceDesc = X\n# mine\n";
    fs::write(&c.conf.path, theirs).unwrap();
    assert_eq!(c.conf.unset(&ID).outcome, Outcome::Unchanged);
    assert!(!c.conf.added_record.exists());
    let c = Conf::new(None);
    c.conf.set(&ID);
    fs::remove_file(&c.conf.path).unwrap();
    assert_eq!(c.conf.unset(&ID).outcome, Outcome::Unchanged);
    assert!(!c.conf.added_record.exists());
    assert!(!c.conf.created_marker.exists());
}

#[test]
fn options_inside_a_section_do_not_count_for_every_executable() {
    let mine = "[GenshinImpact.exe]\ndxgi.customVendorId = 1002\n";
    let c = Conf::new(Some(mine.as_bytes()));
    assert_eq!(c.conf.state(&ID), FileState::Original);
    c.conf.set(&ID);
    assert_eq!(c.conf.state(&ID), FileState::Patched);
    c.conf.unset(&ID);
    assert_eq!(c.text().as_deref(), Some(mine));
}

#[test]
fn a_created_file_the_user_added_to_is_kept() {
    let c = Conf::new(None);
    c.conf.set(&ID);
    let mut text = c.text().unwrap();
    text.push_str("dxgi.forceSDR = True\n");
    fs::write(&c.conf.path, &text).unwrap();
    c.conf.unset(&ID);
    assert_eq!(c.text().as_deref(), Some("dxgi.forceSDR = True\n"));
    assert!(!c.conf.created_marker.exists());
}

#[test]
fn a_file_that_is_not_text_is_left_alone() {
    let c = Conf::new(Some(&[0xFF, 0xFE, 0x00]));
    assert!(matches!(c.conf.state(&ID), FileState::Unrecognised { .. }));
    assert!(matches!(c.conf.set(&ID).outcome, Outcome::Failed { .. }));
    assert_eq!(fs::read(&c.conf.path).unwrap(), [0xFF, 0xFE, 0x00]);
}

#[test]
fn options_are_read_as_dxmt_reads_them() {
    assert_eq!(
        option("  dxgi.customDeviceDesc = \"A B\" # note\n"),
        Some(("dxgi.customDeviceDesc".into(), "A B".into()))
    );
    assert_eq!(option("# dxgi.customDeviceId = 1234\n"), None);
    assert_eq!(option("[GenshinImpact.exe]\n"), None);
}

const USER_REG: &str = "WINE REGISTRY Version 2\n;; All keys relative to \\\\User\\\\S-1-5-21\n\n[Control Panel\\\\Desktop] 1781836210\n\"Wallpaper\"=\"\"\n\n[Environment] 1781836210\n#time=1dcff938ce09c34\n\"TEMP\"=\"C:\\\\users\\\\u\\\\Temp\"\n\n[Software\\\\Wine] 1781836210\n";

fn user_reg(content: &str) -> (TempDir, NvidiaMode) {
    let dir = TempDir::new().unwrap();
    let mode = NvidiaMode {
        user_reg: dir.path().join("user.reg"),
        added_marker: dir.path().join("keep/Settings/user.reg.added"),
    };
    fs::write(&mode.user_reg, content).unwrap();
    (dir, mode)
}

#[test]
fn nvidia_mode_goes_into_the_environment_key_and_out_again() {
    let (_dir, mode) = user_reg(USER_REG);
    assert_eq!(mode.state(), FileState::Original);
    assert_eq!(mode.set().outcome, Outcome::Patched);
    let text = fs::read_to_string(&mode.user_reg).unwrap();
    assert!(text.contains(
        "\"TEMP\"=\"C:\\\\users\\\\u\\\\Temp\"\n\"DXMT_ENABLE_NVEXT\"=\"1\"\n\n[Software"
    ));
    assert_eq!(mode.state(), FileState::Patched);
    assert!(mode.added_marker.exists());
    assert_eq!(mode.set().outcome, Outcome::Unchanged);
    assert_eq!(mode.unset().outcome, Outcome::Removed);
    assert_eq!(fs::read_to_string(&mode.user_reg).unwrap(), USER_REG);
    assert!(!mode.added_marker.exists());
}

#[test]
fn nvidia_mode_the_user_turned_on_stays_on() {
    let own = USER_REG.replace("\"TEMP\"", "\"DXMT_ENABLE_NVEXT\"=\"1\"\n\"TEMP\"");
    let (_dir, mode) = user_reg(&own);
    assert_eq!(
        mode.state(),
        FileState::OwnValues {
            keys: vec![NVEXT_KEY.into()]
        }
    );
    assert_eq!(mode.set().outcome, Outcome::Unchanged);
    assert!(!mode.added_marker.exists());
    assert_eq!(mode.unset().outcome, Outcome::Unchanged);
    assert_eq!(fs::read_to_string(&mode.user_reg).unwrap(), own);
}

#[test]
fn nvidia_mode_the_user_changed_after_apply_is_theirs() {
    let (_dir, mode) = user_reg(USER_REG);
    mode.set();
    let changed = fs::read_to_string(&mode.user_reg)
        .unwrap()
        .replace("NVEXT\"=\"1\"", "NVEXT\"=\"0\"");
    fs::write(&mode.user_reg, &changed).unwrap();
    assert_eq!(mode.unset().outcome, Outcome::Unchanged);
    assert_eq!(fs::read_to_string(&mode.user_reg).unwrap(), changed);
    assert!(!mode.added_marker.exists());
}

#[test]
fn an_own_nvidia_mode_value_is_kept() {
    let own = USER_REG.replace("\"TEMP\"", "\"DXMT_ENABLE_NVEXT\"=\"0\"\n\"TEMP\"");
    let (_dir, mode) = user_reg(&own);
    assert!(matches!(mode.state(), FileState::OwnValues { .. }));
    assert_eq!(mode.set().outcome, Outcome::Unchanged);
    assert_eq!(mode.unset().outcome, Outcome::Unchanged);
    assert_eq!(fs::read_to_string(&mode.user_reg).unwrap(), own);
}

#[test]
fn a_prefix_without_an_environment_key_is_unrecognised() {
    let (_dir, mode) = user_reg("WINE REGISTRY Version 2\n\n[Software\\\\Wine] 1\n");
    assert!(matches!(mode.state(), FileState::Unrecognised { .. }));
}

#[test]
fn a_prefix_without_user_reg_is_missing() {
    let dir = TempDir::new().unwrap();
    let mode = NvidiaMode {
        user_reg: dir.path().join("user.reg"),
        added_marker: dir.path().join("user.reg.added"),
    };
    assert_eq!(mode.state(), FileState::Missing);
}

#[test]
fn a_conf_that_cannot_be_read_is_unrecognised() {
    let c = Conf::new(None);
    fs::create_dir(&c.conf.path).unwrap();
    assert!(matches!(c.conf.state(&ID), FileState::Unrecognised { .. }));
}

#[test]
fn a_record_that_cannot_be_read_makes_the_conf_unrecognised() {
    let c = Conf::new(Some(OURS.as_bytes()));
    fs::create_dir_all(&c.conf.added_record).unwrap();
    assert!(matches!(c.conf.state(&ID), FileState::Unrecognised { .. }));
}

#[test]
fn removing_keeps_the_same_options_inside_a_section() {
    let c = Conf::new(None);
    c.conf.set(&ID);
    fs::write(&c.conf.path, format!("{OURS}[Game.exe]\n{OURS}")).unwrap();
    assert_eq!(c.conf.unset(&ID).outcome, Outcome::Removed);
    assert_eq!(c.text(), Some(format!("[Game.exe]\n{OURS}")));
}

#[test]
fn some_of_the_identity_s_options_is_partly_patched() {
    let c = Conf::new(None);
    c.conf.set(&ID);
    let rest: String = OURS.lines().skip(1).map(|l| format!("{l}\n")).collect();
    fs::write(&c.conf.path, rest).unwrap();
    assert_eq!(c.conf.state(&ID), FileState::PartlyPatched);
}
