//! The launcher block: its Perl run against a made-up bottle, parent and
//! `open`, and the engine adding and taking it out on made-up launchers in
//! temporary folders.

use super::*;
use crate::fsx::fs;
use crate::script::PerlCheck;
use crate::testing::tempdir;
use std::path::Path;
use std::process::Command;

/// A launcher app's `Menu Helper`, as the parent of `bin/wine`.
const HELPER: &str =
    "/Users/someone/Applications/CrossOver/Some Game.app/Contents/MacOS/Menu Helper";
/// The same launcher app's helper in an Arm bottle, where CrossOver names
/// it after the architecture.
const HELPER_ARM64: &str =
    "/Users/someone/Applications/CrossOver/Some Game.app/Contents/MacOS/Menu Helper arm64";
/// The app the block opens again for [`HELPER`] and [`HELPER_ARM64`].
const APP: &str = "/Users/someone/Applications/CrossOver/Some Game.app";

/// Perl's single-quoted form of `text`.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// What the block is run against.
struct Case<'a> {
    alt_loader: bool,
    /// The bottle's variables, in order, with the values `bin/wine` gave
    /// them; `None` for a bottle with no `[EnvironmentVariables]`.
    bottle: Option<Vec<(&'a str, &'a str)>>,
    /// The parent's path and the environment it started with; `None` when
    /// it cannot be read.
    parent: Option<(&'a str, Vec<String>)>,
    /// What the made-up `open` exits with.
    open_status: i32,
}

impl Default for Case<'_> {
    fn default() -> Self {
        Case {
            alt_loader: true,
            bottle: Some(vec![("ROSETTA_ADVERTISE_AVX", "1")]),
            parent: Some((HELPER, vec!["HOME=/Users/someone".into()])),
            open_status: 0,
        }
    }
}

/// How a run of the block ended.
#[derive(Debug, PartialEq, Eq)]
struct Ran {
    /// Whether `bin/wine` went on past the block.
    carried_on: bool,
    /// What `open` was given, when it ran.
    opened: Option<Vec<String>>,
    /// The bottle's variables, as `NAME=value`, in `open`'s own
    /// environment, which it passes on to the app as well, when it ran.
    inherited: Option<Vec<String>>,
}

/// Runs `body` after `perl` set up the names the block reads, with macOS's
/// Perl, under `bin/wine`'s own pragmas; anything Perl warns fails the
/// test. Returns its standard output.
fn perl(dir: &Path, body: &str) -> String {
    let program = dir.join("run.pl");
    fs::write(
        &program,
        format!(
            "use warnings;\nuse strict;\npackage Section; sub get_field_list {{ [ @{{$_[0]{{names}}}} ] }}\n\
             package Config; sub get_section {{ $_[0]{{section}} }}\npackage main;\n{body}"
        ),
    )
    .unwrap();
    let output = Command::new(crate::fsx::PERL)
        .arg(&program)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.is_empty(), "perl said: {stderr}");
    String::from_utf8(output.stdout).unwrap()
}

/// Runs the block as `bin/wine` would, right after the bottle's variables
/// were set.
fn run(case: &Case) -> Ran {
    run_and_read(case).0
}

/// [`run`], and the bottle's variables, as `NAME=value`, that `bin/wine`
/// still holds when it carries on.
fn run_and_read(case: &Case) -> (Ran, Vec<String>) {
    let dir = tempdir();
    let opened = dir.path().join("opened");
    let inherited = dir.path().join("inherited");
    let open = dir.path().join("open");
    let names: String = case
        .bottle
        .iter()
        .flatten()
        .map(|(name, _)| format!("{}, ", quoted(name)))
        .collect();
    // The bottle's variables in the environment of `bin/wine` or `open`.
    let held = format!(
        "join(\"\\0\", map {{ \"$_=$ENV{{$_}}\" }} grep {{ exists $ENV{{$_}} }} ({names}))"
    );
    fs::write(
        &open,
        format!(
            "#!{}\nopen(my $f, '>', {}) or die; print $f join(\"\\0\", @ARGV); close $f;\n\
             open(my $g, '>', {}) or die; print $g {held}; close $g; exit {};\n",
            crate::fsx::PERL,
            quoted(&opened.display().to_string()),
            quoted(&inherited.display().to_string()),
            case.open_status
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let section = match &case.bottle {
        None => "undef".to_owned(),
        Some(vars) => format!(
            "bless {{ names => [{}] }}, 'Section'",
            vars.iter()
                .map(|(name, _)| quoted(name))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    let env: String = case
        .bottle
        .iter()
        .flatten()
        .map(|(name, value)| format!("$ENV{{{}}} = {};\n", quoted(name), quoted(value)))
        .collect();
    let parent = match &case.parent {
        None => "()".to_owned(),
        Some((path, env)) => format!(
            "({}, [{}])",
            quoted(path),
            env.iter().map(|e| quoted(e)).collect::<Vec<_>>().join(", ")
        ),
    };
    let out = perl(
        dir.path(),
        &format!(
            "my $opt_enable_alt_loader = {};\nmy $cxconfig = bless {{ section => {section} }}, 'Config';\n\
             {env}$cuvee::open = {};\n$cuvee::read_process = sub {{ return {parent} }};\n{}\nprint \"carried on\\0\", {held};\n",
            if case.alt_loader { "'macdrv'" } else { "undef" },
            quoted(&open.display().to_string()),
            LAUNCHER_EDIT.lines.join("\n"),
        ),
    );
    let held = |text: &str| -> Vec<String> {
        text.split('\0')
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let (carried_on, after) = match out.split_once('\0') {
        Some(("carried on", after)) => (true, held(after)),
        _ => (false, Vec::new()),
    };
    let ran = Ran {
        carried_on,
        opened: fs::read_to_string(&opened)
            .ok()
            .map(|args| args.split('\0').map(str::to_owned).collect()),
        inherited: fs::read_to_string(&inherited).ok().map(|v| held(&v)),
    };
    (ran, after)
}

/// The run that carries on as shipped, opening nothing.
const AS_SHIPPED: Ran = Ran {
    carried_on: true,
    opened: None,
    inherited: None,
};

fn reopened_with(vars: &[(&str, &str)]) -> Ran {
    let mut args = vec!["-n".to_owned()];
    for (name, value) in vars {
        args.extend(["--env".to_owned(), format!("{name}={value}")]);
    }
    args.extend(["--env".to_owned(), format!("{MARKER}=1"), APP.to_owned()]);
    Ran {
        carried_on: false,
        opened: Some(args),
        inherited: Some(vars.iter().map(|(n, v)| format!("{n}={v}")).collect()),
    }
}

fn skip_without_perl() -> bool {
    let missing = !Path::new(crate::fsx::PERL).exists();
    if missing {
        eprintln!("skipped: {} is not on this Mac", crate::fsx::PERL);
    }
    missing
}

#[test]
fn a_parent_that_lacks_a_variable_is_opened_again_with_every_one() {
    if skip_without_perl() {
        return;
    }
    let bottle = vec![("ROSETTA_ADVERTISE_AVX", "1"), ("WINEDEBUG", "-all")];
    let ran = run(&Case {
        bottle: Some(bottle.clone()),
        parent: Some((HELPER, vec!["WINEDEBUG=-all".into()])),
        ..Case::default()
    });
    assert_eq!(ran, reopened_with(&bottle));
}

#[test]
fn a_launcher_app_of_an_arm_bottle_is_opened_again() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        parent: Some((HELPER_ARM64, vec!["HOME=/Users/someone".into()])),
        ..Case::default()
    });
    assert_eq!(ran, reopened_with(&[("ROSETTA_ADVERTISE_AVX", "1")]));
}

#[test]
fn a_parent_whose_value_differs_is_opened_again() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        parent: Some((HELPER, vec!["ROSETTA_ADVERTISE_AVX=0".into()])),
        ..Case::default()
    });
    assert_eq!(ran, reopened_with(&[("ROSETTA_ADVERTISE_AVX", "1")]));
}

#[test]
fn a_parent_that_started_with_every_variable_carries_on() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        parent: Some((
            HELPER,
            vec![
                "HOME=/Users/someone".into(),
                "ROSETTA_ADVERTISE_AVX=1".into(),
            ],
        )),
        ..Case::default()
    });
    assert_eq!(ran, AS_SHIPPED);
}

#[test]
fn a_parent_opened_again_already_carries_on_whatever_it_lacks() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        parent: Some((HELPER, vec![format!("{MARKER}=1")])),
        ..Case::default()
    });
    assert_eq!(ran, AS_SHIPPED);
}

#[test]
fn a_parent_that_cannot_be_read_carries_on() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        parent: None,
        ..Case::default()
    });
    assert_eq!(ran, AS_SHIPPED);
}

/// A process LaunchServices starts always has some variables, so an empty
/// read is one that failed; taken as lacking everything, the marker too,
/// it would reopen for ever.
#[test]
fn a_parent_whose_environment_reads_empty_carries_on() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        parent: Some((HELPER, vec![])),
        ..Case::default()
    });
    assert_eq!(ran, AS_SHIPPED);
}

#[test]
fn a_parent_that_is_no_launcher_apps_menu_helper_carries_on() {
    if skip_without_perl() {
        return;
    }
    for path in [
        "/Applications/CrossOver.app/Contents/MacOS/CrossOver",
        "/Users/someone/Menu Helper",
        "/Users/someone/Some Game.app/Contents/MacOS/Menu Helper2",
        "/Users/someone/Some Game.app/Contents/MacOS/Menu Helper arm64e",
        "/Users/someone/Some Game.app/Contents/MacOS/Menu Helper x86_64",
        "/Users/someone/Some Game.app/Contents/MacOS/Menu Helperarm64",
    ] {
        let ran = run(&Case {
            parent: Some((path, Vec::new())),
            ..Case::default()
        });
        assert_eq!(ran, AS_SHIPPED, "{path}");
    }
}

#[test]
fn a_bottle_that_sets_no_variable_carries_on() {
    if skip_without_perl() {
        return;
    }
    for bottle in [None, Some(Vec::new())] {
        let ran = run(&Case {
            bottle,
            ..Case::default()
        });
        assert_eq!(ran, AS_SHIPPED);
    }
}

#[test]
fn a_launch_without_the_alt_loader_carries_on() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        alt_loader: false,
        ..Case::default()
    });
    assert_eq!(ran, AS_SHIPPED);
}

#[test]
fn a_reopen_that_fails_carries_on() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        open_status: 1,
        ..Case::default()
    });
    assert_eq!(
        ran,
        Ran {
            carried_on: true,
            ..reopened_with(&[("ROSETTA_ADVERTISE_AVX", "1")])
        }
    );
}

#[test]
fn every_value_is_passed_and_compared_exactly() {
    if skip_without_perl() {
        return;
    }
    let bottle = vec![
        ("SPACED", "two  words"),
        ("EQUALS", "a=b=c"),
        ("TAB", "a\tb"),
        ("NEWLINE", "a\nb"),
        ("QUOTES", "\"q\" 's' \\ $HOME"),
        ("UNICODE", "caf\u{e9}"),
        ("EMPTY", ""),
    ];
    let ran = run(&Case {
        bottle: Some(bottle.clone()),
        ..Case::default()
    });
    assert_eq!(ran, reopened_with(&bottle));
    // The same values in the parent read as the same, so nothing reopens.
    let parent = bottle.iter().map(|(n, v)| format!("{n}={v}")).collect();
    let ran = run(&Case {
        bottle: Some(bottle),
        parent: Some((HELPER, parent)),
        ..Case::default()
    });
    assert_eq!(ran, AS_SHIPPED);
}

/// A bottle with two of the HUD's settings and another of Metal's, beside a
/// setting read at start, the ray tracing fix's (`MPL_`, one letter off) and
/// one whose name holds `MTL_HUD_` past its start.
const METAL_BOTTLE: &[(&str, &str)] = &[
    ("MTL_HUD_ENABLED", "1"),
    ("ROSETTA_ADVERTISE_AVX", "1"),
    ("MPL_ALLOW_ENCODERS_OVERLAP", "1"),
    ("MTL_DEBUG_LAYER", "1"),
    ("MTL_HUD_ELEMENTS", "fps"),
    ("GAME_MTL_HUD_X", "on"),
];

/// What the reopen passes of [`METAL_BOTTLE`]: all but the HUD's.
const PASSED: &[(&str, &str)] = &[
    ("ROSETTA_ADVERTISE_AVX", "1"),
    ("MPL_ALLOW_ENCODERS_OVERLAP", "1"),
    ("MTL_DEBUG_LAYER", "1"),
    ("GAME_MTL_HUD_X", "on"),
];

#[test]
fn the_reopen_holds_back_the_hud_s_variables_and_passes_the_rest() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        bottle: Some(METAL_BOTTLE.to_vec()),
        ..Case::default()
    });
    assert_eq!(ran, reopened_with(PASSED));
}

#[test]
fn a_parent_that_lacks_only_the_hud_s_variables_carries_on() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        bottle: Some(METAL_BOTTLE.to_vec()),
        parent: Some((
            HELPER,
            PASSED
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect(),
        )),
        ..Case::default()
    });
    assert_eq!(ran, AS_SHIPPED);
}

#[test]
fn a_parent_that_lacks_another_of_metal_s_settings_is_opened_again() {
    if skip_without_perl() {
        return;
    }
    let ran = run(&Case {
        bottle: Some(METAL_BOTTLE.to_vec()),
        parent: Some((
            HELPER,
            PASSED
                .iter()
                .filter(|(name, _)| *name != "MTL_DEBUG_LAYER")
                .map(|(name, value)| format!("{name}={value}"))
                .collect(),
        )),
        ..Case::default()
    });
    assert_eq!(ran, reopened_with(PASSED));
}

#[test]
fn a_failed_reopen_leaves_the_hud_s_variables_to_the_game() {
    if skip_without_perl() {
        return;
    }
    let (ran, after) = run_and_read(&Case {
        bottle: Some(METAL_BOTTLE.to_vec()),
        open_status: 1,
        ..Case::default()
    });
    assert_eq!(
        ran,
        Ran {
            carried_on: true,
            ..reopened_with(PASSED)
        }
    );
    let all: Vec<String> = METAL_BOTTLE
        .iter()
        .map(|(n, v)| format!("{n}={v}"))
        .collect();
    assert_eq!(after, all);
}

/// `cuvee::parse_process` on `buffer`, as `path|NAME=value|…`, or
/// `none` when it reads nothing.
fn parsed(buffer: &[u8]) -> String {
    let dir = tempdir();
    let bytes: String = buffer.iter().map(|b| format!("\\x{b:02x}")).collect();
    perl(
        dir.path(),
        &format!(
            "my ($opt_enable_alt_loader, $cxconfig);\n{}\nmy ($path, $env) = cuvee::parse_process(\"{bytes}\");\n\
             print defined $env ? join('|', $path, @$env) : 'none';\n",
            LAUNCHER_EDIT.lines.join("\n")
        ),
    )
}

/// A `KERN_PROCARGS2` buffer: `argc`, the path and its padding, then
/// `strings`, each terminated.
fn procargs(argc: i32, path: &str, strings: &[&str]) -> Vec<u8> {
    let mut buffer = argc.to_ne_bytes().to_vec();
    buffer.extend(path.as_bytes());
    buffer.extend([0; 5]);
    for string in strings {
        buffer.extend(string.as_bytes());
        buffer.push(0);
    }
    buffer
}

#[test]
fn a_process_reads_as_its_path_and_the_environment_after_its_arguments() {
    if skip_without_perl() {
        return;
    }
    let buffer = [
        procargs(2, HELPER, &[HELPER, "-psn_0", "A=1", "B=x y=z", ""]),
        b"left over\0".to_vec(),
    ]
    .concat();
    assert_eq!(parsed(&buffer), format!("{HELPER}|A=1|B=x y=z"));
    // An empty argument is still one of argc's.
    let buffer = procargs(2, HELPER, &[HELPER, "", "A=1"]);
    assert_eq!(parsed(&buffer), format!("{HELPER}|A=1"));
}

#[test]
fn a_buffer_too_short_for_what_it_claims_reads_as_nothing() {
    if skip_without_perl() {
        return;
    }
    assert_eq!(parsed(&[1, 0]), "none");
    assert_eq!(parsed(&procargs(3, HELPER, &[HELPER])), "none");
    assert_eq!(parsed(&procargs(-1, HELPER, &[HELPER])), "none");
    assert_eq!(parsed(&1i32.to_ne_bytes()), "none");
}

/// The environment variable [`a_process_to_read`] is started with.
const READ_ME: &str = "CUVEE_TEST_READ_ME";

/// Not a test of its own: a process [`the_reader_reads_a_running_process`]
/// reads. It is this test binary, which is no Apple platform binary, so
/// macOS lets its own user read the environment it started with.
#[test]
#[ignore = "run by the_reader_reads_a_running_process"]
fn a_process_to_read() {
    std::thread::sleep(std::time::Duration::from_secs(20));
}

#[test]
fn the_reader_reads_a_running_process() {
    if skip_without_perl() {
        return;
    }
    let value = "two words, a=b, a\ttab and caf\u{e9}";
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(&exe)
        .args([
            "--exact",
            "launcher_env::tests::a_process_to_read",
            "--ignored",
        ])
        .env(READ_ME, value)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let dir = tempdir();
    let read = perl(
        dir.path(),
        &format!(
            "my ($opt_enable_alt_loader, $cxconfig);\n{}\nmy ($path, $env) = cuvee::read_process({});\n\
             print defined $env ? join(\"\\0\", $path, grep {{ /^{READ_ME}=/ }} @$env) : 'none';\n",
            LAUNCHER_EDIT.lines.join("\n"),
            child.id()
        ),
    );
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(
        read,
        format!("{}\0{READ_ME}={value}", exe.display()),
        "the reader read {read:?}"
    );
}

// The engine adding and taking out the block.

/// A checker that accepts every script.
struct Accept;

impl Checker for Accept {
    fn check(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

/// A launcher in a temporary folder, with where its original is kept.
struct Setup {
    _dir: tempfile::TempDir,
    files: Files,
}

impl Setup {
    fn new(installed: &str) -> Setup {
        let dir = tempdir();
        let script = Script {
            installed: dir.path().join("app/bin/wine"),
            keep: dir.path().join("keep/bin/wine"),
        };
        fs::create_dir_all(script.installed.parent().unwrap()).unwrap();
        fs::write(&script.installed, installed).unwrap();
        Setup {
            _dir: dir,
            files: Files {
                script,
                kinds: vec![Arch::Intel, Arch::Arm],
            },
        }
    }

    fn installed(&self) -> String {
        fs::read_to_string(&self.files.script.installed).unwrap()
    }

    /// Turns the WINELOADER edit on or off, as its own patch does.
    fn hide(&self, on: bool) -> Outcome {
        script::set(
            &self.files.script,
            script::EDITS,
            script::LAUNCHER_EDIT_INDEX,
            on,
            &Accept,
        )
        .outcome
    }

    fn set(&self, on: bool) -> FileReport {
        let mut report = set(&self.files, on, &Accept);
        report.files.remove(0)
    }
}

fn refusal(report: &FileReport) -> &str {
    match &report.outcome {
        Outcome::Refused { reason } => reason,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// [`testing::LAUNCHER`] with the block, the WINELOADER line, or both.
fn launcher(block: bool, hidden: bool) -> String {
    script::render(
        testing::LAUNCHER.as_bytes(),
        script::EDITS,
        &[
            hidden.then_some(script::Form::Current),
            block.then_some(script::Form::Current),
        ],
    )
    .map(|bytes| String::from_utf8(bytes).unwrap())
    .unwrap()
}

#[test]
fn the_block_goes_right_after_the_bottles_variables_are_set() {
    let text = launcher(true, false);
    let after = format!(
        "{LAUNCHER_ANCHOR}\n{}\n}}\n",
        LAUNCHER_EDIT.lines.join("\n")
    );
    assert!(text.contains(&after), "{text}");
}

#[test]
fn each_patch_turns_on_and_off_leaving_the_other_in_every_order() {
    let setup = Setup::new(testing::LAUNCHER);
    assert_eq!(setup.set(true).outcome, Outcome::Patched);
    assert_eq!(setup.installed(), launcher(true, false));
    assert_eq!(setup.hide(true), Outcome::Patched);
    assert_eq!(setup.installed(), launcher(true, true));
    assert_eq!(setup.set(false).outcome, Outcome::Removed);
    assert_eq!(setup.installed(), launcher(false, true));
    assert_eq!(setup.set(true).outcome, Outcome::Patched);
    assert_eq!(setup.installed(), launcher(true, true));
    assert_eq!(setup.hide(false), Outcome::Removed);
    assert_eq!(setup.installed(), launcher(true, false));
    assert_eq!(setup.set(false).outcome, Outcome::Removed);
    assert_eq!(setup.installed(), testing::LAUNCHER);
    // The other order: hidden first, taken out first.
    assert_eq!(setup.hide(true), Outcome::Patched);
    assert_eq!(setup.set(true).outcome, Outcome::Patched);
    assert_eq!(setup.hide(false), Outcome::Removed);
    assert_eq!(setup.installed(), launcher(true, false));
}

#[test]
fn restoring_both_puts_the_original_back() {
    let setup = Setup::new(testing::LAUNCHER);
    setup.hide(true);
    setup.set(true);
    assert_eq!(setup.installed(), launcher(true, true));
    assert_eq!(setup.set(false).outcome, Outcome::Removed);
    assert_eq!(setup.hide(false), Outcome::Removed);
    assert_eq!(setup.installed(), testing::LAUNCHER);
    assert_eq!(
        fs::read_to_string(&setup.files.script.keep).unwrap(),
        testing::LAUNCHER
    );
}

#[test]
fn status_reads_the_block_alone() {
    let setup = Setup::new(&launcher(false, true));
    assert_eq!(status(&setup.files).files[0].after, FileState::Original);
    let setup = Setup::new(&launcher(true, false));
    assert_eq!(status(&setup.files).files[0].after, FileState::Patched);
}

#[test]
fn a_launcher_without_the_anchor_is_refused_and_its_other_patch_still_works() {
    let without = testing::LAUNCHER.replace(LAUNCHER_ANCHOR, "    set_up();");
    let setup = Setup::new(&without);
    assert!(matches!(
        status(&setup.files).files[0].after,
        FileState::Unrecognised { .. }
    ));
    let report = setup.set(true);
    let reason = refusal(&report);
    assert!(
        reason.contains("the line that sets the bottle's variables was not found"),
        "{reason}"
    );
    assert!(reason.ends_with("nothing was changed."), "{reason}");
    assert_eq!(setup.installed(), without);
    // Taking out a block that cannot be there refuses the same way.
    assert!(refusal(&setup.set(false)).contains("was not found"));
    assert_eq!(setup.hide(true), Outcome::Patched);
}

#[test]
fn a_launcher_the_engine_does_not_know_is_refused() {
    let unknown = format!("{}{}\n", testing::LAUNCHER, LAUNCHER_EDIT.lines[3]);
    let setup = Setup::new(&unknown);
    let reason = refusal(&setup.set(true)).to_owned();
    assert!(
        reason.contains("away from where Cuvee writes it"),
        "{reason}"
    );
    assert_eq!(setup.installed(), unknown);
}

/// [`launcher`] with the block as another version of Cuvee might write
/// it: one of its lines changed.
fn launcher_with_another_versions_block() -> String {
    let changed = "    $cuvee::open //= \"/usr/bin/open -g\"; # Cuvee";
    launcher(true, false).replace(LAUNCHER_EDIT.lines[3], changed)
}

#[test]
fn a_block_another_version_wrote_is_refused_as_that_and_kept() {
    let text = launcher_with_another_versions_block();
    let setup = Setup::new(&text);
    let hide = match setup.hide(true) {
        Outcome::Refused { reason } => reason,
        other => panic!("expected a refusal, got {other:?}"),
    };
    for reason in [
        refusal(&setup.set(true)).to_owned(),
        refusal(&setup.set(false)).to_owned(),
        hide,
    ] {
        assert!(
            reason.contains("another version of Cuvee wrote for the launcher variables")
                && !reason.contains("not supported"),
            "{reason}"
        );
    }
    assert!(matches!(
        status(&setup.files).files[0].after,
        FileState::AnotherVersion { .. }
    ));
    assert_eq!(setup.installed(), text);
}

#[test]
fn a_missing_launcher_is_refused_and_not_created() {
    let setup = Setup::new(testing::LAUNCHER);
    fs::remove_file(&setup.files.script.installed).unwrap();
    let reason = refusal(&setup.set(true)).to_owned();
    assert!(reason.contains("was not found at"), "{reason}");
    assert!(!setup.files.script.installed.exists());
}

#[test]
fn a_kept_file_that_must_not_be_lost_refuses_the_block() {
    let setup = Setup::new(testing::LAUNCHER);
    let other = testing::LAUNCHER.replace("wine", "wine64");
    fs::create_dir_all(setup.files.script.keep.parent().unwrap()).unwrap();
    fs::write(&setup.files.script.keep, &other).unwrap();
    let reason = refusal(&setup.set(true)).to_owned();
    assert!(reason.contains("must not be lost"), "{reason}");
    assert!(reason.ends_with("Nothing was changed."), "{reason}");
    assert_eq!(setup.installed(), testing::LAUNCHER);
    assert_eq!(fs::read_to_string(&setup.files.script.keep).unwrap(), other);
}

#[test]
fn taking_the_block_out_without_this_builds_original_is_refused() {
    let setup = Setup::new(&launcher(true, false));
    let reason = refusal(&setup.set(false)).to_owned();
    assert!(reason.contains("no original of it was kept"), "{reason}");
    assert!(reason.ends_with("Nothing was changed."), "{reason}");
    fs::create_dir_all(setup.files.script.keep.parent().unwrap()).unwrap();
    fs::write(&setup.files.script.keep, "#!/usr/bin/perl\n").unwrap();
    let reason = refusal(&setup.set(false)).to_owned();
    assert!(reason.contains("not this build's original"), "{reason}");
    assert_eq!(setup.installed(), launcher(true, false));
}

#[test]
fn turning_it_to_what_the_launcher_holds_changes_nothing() {
    let setup = Setup::new(testing::LAUNCHER);
    assert_eq!(setup.set(false).outcome, Outcome::Unchanged);
    assert_eq!(setup.installed(), testing::LAUNCHER);
}

/// The launcher with the block compiles with macOS's Perl, as `perl -c`
/// checks every copy before it is put in place.
#[test]
fn the_launcher_with_the_block_compiles() {
    if skip_without_perl() {
        return;
    }
    let dir = tempdir();
    let path = dir.path().join("wine");
    fs::write(&path, launcher(true, true)).unwrap();
    assert_eq!(PerlCheck.check(&path), Ok(()));
}

/// [`testing::LAUNCHER`] as each earlier Cuvee wrote it with the block on,
/// rendered by that version's own code, with the version and the index of
/// its block in [`LAUNCHER_EDIT`]'s `earlier`.
const WRITTEN_EARLIER: &[(&str, usize, &str)] = &[
    ("0.3.0", 0, include_str!("written_by_0_3_0.pl")),
    ("0.4.0", 1, include_str!("written_by_0_4_0.pl")),
];

#[test]
fn each_earlier_block_is_what_its_version_wrote_byte_for_byte() {
    for &(version, index, written) in WRITTEN_EARLIER {
        let rendered = script::render(
            testing::LAUNCHER.as_bytes(),
            script::EDITS,
            &[None, Some(script::Form::Earlier(index))],
        )
        .unwrap();
        assert_eq!(String::from_utf8(rendered).unwrap(), written, "{version}");
    }
}

#[test]
fn a_launcher_holding_an_earlier_block_reads_patched_by_an_earlier_version() {
    for &(version, _, written) in WRITTEN_EARLIER {
        let setup = Setup::new(written);
        let report = status(&setup.files);
        assert_eq!(
            report.files[0].after,
            FileState::PatchedEarlierIdentity,
            "{version}: {report:?}"
        );
    }
}

#[test]
fn turning_it_on_over_an_earlier_block_writes_the_current_one() {
    for &(version, _, written) in WRITTEN_EARLIER {
        let setup = Setup::new(written);
        let report = setup.set(true);
        assert_eq!(report.outcome, Outcome::Patched, "{version}: {report:?}");
        assert_eq!(setup.installed(), launcher(true, false), "{version}");
    }
}

#[test]
fn turning_it_off_over_an_earlier_block_puts_the_original_back() {
    for &(version, _, written) in WRITTEN_EARLIER {
        let setup = Setup::new(written);
        // Without the original, it is refused before the launcher is read
        // for writing, as for the current block.
        let reason = refusal(&setup.set(false)).to_owned();
        assert!(
            reason.contains("no original of it was kept"),
            "{version}: {reason}"
        );
        assert!(
            reason.ends_with("Nothing was changed."),
            "{version}: {reason}"
        );
        fs::create_dir_all(setup.files.script.keep.parent().unwrap()).unwrap();
        fs::write(&setup.files.script.keep, testing::LAUNCHER).unwrap();
        let report = setup.set(false);
        assert_eq!(report.outcome, Outcome::Removed, "{version}: {report:?}");
        assert_eq!(setup.installed(), testing::LAUNCHER, "{version}");
    }
}

#[test]
fn the_block_is_where_its_index_says() {
    assert!(*script::EDITS[script::LAUNCHER_ENV_EDIT_INDEX] == LAUNCHER_EDIT);
}
