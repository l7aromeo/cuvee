//! Bottle settings on a made-up cxbottle.conf shaped like CrossOver's.

use super::*;
use crate::testing::tempdir;
use tempfile::TempDir;

const ID: GpuIdentity = GpuIdentity::CROSSOVER;
/// CrossOver's identity for every card, which bottles are judged against.
const FAMILY: [GpuIdentity; 4] = crate::identity::CROSSOVER_IDENTITIES;

const D3DMETAL_CONF: &str = r#";; CrossOver Bottle Configuration File
[Bottle]
"WineArch" = "win64"

;; User defined environment variables
[EnvironmentVariables]
"CX_GRAPHICS_BACKEND" = "d3dmetal"
"D3DM_ENABLE_METALFX" = "1"
"DXMT_ENABLE_NVEXT" = "1"
;;"PROMPT" = "$p$g"

[ManagedUpdatePolicy]
"Enabled" = "1"
"#;

fn dxmt_conf() -> String {
    D3DMETAL_CONF.replace(
        r#""CX_GRAPHICS_BACKEND" = "d3dmetal""#,
        r#""CX_GRAPHICS_BACKEND" = "dxmt""#,
    )
}

struct B {
    dir: TempDir,
}

impl B {
    fn new(conf: &str) -> B {
        let dir = tempdir();
        fs::write(dir.path().join(CONFIG_FILE), conf).unwrap();
        B { dir }
    }

    fn conf(&self) -> String {
        fs::read_to_string(self.dir.path().join(CONFIG_FILE)).unwrap()
    }

    fn bottle(&self) -> Bottle {
        inspect(self.dir.path(), &FAMILY).unwrap()
    }

    fn set(&self) -> BottleChange {
        set(&self.bottle(), &ID, &FAMILY).unwrap()
    }

    fn unset(&self) -> BottleChange {
        unset(&self.bottle(), &FAMILY).unwrap()
    }
}

fn after_line(conf: &str, header: &str) -> String {
    let mut lines = conf.lines();
    lines.find(|l| *l == header);
    lines.next().unwrap_or_default().to_owned()
}

#[test]
fn d3dmetal_bottle_gets_both_keys_after_the_header() {
    let b = B::new(D3DMETAL_CONF);
    assert_eq!(b.bottle().backend, Backend::D3DMetal);
    assert_eq!(b.bottle().identity, BottleIdentity::NotSet);
    let change = b.set();
    assert!(change.changed);
    assert_eq!(change.added, vec![D3DMETAL_ID_KEY, D3DMETAL_NAME_KEY]);
    let conf = b.conf();
    assert_eq!(conf.lines().count(), D3DMETAL_CONF.lines().count() + 2);
    assert_eq!(
        after_line(&conf, ENV_SECTION),
        r#""D3DM_DEVICE_ID" = "0x2B85""#
    );
    assert!(conf.contains("\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 5090\"\n"));
    assert_eq!(b.bottle().identity, BottleIdentity::Set);
}

#[test]
fn second_set_changes_nothing() {
    let b = B::new(D3DMETAL_CONF);
    b.set();
    let before = b.conf();
    assert_eq!(
        b.set(),
        BottleChange::default(),
        "our values are not the bottle's own"
    );
    assert_eq!(b.conf(), before);
}

#[test]
fn unset_returns_the_original_file_and_then_finds_nothing() {
    let b = B::new(D3DMETAL_CONF);
    b.set();
    assert_eq!(b.unset().removed, vec![D3DMETAL_ID_KEY, D3DMETAL_NAME_KEY]);
    assert_eq!(b.conf(), D3DMETAL_CONF);
    assert!(!b.unset().changed);
}

#[test]
fn own_device_id_is_kept_and_survives_unset() {
    let own = D3DMETAL_CONF.replace(
        "\"D3DM_ENABLE_METALFX\" = \"1\"\n",
        "\"D3DM_ENABLE_METALFX\" = \"1\"\n\"D3DM_DEVICE_ID\" = \"0x1234\"\n",
    );
    let b = B::new(&own);
    assert_eq!(
        b.bottle().identity,
        BottleIdentity::Partial {
            missing: vec![D3DMETAL_NAME_KEY.into()]
        }
    );
    let change = b.set();
    assert_eq!(change.kept_own, vec![D3DMETAL_ID_KEY]);
    assert_eq!(change.added, vec![D3DMETAL_NAME_KEY]);
    assert_eq!(b.conf().matches("\"D3DM_DEVICE_ID\"").count(), 1);
    assert_eq!(
        b.bottle().identity,
        BottleIdentity::OwnValues {
            keys: vec![D3DMETAL_ID_KEY.into()]
        }
    );
    let change = b.unset();
    assert_eq!(change.kept_own, vec![D3DMETAL_ID_KEY]);
    assert_eq!(change.removed, vec![D3DMETAL_NAME_KEY]);
    assert_eq!(b.conf(), own);
}

#[test]
fn a_bottle_with_no_card_whole_is_judged_against_the_default_card_on_a_tie() {
    // The RTX 4090's device id and the RTX 5090's name: two settings
    // each, so the default card, the 4090, is the one judged against.
    let mixed = D3DMETAL_CONF.replace(
        "\"D3DM_ENABLE_METALFX\" = \"1\"\n",
        "\"D3DM_ENABLE_METALFX\" = \"1\"\n\"D3DM_DEVICE_ID\" = \"0x2684\"\n\
         \"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 5090\"\n",
    );
    let b = B::new(&mixed);
    let bottle = b.bottle();
    assert_eq!(bottle.card, None);
    assert_eq!(
        bottle.identity,
        BottleIdentity::OwnValues {
            keys: vec![D3DMETAL_NAME_KEY.into()]
        }
    );
}

#[test]
fn crlf_endings_survive_set_and_unset() {
    let crlf = D3DMETAL_CONF.replace('\n', "\r\n");
    let b = B::new(&crlf);
    b.set();
    assert!(b.conf().contains("\"D3DM_DEVICE_ID\" = \"0x2B85\"\r\n"));
    assert!(
        b.conf()
            .contains("\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 5090\"\r\n")
    );
    b.unset();
    assert_eq!(b.conf(), crlf);
}

#[test]
fn dxmt_bottle_gets_one_line_with_escaped_quotes() {
    let b = B::new(&dxmt_conf());
    assert_eq!(b.bottle().backend, Backend::Dxmt);
    assert!(b.bottle().nvidia_extension);
    let change = b.set();
    assert_eq!(change.added, vec![DXMT_ID_OPTION, DXMT_NAME_OPTION]);
    let conf = b.conf();
    assert_eq!(conf.lines().count(), dxmt_conf().lines().count() + 1);
    assert!(conf.contains(
        "\"DXMT_CONFIG\" = \"dxgi.customDeviceId=2B85;dxgi.customDeviceDesc=\\\"NVIDIA GeForce RTX 5090\\\"\"\n"
    ));
    assert!(!conf.contains("D3DM_DEVICE"));
    assert_eq!(b.bottle().identity, BottleIdentity::Set);
    let before = b.conf();
    assert_eq!(
        b.set(),
        BottleChange::default(),
        "our values are not the bottle's own"
    );
    assert_eq!(b.conf(), before);
    b.unset();
    assert_eq!(b.conf(), dxmt_conf());
}

#[test]
fn dxmt_options_of_the_bottle_stay_and_ours_are_appended() {
    let own = dxmt_conf().replace(
        "[EnvironmentVariables]\n",
        "[EnvironmentVariables]\n\"DXMT_CONFIG\" = \"d3d11.preferredMaxFrameRate=60\"\n",
    );
    let b = B::new(&own);
    b.set();
    assert!(b.conf().contains(
        "\"DXMT_CONFIG\" = \"d3d11.preferredMaxFrameRate=60;dxgi.customDeviceId=2B85;dxgi.customDeviceDesc=\\\"NVIDIA GeForce RTX 5090\\\"\"\n"
    ));
    assert_eq!(b.conf().matches("\"DXMT_CONFIG\"").count(), 1);
    b.unset();
    assert_eq!(b.conf(), own);
}

#[test]
fn dxmt_own_device_id_is_kept() {
    let own = dxmt_conf().replace(
        "[EnvironmentVariables]\n",
        "[EnvironmentVariables]\n\"DXMT_CONFIG\" = \"dxgi.customDeviceId=1234\"\n",
    );
    let b = B::new(&own);
    let change = b.set();
    assert_eq!(change.kept_own, vec![DXMT_ID_OPTION]);
    assert!(b.conf().contains(
        "\"DXMT_CONFIG\" = \"dxgi.customDeviceId=1234;dxgi.customDeviceDesc=\\\"NVIDIA GeForce RTX 5090\\\"\"\n"
    ));
    b.unset();
    assert_eq!(b.conf(), own);
}

#[test]
fn dxmt_without_the_nvidia_extension_is_left_alone() {
    let conf = dxmt_conf().replace("\"DXMT_ENABLE_NVEXT\" = \"1\"\n", "");
    let b = B::new(&conf);
    assert!(matches!(
        b.bottle().identity,
        BottleIdentity::NotApplicable { .. }
    ));
    let change = b.set();
    assert!(!change.changed);
    assert!(change.skipped.unwrap().contains("NVIDIA extension"));
    assert_eq!(b.conf(), conf);
}

#[test]
fn other_backend_is_left_alone() {
    let conf = D3DMETAL_CONF.replace("\"d3dmetal\"", "\"dxvk\"");
    let b = B::new(&conf);
    assert_eq!(b.bottle().backend, Backend::Other("dxvk".into()));
    let change = b.set();
    assert_eq!(
        change.skipped.as_deref(),
        Some("DXVK has no GPU identity setting")
    );
    assert_eq!(b.conf(), conf);
}

#[test]
fn missing_backend_is_reported() {
    let conf = D3DMETAL_CONF.replace("\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n", "");
    let b = B::new(&conf);
    assert_eq!(b.bottle().backend, Backend::Unset);
    assert_eq!(
        b.set().skipped.as_deref(),
        Some("the bottle sets no graphics backend")
    );
}

#[test]
fn missing_section_is_reported_and_untouched() {
    let conf = D3DMETAL_CONF.replace("[EnvironmentVariables]\n", "");
    let b = B::new(&conf);
    assert!(matches!(
        b.bottle().identity,
        BottleIdentity::NotApplicable { .. }
    ));
    assert!(
        b.set()
            .skipped
            .unwrap()
            .contains("no [EnvironmentVariables] section")
    );
    assert_eq!(b.conf(), conf);
}

/// Every backend a bottle may be on, by the key it writes: the two that take
/// the identity, two CrossOver knows besides, one it does not, and `None`
/// for CrossOver's Auto, which writes no key.
const BACKENDS: [Option<&str>; 6] = [
    Some("d3dmetal"),
    Some("dxmt"),
    Some("dxvk"),
    Some("wined3d"),
    Some("made-up"),
    None,
];

/// The line that puts a bottle on `backend`.
fn backend_line(backend: Option<&str>) -> String {
    backend
        .map(|key| format!("\"{BACKEND_KEY}\" = \"{key}\"\n"))
        .unwrap_or_default()
}

/// A bottle's settings with `backend`, then `lines` of its environment.
fn on_backend(backend: Option<&str>, lines: &str) -> String {
    let backend = backend_line(backend);
    format!("{BOTTLE_SECTION}\n\n{ENV_SECTION}\n{backend}{lines}\n[ManagedUpdatePolicy]\n")
}

/// DXMT's NVIDIA extension on, without which set gives a DXMT bottle no
/// card.
const EXTENSION_ON: &str = "\"DXMT_ENABLE_NVEXT\" = \"1\"\n";

/// The user's own device id for either backend.
const OWN_IDS: &str =
    "\"D3DM_DEVICE_ID\" = \"0x1234\"\n\"DXMT_CONFIG\" = \"dxgi.customDeviceId=1234\"\n";

/// A bottle may be on another backend by the time it is restored than when
/// it was given the card: what set wrote goes all the same, whichever card
/// it was, and nothing else does.
#[test]
fn unset_takes_out_what_set_wrote_whichever_backend_the_bottle_uses_now() {
    let every_card_then_auto = Card::ALL.map(|card| (card, None));
    let a_card_then_every_backend = BACKENDS.map(|now| (Card::Rtx4080, now));
    for (then, keys) in [
        ("d3dmetal", [D3DMETAL_ID_KEY, D3DMETAL_NAME_KEY]),
        ("dxmt", [DXMT_ID_OPTION, DXMT_NAME_OPTION]),
    ] {
        for (card, now) in every_card_then_auto
            .into_iter()
            .chain(a_card_then_every_backend)
        {
            let case = format!("{card:?} for {then}, then {now:?}");
            let b = B::new(&on_backend(Some(then), EXTENSION_ON));
            set(&b.bottle(), &FAMILY[card.index()], &FAMILY).unwrap();
            let moved = b
                .conf()
                .replace(&backend_line(Some(then)), &backend_line(now));
            fs::write(b.dir.path().join(CONFIG_FILE), moved).unwrap();
            let change = b.unset();
            assert_eq!(change.skipped, None, "{case}");
            assert_eq!(change.removed, keys, "{case}");
            assert_eq!(b.conf(), on_backend(now, EXTENSION_ON), "{case}");
        }
    }
}

/// Half a card for each backend beside the user's own values: the halves
/// go, of whichever card, and the user's own stay, said as kept.
#[test]
fn unset_leaves_the_user_s_own_values_beside_what_set_wrote_for_either_backend() {
    let own_id = "\"D3DM_DEVICE_ID\" = \"0x1234\"\n";
    let our_name = "\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 4080\"\n";
    let own_options =
        "d3d11.preferredMaxFrameRate=60;dxgi.customDeviceDesc=\\\"A card of my own\\\"";
    let options = |value: &str| format!("\"{DXMT_CONFIG_KEY}\" = \"{value}\"\n");
    let halves = options(&format!("dxgi.customDeviceId=2B85;{own_options}"));
    for backend in BACKENDS {
        let b = B::new(&on_backend(backend, &format!("{own_id}{our_name}{halves}")));
        assert_eq!(
            b.unset(),
            BottleChange {
                changed: true,
                removed: vec![D3DMETAL_NAME_KEY.into(), DXMT_ID_OPTION.into()],
                kept_own: vec![D3DMETAL_ID_KEY.into(), DXMT_NAME_OPTION.into()],
                ..BottleChange::default()
            },
            "{backend:?}"
        );
        let left = format!("{own_id}{}", options(own_options));
        assert_eq!(b.conf(), on_backend(backend, &left), "{backend:?}");
    }
}

/// Nothing to take out is nothing to do, not a bottle left alone: no card
/// ever written, the user's own values, or no environment section at all.
#[test]
fn unset_has_nothing_to_do_where_nothing_set_wrote_stands() {
    let no_section = D3DMETAL_CONF.replace("[EnvironmentVariables]\n", "");
    let mut cases = vec![(no_section, vec![])];
    for backend in BACKENDS {
        cases.push((on_backend(backend, ""), vec![]));
        cases.push((
            on_backend(backend, OWN_IDS),
            vec![D3DMETAL_ID_KEY.to_owned(), DXMT_ID_OPTION.to_owned()],
        ));
    }
    for (conf, kept_own) in cases {
        let b = B::new(&conf);
        let nothing = BottleChange {
            kept_own,
            ..BottleChange::default()
        };
        assert_eq!(b.unset(), nothing, "{conf}");
        assert_eq!(b.conf(), conf);
    }
}

/// A Restore names a bottle on another backend by what the bottle says, so
/// it says it of every card, whole or in part, and of nothing else.
#[test]
fn a_bottle_says_whether_unset_has_something_to_take_out() {
    let d3dmetal = "\"D3DM_DEVICE_ID\" = \"0x2684\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 4090\"\n";
    let dxmt = "\"DXMT_CONFIG\" = \"dxgi.customDeviceId=2704;dxgi.customDeviceDesc=\\\"NVIDIA GeForce RTX 4080\\\"\"\n";
    let name_beside_own_id = "\"D3DM_DEVICE_ID\" = \"0x1234\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 5090\"\n";
    let id_beside_own_option =
        "\"DXMT_CONFIG\" = \"d3d11.preferredMaxFrameRate=60;dxgi.customDeviceId=2786\"\n";
    for (lines, says) in [
        ("", false),
        (OWN_IDS, false),
        (d3dmetal, true),
        (dxmt, true),
        (name_beside_own_id, true),
        (id_beside_own_option, true),
    ] {
        for backend in BACKENDS {
            let b = B::new(&on_backend(backend, lines));
            assert_eq!(b.bottle().identity_restorable, says, "{backend:?}: {lines}");
            assert_eq!(b.unset().changed, says, "{backend:?}: {lines}");
            assert!(!b.bottle().identity_restorable, "{backend:?}: {lines}");
        }
    }
    let no_section = D3DMETAL_CONF.replace("[EnvironmentVariables]\n", "");
    assert!(!B::new(&no_section).bottle().identity_restorable);
}

/// On Auto, CrossOver may still run a game with D3DMetal, which reads what
/// an earlier set wrote, so another card's set leaves it. On D3DMetal, it
/// writes D3DMetal's settings alone.
#[test]
fn set_leaves_what_it_wrote_for_a_backend_the_bottle_does_not_use_now() {
    let d3dmetal = "\"D3DM_DEVICE_ID\" = \"0x2684\"\n";
    let dxmt = "\"DXMT_CONFIG\" = \"dxgi.customDeviceId=2684\"\n";
    for backend in [Some("dxvk"), Some("wined3d"), Some("made-up"), None] {
        let conf = on_backend(backend, &format!("{d3dmetal}{dxmt}"));
        let b = B::new(&conf);
        assert!(b.set().skipped.is_some(), "{backend:?}");
        assert_eq!(b.conf(), conf, "{backend:?}");
    }
    let b = B::new(&on_backend(Some("d3dmetal"), dxmt));
    assert_eq!(b.set().removed, Vec::<String>::new());
    assert!(b.conf().contains(dxmt), "{}", b.conf());
}

#[test]
fn folder_without_cxbottle_conf_is_not_a_bottle() {
    let dir = tempdir();
    assert!(matches!(
        inspect(dir.path(), &FAMILY),
        Err(Error::NotBottle { .. })
    ));
}

#[test]
fn escaped_quotes_and_backslashes_round_trip() {
    let line = r#""NAME" = "a \"quoted\" \\ value""#;
    let (name, value) = env_entry(line).unwrap();
    assert_eq!(name, "NAME");
    assert_eq!(value, r#"a "quoted" \ value"#);
    assert_eq!(
        format!("\"{}\" = \"{}\"", escape(&name), escape(&value)),
        line
    );
}

#[test]
fn commented_lines_are_not_entries() {
    assert_eq!(env_entry(r#";;"PROMPT" = "$p$g""#), None);
}

#[test]
fn find_lists_bottles_by_name() {
    let root = tempdir();
    for name in ["DXMT", "D3DMetal"] {
        fs::create_dir_all(root.path().join(name)).unwrap();
        fs::write(root.path().join(name).join(CONFIG_FILE), D3DMETAL_CONF).unwrap();
    }
    fs::create_dir_all(root.path().join("not a bottle")).unwrap();
    let names: Vec<_> = find(root.path(), &FAMILY)
        .unwrap()
        .into_iter()
        .map(|b| b.name)
        .collect();
    assert_eq!(names, vec!["D3DMetal", "DXMT"]);
    assert!(
        find(&root.path().join("missing"), &FAMILY)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_bottle_folder_that_cannot_be_read_is_an_error() {
    let root = tempdir();
    let file = root.path().join("Bottles");
    fs::write(&file, b"not a folder").unwrap();
    assert!(matches!(find(&file, &FAMILY), Err(Error::Io { .. })));
}

/// A bottle folder holding a readable D3DMetal bottle, "Games", and one
/// named "Broken" whose cxbottle.conf `make` puts at the path it is given.
fn bottles_with_a_broken_one(make: impl FnOnce(&Path)) -> (TempDir, PathBuf) {
    let root = tempdir();
    for name in ["Games", "Broken"] {
        fs::create_dir_all(root.path().join(name)).unwrap();
    }
    fs::write(root.path().join("Games").join(CONFIG_FILE), D3DMETAL_CONF).unwrap();
    let conf = root.path().join("Broken").join(CONFIG_FILE);
    make(&conf);
    (root, conf)
}

/// The bottles `find` lists, after checking that "Broken" is listed by its
/// folder name, with only its reason known, and "Games" as usual.
fn broken_reason(root: &Path) -> String {
    let bottles = find(root, &FAMILY).unwrap();
    let names: Vec<_> = bottles.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, vec!["Broken", "Games"]);
    let (broken, games) = (&bottles[0], &bottles[1]);
    assert_eq!(games.unreadable, None);
    assert_eq!(games.backend, Backend::D3DMetal);
    let reason = broken.unreadable.clone().expect("Broken is unreadable");
    assert_eq!(broken.dir, root.join("Broken"));
    assert_eq!(broken.backend, Backend::Unset);
    assert!(!broken.nvidia_extension);
    assert!(!broken.identity_restorable);
    assert_eq!(
        broken.identity,
        BottleIdentity::NotApplicable {
            reason: reason.clone()
        }
    );
    reason
}

#[test]
fn a_bottle_whose_settings_are_not_utf8_is_listed_with_the_reason() {
    let (root, conf) = bottles_with_a_broken_one(|conf| {
        fs::write(conf, b"\"CX_GRAPHICS_BACKEND\" = \"d3d\xffmetal\"\n").unwrap();
    });
    let reason = broken_reason(root.path());
    assert!(reason.contains(&conf.display().to_string()), "{reason}");
    assert!(reason.contains("not UTF-8"), "{reason}");
    assert!(!reason.contains("CX_GRAPHICS_BACKEND"), "{reason}");
}

#[test]
fn a_bottle_whose_settings_are_a_folder_is_listed_with_the_reason() {
    let (root, conf) = bottles_with_a_broken_one(|conf| fs::create_dir(conf).unwrap());
    let reason = broken_reason(root.path());
    let error = fs::read(&conf).unwrap_err().to_string();
    assert!(reason.contains(&conf.display().to_string()), "{reason}");
    assert!(reason.contains(&error), "{reason}");
}

#[test]
fn a_bottle_whose_settings_are_a_folder_is_not_called_one_without_them() {
    let (root, conf) = bottles_with_a_broken_one(|conf| fs::create_dir(conf).unwrap());
    match inspect(&root.path().join("Broken"), &FAMILY) {
        Err(Error::Io { path, .. }) => assert_eq!(path, conf),
        other => panic!("expected an error reading {}: {other:?}", conf.display()),
    }
}

/// What CrossOver's `bin/wine` does: an Arm bottle is one whose
/// `[Bottle]` section says `"WineArch" = "arm64"`; any other value, or
/// none, runs Intel Wine.
#[test]
fn a_bottle_s_processor_is_read_as_crossover_reads_it() {
    let arm = r#""WineArch" = "arm64""#;
    for (conf, arch) in [
        (D3DMETAL_CONF.to_owned(), Arch::Intel),
        (
            D3DMETAL_CONF.replace(r#""WineArch" = "win64""#, arm),
            Arch::Arm,
        ),
        (
            D3DMETAL_CONF.replace(r#""WineArch" = "win64""#, ""),
            Arch::Intel,
        ),
        (
            D3DMETAL_CONF.replace(r#""WineArch" = "win64""#, r#""WineArch" = "win32""#),
            Arch::Intel,
        ),
        // Only the [Bottle] section counts, and only an uncommented line.
        (
            D3DMETAL_CONF
                .replace(r#""WineArch" = "win64""#, "")
                .replace(r#""Enabled" = "1""#, &format!("\"Enabled\" = \"1\"\n{arm}")),
            Arch::Intel,
        ),
        (
            D3DMETAL_CONF.replace(r#""WineArch" = "win64""#, &format!(";;{arm}")),
            Arch::Intel,
        ),
        // An Arm bottle without an environment section is still Arm.
        (format!("[Bottle]\n{arm}\n"), Arch::Arm),
    ] {
        let b = B::new(&conf);
        assert_eq!(b.bottle().arch, arch, "{conf}");
        assert_eq!(gpu_settings(b.dir.path()).unwrap().arch, arch, "{conf}");
    }
}

/// The backends CrossOver knows read by their names; any other by the key
/// as written.
#[test]
fn a_backend_reads_by_its_name_and_an_unknown_one_by_its_key() {
    for (key, title) in [
        ("d3dmetal", "D3DMetal"),
        ("dxmt", "DXMT"),
        ("dxvk", "DXVK"),
        ("wined3d", "WineD3D"),
        ("vkd3d-made-up", "vkd3d-made-up"),
    ] {
        assert_eq!(Backend::from_name(key).title(), title);
    }
    assert_eq!(Backend::Unset.title(), "No backend set");
}

/// A D3DMetal bottle that sets `line` itself.
fn bottle_setting(line: &str) -> Bottle {
    B::new(&D3DMETAL_CONF.replace(ENV_SECTION, &format!("{ENV_SECTION}\n{line}"))).bottle()
}

/// The library makes frames for "1" alone, and leaves them unpaced for
/// "uncapped" alone, so a bottle's own value says one or the other.
#[test]
fn a_bottle_s_own_frame_generation_is_read_as_the_library_takes_it() {
    let own = |line: &str| {
        let bottle = bottle_setting(line);
        (bottle.own_frame_generation, bottle.own_frame_pacing)
    };
    assert_eq!(own(""), (None, None));
    assert_eq!(own(r#""CUVEE_MFG" = "1""#), (Some(true), None));
    assert_eq!(own(r#""CUVEE_MFG" = "0""#), (Some(false), None));
    assert_eq!(own(r#""CUVEE_MFG" = "on""#), (Some(false), None));
    assert_eq!(own(r#""CUVEE_MFG" = """#), (Some(false), None));
    assert_eq!(own(r#";;"CUVEE_MFG" = "1""#), (None, None));
    assert_eq!(
        own(r#""CUVEE_MFG_PACING" = "uncapped""#),
        (None, Some(false))
    );
    assert_eq!(own(r#""CUVEE_MFG_PACING" = "paced""#), (None, Some(true)));
    assert_eq!(own(r#""CUVEE_MFG_PACING" = "fast""#), (None, Some(true)));
}

/// Only D3DMetal opens the library that reads them.
#[test]
fn another_backend_s_bottle_has_no_frame_generation_of_its_own() {
    let conf = dxmt_conf().replace(
        ENV_SECTION,
        &format!("{ENV_SECTION}\n\"CUVEE_MFG\" = \"1\"\n\"CUVEE_MFG_PACING\" = \"uncapped\""),
    );
    let bottle = B::new(&conf).bottle();
    assert_eq!(bottle.backend, Backend::Dxmt);
    assert_eq!(
        (bottle.own_frame_generation, bottle.own_frame_pacing),
        (None, None)
    );
}
