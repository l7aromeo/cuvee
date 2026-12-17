//! Checks what a cargo-mutants run counted as caught.
//!
//! cargo-mutants sees only whether the tests' command failed, and nextest
//! fails both when a test fails and when it ends a test for its time. A
//! mutant caught only the second way is not shown to be checked by any
//! test: a slow test may have passed its limit, and since the `mutants`
//! profile stops at the first failure, the test that would have failed may
//! never have run. So every caught mutant's log must show a failed test,
//! unless the mutant is listed as one only a time limit can catch.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// The list of mutants only a time limit can catch, from the repository
/// root.
pub(crate) const LIST: &str = ".cargo/caught-by-time.toml";
/// The list's one key, an array of regexes in the manner of cargo-mutants'
/// own `exclude_re`.
const LIST_KEY: &str = "caught_by_time_re";
/// What cargo-mutants writes into its `mutants.out` folder: every outcome,
/// each with the path of its log relative to that folder.
const OUTCOMES: &str = "outcomes.json";
/// The summary cargo-mutants gives a mutant whose tests failed. Its other
/// summaries need nothing here: missed mutants and its own timeouts already
/// fail the run, and an unviable mutant ran no test.
const CAUGHT: &str = "CaughtMutant";

/// What `mark` prints for a folder that does not exist.
const NO_FOLDER: &str = "none";

/// The identity of the `mutants.out` folder `folder` before a run, to give
/// `check` after it: its device and inode, or `none`.
///
/// Every run that tests a mutant moves the folder it finds to
/// `mutants.out.old` and makes a new one, `--iterate` too; `--list` leaves it
/// as it is. So a folder with the identity it had before is a past run's.
pub(crate) fn mark(folder: &Path) -> Result<String, String> {
    Ok(identity(folder)?.unwrap_or_else(|| NO_FOLDER.to_owned()))
}

fn identity(folder: &Path) -> Result<Option<String>, String> {
    use std::os::unix::fs::MetadataExt as _;
    match fs::metadata(folder) {
        Ok(meta) => Ok(Some(format!("{}:{}", meta.dev(), meta.ino()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} could not be read: {e}", folder.display())),
    }
}

/// Checks the run whose results are in the `mutants.out` folder `folder`,
/// against the list in the repository at `root`. With `since`, what `mark`
/// printed before the run, a folder that is not new is a past run's, and a
/// new one without outcomes tested no mutant: either way there is nothing
/// to check.
pub(crate) fn check(root: &Path, folder: &Path, since: Option<&str>) -> Result<String, String> {
    if let Some(since) = since {
        if since != NO_FOLDER && !is_identity(since) {
            return Err(format!("`{since}` is not what `xtask mutants mark` prints"));
        }
        let now = identity(folder)?;
        let nothing = |why: &str| {
            Ok(format!(
                "cargo-mutants tested no mutant, so there is nothing to check: {why}."
            ))
        };
        match now {
            None => return nothing(&format!("{} does not exist", folder.display())),
            Some(now) if now == since => {
                return nothing(&format!(
                    "{} is the one from before this run",
                    folder.display()
                ));
            }
            Some(_) if !folder.join(OUTCOMES).exists() => {
                return nothing(&format!("{} has no {OUTCOMES}", folder.display()));
            }
            Some(_) => {}
        }
    }
    let listed = listed(&root.join(LIST))?;
    let report = report(folder, &listed)?;
    report.verdict(folder)
}

/// Whether `text` has the shape `identity` gives: two numbers.
fn is_identity(text: &str) -> bool {
    text.split_once(':').is_some_and(|(dev, ino)| {
        [dev, ino]
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// The regexes of the list at `path`.
fn listed(path: &Path) -> Result<Vec<Regex>, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    let table: toml::Table = text
        .parse()
        .map_err(|e| format!("{} is not TOML: {e}", path.display()))?;
    if let Some(key) = table.keys().find(|k| *k != LIST_KEY) {
        return Err(format!(
            "{} has `{key}`; it holds only `{LIST_KEY}`",
            path.display()
        ));
    }
    let Some(entries) = table.get(LIST_KEY) else {
        return Err(format!("{} has no `{LIST_KEY}`", path.display()));
    };
    let Some(entries) = entries.as_array() else {
        return Err(format!("{}: `{LIST_KEY}` is not an array", path.display()));
    };
    entries
        .iter()
        .map(|entry| {
            let pattern = entry
                .as_str()
                .ok_or_else(|| format!("{}: `{entry}` is not a string", path.display()))?;
            Regex::new(pattern)
                .map_err(|e| format!("{}: `{pattern}` is no regex: {e}", path.display()))
        })
        .collect()
}

/// Why a caught mutant is not shown to be caught by a test.
#[derive(Debug, PartialEq, Eq)]
enum Doubt {
    /// No test failed; these were ended for their time.
    OnlyTime(BTreeSet<String>),
    /// The log shows no test that failed or was ended. The suite failed
    /// outside any test, or was killed before it printed one, or nextest
    /// prints its results in a way this does not read.
    NoResult(PathBuf),
}

/// What a run's caught mutants showed.
#[derive(Debug, Default)]
struct Report {
    /// Caught mutants whose log shows a failed test.
    by_test: usize,
    /// Listed mutants a time limit alone caught.
    by_time_listed: usize,
    /// The rest, by name.
    doubtful: Vec<(String, Doubt)>,
}

/// Reads the outcomes and logs of the `mutants.out` folder `folder`.
fn report(folder: &Path, listed: &[Regex]) -> Result<Report, String> {
    let path = folder.join(OUTCOMES);
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{} is not JSON: {e}", path.display()))?;
    let outcomes = json["outcomes"]
        .as_array()
        .ok_or_else(|| format!("{} has no outcomes", path.display()))?;
    let mut report = Report::default();
    for outcome in outcomes {
        // The baseline's scenario is a plain string; only mutants are
        // objects.
        let Some(mutant) = outcome["scenario"].get("Mutant") else {
            continue;
        };
        if outcome["summary"] != CAUGHT {
            continue;
        }
        let shape = || {
            format!(
                "{} has a caught mutant without a name or log",
                path.display()
            )
        };
        let name = mutant["name"].as_str().ok_or_else(shape)?;
        let log = folder.join(outcome["log_path"].as_str().ok_or_else(shape)?);
        let text =
            fs::read(&log).map_err(|e| format!("{} could not be read: {e}", log.display()))?;
        let results = results(&String::from_utf8_lossy(&text));
        if !results.failed.is_empty() {
            report.by_test += 1;
        } else if results.ended.is_empty() {
            report
                .doubtful
                .push((name.to_owned(), Doubt::NoResult(log)));
        } else if listed.iter().any(|re| re.is_match(name)) {
            report.by_time_listed += 1;
        } else {
            report
                .doubtful
                .push((name.to_owned(), Doubt::OnlyTime(results.ended)));
        }
    }
    Ok(report)
}

impl Report {
    /// What to print: `Ok` when every caught mutant failed a test or is
    /// listed, `Err` naming the others.
    fn verdict(&self, folder: &Path) -> Result<String, String> {
        let total = self.by_test + self.by_time_listed + self.doubtful.len();
        let mut summary = format!(
            "{} in {}: {} failed a test",
            counted(total, "caught mutant"),
            folder.display(),
            self.by_test
        );
        if self.by_time_listed > 0 {
            let _ = write!(
                summary,
                ", {} listed in {LIST} caught by time",
                self.by_time_listed
            );
        }
        if self.doubtful.is_empty() {
            return Ok(format!("{summary}."));
        }
        let mut message = format!("{summary}, {} failed no test:\n", self.doubtful.len());
        let (mut by_time, mut no_result) = (false, false);
        for (name, doubt) in &self.doubtful {
            let _ = writeln!(message, "\n{name}");
            match doubt {
                Doubt::OnlyTime(tests) => {
                    by_time = true;
                    for test in tests {
                        let _ = writeln!(message, "    only ended for its time: {test}");
                    }
                }
                Doubt::NoResult(log) => {
                    no_result = true;
                    let _ = writeln!(message, "    no test result in {}", log.display());
                }
            }
        }
        if by_time {
            let _ = write!(
                message,
                "\nA test ended for its time does not show that a test notices the mutant: the \
                 one that would fail may never have run. Put a slow test on the `mutants` \
                 profile's slow list in .config/nextest.toml and run the mutant again. A mutant \
                 that makes code wait forever is listed in {LIST}, saying why."
            );
        }
        if no_result {
            let _ = write!(
                message,
                "\nA log with no test result shows no test that failed: the tests failed \
                 outside any test, were stopped before one ended, or nextest printed its \
                 results in a way this check does not read. Read the log."
            );
        }
        Err(message)
    }
}

/// `n` and `noun`, with an s unless `n` is one.
fn counted(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// The tests a log shows failed, and those ended for their time.
#[derive(Debug, Default, PartialEq, Eq)]
struct Results {
    failed: BTreeSet<String>,
    ended: BTreeSet<String>,
}

/// What nextest printed in `log`, a test command's output.
fn results(log: &str) -> Results {
    let mut results = Results::default();
    for line in log.lines() {
        match result(&plain(line)) {
            Some((Status::Failed, test)) => results.failed.insert(test),
            Some((Status::Ended, test)) => results.ended.insert(test),
            None => false,
        };
    }
    results
}

/// How a test ended, as far as this check cares.
#[derive(Debug, PartialEq, Eq)]
enum Status {
    Failed,
    Ended,
}

/// The status and test of one of nextest's result lines, such as
/// `FAIL [   0.167s] ( 638/1964) cuvee-core fsx::scan::a_test`, with an
/// optional `TRY 2 ` before it on a retry. Passing tests and lines that are
/// no result are `None`.
fn result(line: &str) -> Option<(Status, String)> {
    let line = line.trim_start();
    let line = match line.strip_prefix("TRY ") {
        Some(rest) => rest
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .trim_start(),
        None => line,
    };
    let (status, rest) = line.split_once(' ')?;
    let status = match status {
        "TIMEOUT" => Status::Ended,
        "FAIL" | "LEAK-FAIL" | "ABORT" => Status::Failed,
        signal if signal.starts_with("SIG") => Status::Failed,
        _ => return None,
    };
    // The time, in brackets, then the count in parentheses, which nextest
    // leaves out in some layouts.
    let (_, rest) = rest.trim_start().strip_prefix('[')?.split_once(']')?;
    let rest = rest.trim_start();
    let rest = match rest.strip_prefix('(') {
        Some(count) => count.split_once(')')?.1,
        None => rest,
    };
    let mut words = rest.split_whitespace();
    let (binary, test) = (words.next()?, words.next()?);
    words
        .next()
        .is_none()
        .then(|| (status, format!("{binary} {test}")))
}

/// `line` without the terminal colour codes CI's logs carry: an escape,
/// `[`, digits and semicolons, and a final letter.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests;
