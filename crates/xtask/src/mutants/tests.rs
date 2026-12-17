use cuvee_core::testing::tempdir;

use super::*;

/// A list that names no mutant.
const EMPTY_LIST: &str = "caught_by_time_re = []\n";

const FAILED: &str = "        FAIL [   0.167s] ( 638/1964) cuvee-core fsx::scan::a_check\n";
const ENDED: &str = "     TIMEOUT [  60.004s] ( 12/1964) cuvee-core library::tests::a_slow_one\n";
const PASSED: &str = "        PASS [   0.010s] ( 1/1964) cuvee-core a::passing_test\n";

/// One mutant of a made-up run: its name, cargo-mutants' summary, and its
/// log, or none when it has no log file.
struct Mutant<'a> {
    name: &'a str,
    summary: &'a str,
    log: Option<&'a str>,
}

fn caught<'a>(name: &'a str, log: &'a str) -> Mutant<'a> {
    Mutant {
        name,
        summary: CAUGHT,
        log: Some(log),
    }
}

/// A made-up repository whose list is `list`, with a `mutants.out` folder
/// holding a baseline and `mutants`.
fn run(list: &str, mutants: &[Mutant<'_>]) -> (tempfile::TempDir, PathBuf) {
    let root = tempdir();
    fs::create_dir(root.path().join(".cargo")).unwrap();
    fs::write(root.path().join(LIST), list).unwrap();
    let folder = root.path().join("mutants.out");
    fill(&folder, mutants);
    (root, folder)
}

/// Makes `folder` as a run of `mutants` leaves it, after a baseline.
fn fill(folder: &Path, mutants: &[Mutant<'_>]) {
    fs::create_dir_all(folder.join("log")).unwrap();
    let mut outcomes = vec![serde_json::json!({
        "scenario": "Baseline",
        "summary": "Success",
        "log_path": "log/baseline.log",
    })];
    for (i, mutant) in mutants.iter().enumerate() {
        let log_path = format!("log/mutant_{i}.log");
        if let Some(log) = mutant.log {
            fs::write(folder.join(&log_path), log).unwrap();
        }
        outcomes.push(serde_json::json!({
            "scenario": {"Mutant": {"name": mutant.name, "package": "cuvee-core"}},
            "summary": mutant.summary,
            "log_path": log_path,
        }));
    }
    let json = serde_json::json!({"total_mutants": mutants.len(), "outcomes": outcomes});
    fs::write(folder.join(OUTCOMES), json.to_string()).unwrap();
}

fn checked(list: &str, mutants: &[Mutant<'_>]) -> Result<String, String> {
    let (root, folder) = run(list, mutants);
    check(root.path(), &folder, None)
}

#[test]
fn a_mutant_a_test_failed_for_passes() {
    let log = format!("{PASSED}{FAILED}");
    let message = checked(EMPTY_LIST, &[caught("a.rs:1:1: replace f with g", &log)]).unwrap();
    assert!(
        message.starts_with("1 caught mutant in ") && message.ends_with(": 1 failed a test."),
        "{message}"
    );
}

#[test]
fn a_mutant_only_a_time_limit_caught_fails_naming_it_and_the_test() {
    let log = format!("{PASSED}{ENDED}");
    let message = checked(
        EMPTY_LIST,
        &[
            caught("a.rs:1:1: replace f with g", FAILED),
            caught("b.rs:2:2: replace h with i", &log),
        ],
    )
    .unwrap_err();
    assert!(
        message.starts_with("2 caught mutants in ")
            && message.contains(": 1 failed a test, 1 failed no test:\n"),
        "{message}"
    );
    assert!(
        message.contains("\nb.rs:2:2: replace h with i\n    only ended for its time: cuvee-core library::tests::a_slow_one\n"),
        "{message}"
    );
    assert!(!message.contains("a.rs"), "{message}");
    assert!(message.contains("slow list"), "{message}");
    assert!(!message.contains("Read the log"), "{message}");
}

#[test]
fn a_failed_test_beside_one_ended_for_time_passes() {
    let log = format!("{ENDED}{FAILED}");
    let message = checked(EMPTY_LIST, &[caught("a.rs:1:1: replace f with g", &log)]).unwrap();
    assert!(
        message.starts_with("1 caught mutant in ") && message.ends_with(": 1 failed a test."),
        "{message}"
    );
}

#[test]
fn a_mutant_whose_log_shows_no_result_fails_naming_its_log() {
    let log = format!("{PASSED}error: a test binary could not list its tests\n");
    let message = checked(EMPTY_LIST, &[caught("a.rs:1:1: replace f with g", &log)]).unwrap_err();
    assert!(
        message.contains("\na.rs:1:1: replace f with g\n    no test result in "),
        "{message}"
    );
    assert!(message.contains("mutant_0.log"), "{message}");
    assert!(message.ends_with("Read the log."), "{message}");
    assert!(!message.contains("slow list"), "{message}");
}

#[test]
fn a_listed_mutant_caught_by_time_passes_and_is_counted() {
    let list = "caught_by_time_re = [\n  # Waits forever.\n  'replace h with i$',\n]\n";
    let message = checked(
        list,
        &[
            caught("a.rs:1:1: replace f with g", FAILED),
            caught("b.rs:2:2: replace h with i", ENDED),
        ],
    )
    .unwrap();
    assert!(message.starts_with("2 caught mutants in "), "{message}");
    assert!(
        message.ends_with(&format!(
            ": 1 failed a test, 1 listed in {LIST} caught by time."
        )),
        "{message}"
    );
}

#[test]
fn a_listed_mutant_whose_log_shows_no_result_still_fails() {
    let list = "caught_by_time_re = ['replace f with g']\n";
    let message = checked(list, &[caught("a.rs:1:1: replace f with g", PASSED)]).unwrap_err();
    assert!(message.contains("no test result in "), "{message}");
}

#[test]
fn a_mutant_the_list_does_not_match_is_not_excused() {
    let list = "caught_by_time_re = ['replace f with z']\n";
    let message = checked(list, &[caught("a.rs:1:1: replace f with g", ENDED)]).unwrap_err();
    assert!(message.contains("only ended for its time"), "{message}");
}

#[test]
fn only_caught_mutants_are_read() {
    // Their logs do not exist: reading one would fail.
    let others = ["MissedMutant", "Unviable", "Timeout", "Success"].map(|summary| Mutant {
        name: "a.rs:1:1: replace f with g",
        summary,
        log: None,
    });
    let message = checked(EMPTY_LIST, &others).unwrap();
    assert!(
        message.starts_with("0 caught mutants in ") && message.ends_with(": 0 failed a test."),
        "{message}"
    );
}

#[test]
fn a_caught_mutant_without_its_log_is_an_error() {
    let mutant = Mutant {
        name: "a.rs:1:1: replace f with g",
        summary: CAUGHT,
        log: None,
    };
    let message = checked(EMPTY_LIST, &[mutant]).unwrap_err();
    assert!(
        message.contains("mutant_0.log could not be read"),
        "{message}"
    );
}

#[test]
fn outcomes_that_are_not_cargo_mutants_are_refused() {
    let (root, folder) = run(EMPTY_LIST, &[]);
    fs::write(folder.join(OUTCOMES), "{").unwrap();
    let message = check(root.path(), &folder, None).unwrap_err();
    assert!(message.contains("is not JSON"), "{message}");
    fs::write(folder.join(OUTCOMES), "{}").unwrap();
    let message = check(root.path(), &folder, None).unwrap_err();
    assert!(message.contains("has no outcomes"), "{message}");
    fs::write(
        folder.join(OUTCOMES),
        r#"{"outcomes":[{"scenario":{"Mutant":{}},"summary":"CaughtMutant"}]}"#,
    )
    .unwrap();
    let message = check(root.path(), &folder, None).unwrap_err();
    assert!(
        message.contains("a caught mutant without a name or log"),
        "{message}"
    );
}

/// A run as cargo-mutants starts one that tests mutants: the folder it
/// finds becomes `mutants.out.old`, and a new one is made.
fn start_run(folder: &Path) {
    fs::rename(folder, folder.with_extension("out.old")).unwrap();
    fs::create_dir(folder).unwrap();
}

#[test]
fn a_folder_left_as_it_was_has_nothing_to_check() {
    // As after `--list`, or a run stopped before it moved the folder: the
    // outcomes are a past run's, here one that would fail.
    let (root, folder) = run(EMPTY_LIST, &[caught("a.rs:1:1: replace f with g", ENDED)]);
    let before = mark(&folder).unwrap();
    let message = check(root.path(), &folder, Some(&before)).unwrap();
    assert!(
        message.starts_with("cargo-mutants tested no mutant, so there is nothing to check: "),
        "{message}"
    );
    assert!(
        message.ends_with("mutants.out is the one from before this run."),
        "{message}"
    );
}

#[test]
fn a_new_folder_is_checked() {
    let (root, folder) = run(EMPTY_LIST, &[caught("a.rs:1:1: replace f with g", FAILED)]);
    let before = mark(&folder).unwrap();
    start_run(&folder);
    fill(&folder, &[caught("b.rs:2:2: replace h with i", ENDED)]);
    let message = check(root.path(), &folder, Some(&before)).unwrap_err();
    assert!(
        message.contains("\nb.rs:2:2: replace h with i\n    only ended for its time"),
        "{message}"
    );
}

#[test]
fn a_stopped_run_s_outcomes_so_far_are_checked() {
    // cargo-mutants writes the outcomes after each mutant, so a run stopped
    // halfway leaves those it finished.
    let (root, folder) = run(EMPTY_LIST, &[]);
    let before = mark(&folder).unwrap();
    start_run(&folder);
    fill(&folder, &[caught("a.rs:1:1: replace f with g", ENDED)]);
    let message = check(root.path(), &folder, Some(&before)).unwrap_err();
    assert!(message.contains("only ended for its time"), "{message}");
}

#[test]
fn a_new_folder_without_outcomes_has_nothing_to_check() {
    // As after `--iterate` with nothing left to test, or a run stopped
    // before its baseline ended.
    let (root, folder) = run(EMPTY_LIST, &[caught("a.rs:1:1: replace f with g", ENDED)]);
    let before = mark(&folder).unwrap();
    start_run(&folder);
    let message = check(root.path(), &folder, Some(&before)).unwrap();
    assert!(
        message.ends_with("mutants.out has no outcomes.json."),
        "{message}"
    );
}

#[test]
fn a_first_run_s_folder_is_checked() {
    let (root, folder) = run(EMPTY_LIST, &[caught("a.rs:1:1: replace f with g", ENDED)]);
    let message = check(root.path(), &folder, Some(NO_FOLDER)).unwrap_err();
    assert!(message.contains("only ended for its time"), "{message}");
}

#[test]
fn no_folder_after_the_run_has_nothing_to_check() {
    let (root, folder) = run(EMPTY_LIST, &[]);
    assert_eq!(mark(&root.path().join("none")).unwrap(), NO_FOLDER);
    fs::remove_dir_all(&folder).unwrap();
    let message = check(root.path(), &folder, Some(NO_FOLDER)).unwrap();
    assert!(
        message.ends_with("mutants.out does not exist."),
        "{message}"
    );
}

#[test]
fn a_mark_is_the_folder_s_device_and_inode() {
    let (root, folder) = run(EMPTY_LIST, &[]);
    let one = mark(&folder).unwrap();
    assert!(is_identity(&one), "{one}");
    let other = root.path().join("other");
    fs::create_dir(&other).unwrap();
    assert_ne!(mark(&other).unwrap(), one);
    let message = mark(&root.path().join(LIST).join("mutants.out")).unwrap_err();
    assert!(message.contains("could not be read"), "{message}");
}

#[test]
fn what_mark_does_not_print_is_refused() {
    let (root, folder) = run(EMPTY_LIST, &[]);
    for since in ["", "1", "1:", ":2", "a:2", "1:b", "1:2:3", "nothing"] {
        let message = check(root.path(), &folder, Some(since)).unwrap_err();
        assert_eq!(
            message,
            format!("`{since}` is not what `xtask mutants mark` prints")
        );
    }
}

#[test]
fn missing_outcomes_without_a_mark_are_an_error() {
    let (root, folder) = run(EMPTY_LIST, &[]);
    fs::remove_file(folder.join(OUTCOMES)).unwrap();
    let message = check(root.path(), &folder, None).unwrap_err();
    assert!(
        message.contains("outcomes.json could not be read"),
        "{message}"
    );
}

#[test]
fn a_list_that_is_not_as_written_is_refused_saying_why() {
    for (list, why) in [
        ("caught_by_time_re = [\n", "is not TOML"),
        (
            "caught_by_time_re = []\nexclude_re = []\n",
            "has `exclude_re`; it holds only `caught_by_time_re`",
        ),
        ("", "has no `caught_by_time_re`"),
        (
            "caught_by_time_re = 'a'\n",
            "`caught_by_time_re` is not an array",
        ),
        ("caught_by_time_re = [1]\n", "`1` is not a string"),
        ("caught_by_time_re = ['(']\n", "`(` is no regex"),
    ] {
        let message = checked(list, &[]).unwrap_err();
        assert!(message.contains(why), "{list:?}: {message}");
    }
    let (root, folder) = run(EMPTY_LIST, &[]);
    fs::remove_file(root.path().join(LIST)).unwrap();
    let message = check(root.path(), &folder, None).unwrap_err();
    assert!(
        message.contains("caught-by-time.toml could not be read"),
        "{message}"
    );
}

#[test]
fn the_repository_s_list_is_read() {
    listed(&crate::root().join(LIST)).unwrap();
}

#[test]
fn nextest_s_result_lines_are_read_whatever_their_colour_or_try() {
    let log = [
        "\x1b[1;31m        FAIL\x1b[0m [   0.1s] (1/9) \x1b[35mcuvee-core\x1b[0m \x1b[36ma::red\x1b[0m",
        "  TRY 2 FAIL [   0.1s] (2/9) cuvee-core a::retried",
        "     SIGSEGV [   0.1s] (3/9) cuvee-core a::crashed",
        "   LEAK-FAIL [   0.1s] (4/9) cuvee-core a::leaked",
        "       ABORT [   0.1s] (5/9) cuvee-core a::aborted",
        "        FAIL [   0.1s] cuvee-core a::uncounted",
        "  TRY 3 TIMEOUT [  60.0s] (6/9) cuvee-core a::slow",
        // None of these is a failed or ended test.
        "        PASS [   0.1s] (7/9) cuvee-core a::passed",
        "        SLOW [> 30.0s] (8/9) cuvee-core a::slowing",
        "       START             (9/9) cuvee-core a::started",
        "        LEAK [   0.1s] (9/9) cuvee-core a::leaky_pass",
        "        FAIL [   0.1s] (9/9) cuvee-core a::with three words",
        "        FAIL [   0.1s] (9/9) cuvee-core",
        "        FAIL with no time",
        "        FAIL [   0.1s (9/9) cuvee-core a::unclosed",
        "        FAIL [   0.1s] (9/9 cuvee-core a::unclosed",
        "FAIL",
        "    thread 'a::red' panicked at src/a.rs:1:1:",
    ]
    .join("\n");
    let tests = |names: &[&str]| names.iter().map(|n| format!("cuvee-core a::{n}")).collect();
    assert_eq!(
        results(&log),
        Results {
            failed: tests(&[
                "red",
                "retried",
                "crashed",
                "leaked",
                "aborted",
                "uncounted"
            ]),
            ended: tests(&["slow"]),
        }
    );
}

#[test]
fn colour_codes_are_taken_out_and_nothing_else() {
    assert_eq!(plain("\x1b[1;31mFAIL\x1b[0m [ 1s]"), "FAIL [ 1s]");
    assert_eq!(plain("no codes [here]"), "no codes [here]");
    assert_eq!(plain("cut \x1b[1;3"), "cut ");
}
