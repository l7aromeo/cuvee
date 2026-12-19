//! The repository's own chores, run through `just`.

mod changelog;
mod fg_scenes;
mod mutants;

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use changelog::Entries;
use cuvee_core::testing::sample;

/// Folder of the changelog fragments, from the repository root.
const FRAGMENTS_DIR: &str = "changelog.d";
/// The file in that folder that explains it, and is no fragment.
const FRAGMENTS_README: &str = "README.md";
const CHANGELOG: &str = "CHANGELOG.md";
const CARGO_TOML: &str = "Cargo.toml";
/// Set by `xtask sample-disks` in each `sample-disk` it starts, to its own
/// process id: it holds the sample disks' build lock for all of them, so a
/// child whose parent has that id builds without taking the lock again,
/// which it would wait on for good.
const LOCK_HELD_BY: &str = "CUVEE_SAMPLE_LOCK_HELD_BY";

const USAGE: &str = "usage:
  xtask changelog check                      check every fragment in changelog.d
  xtask changelog assemble <version> <date>  move the fragments into CHANGELOG.md
  xtask changelog notes <version>            print the changelog's section for a version
  xtask mutants mark <mutants.out>           print the folder's identity, before a run
  xtask mutants check <mutants.out> [--since <mark>]
                                             fail on a caught mutant whose log shows no failed test
  xtask sample-disk <scenario>               build a scenario's disk for sample mode
  xtask sample-disks                         build every scenario's disk
  xtask fg-scenes <folder>                   write the NGX layer's synthetic scenes
  xtask ngx-exports                          list the names nvngx.dll must export";

/// The names the NGX layer's DLL must export, sorted, one per line: the
/// real `nvngx.dll`'s, and the loader's entry, which Rust exports too.
fn ngx_exports() -> String {
    let mut names: Vec<&str> = cuvee_ngx::ngx::FORWARDED
        .iter()
        .chain(&cuvee_ngx::ngx::OWN)
        .copied()
        .collect();
    names.push(NGX_ENTRY);
    names.sort_unstable();
    names.join("\n")
}

/// The DLL's entry point, which a cdylib exports like its other C names.
const NGX_ENTRY: &str = "DllMain";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&root(), &args) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Runs one chore on the repository at `root` and returns what to print.
fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    match args {
        ["changelog", "check"] => check(root),
        ["changelog", "assemble", version, date] => assemble(root, version, date),
        ["changelog", "notes", version] => notes(root, version),
        ["mutants", "mark", folder] => mutants::mark(Path::new(folder)),
        ["mutants", "check", folder] => mutants::check(root, Path::new(folder), None),
        ["mutants", "check", folder, "--since", mark] => {
            mutants::check(root, Path::new(folder), Some(mark))
        }
        ["sample-disk", scenario] => sample_disk(scenario),
        ["sample-disks"] => sample_disks(),
        ["fg-scenes", folder] => fg_scenes::write(Path::new(folder)),
        ["ngx-exports"] => Ok(ngx_exports()),
        _ => Err(USAGE.to_owned()),
    }
}

/// The repository root: two folders above this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{} could not be read: {e}", path.display()))
}

/// Every fragment with the path it came from, by pull request number.
fn fragments(root: &Path) -> Result<Vec<(PathBuf, u64, Entries)>, String> {
    let dir = root.join(FRAGMENTS_DIR);
    let listing =
        fs::read_dir(&dir).map_err(|e| format!("{} could not be read: {e}", dir.display()))?;
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for entry in listing {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // The folder's own README, and files the system leaves behind.
        if name == FRAGMENTS_README || name.starts_with('.') {
            continue;
        }
        let parsed = changelog::fragment_number(&name)
            .and_then(|number| Ok((number, changelog::parse_fragment(&name, &read(&path)?)?)));
        match parsed {
            Ok((number, entries)) => found.push((path, number, entries)),
            Err(problem) => problems.push(problem),
        }
    }
    if !problems.is_empty() {
        problems.sort();
        return Err(problems.join("\n"));
    }
    found.sort_by_key(|(_, number, _)| *number);
    Ok(found)
}

fn check(root: &Path) -> Result<String, String> {
    let count = fragments(root)?.len();
    Ok(format!("changelog: {count} fragment(s), all well formed"))
}

fn assemble(root: &Path, version: &str, date: &str) -> Result<String, String> {
    if !changelog::is_version(version) {
        return Err(format!(
            "\"{version}\" is not a version such as 0.2.0 (no leading v)"
        ));
    }
    let cargo = read(&root.join(CARGO_TOML))?;
    let in_cargo = changelog::workspace_version(&cargo)
        .ok_or("Cargo.toml has no [workspace.package] version")?;
    if in_cargo != version {
        return Err(format!(
            "Cargo.toml says {in_cargo}, not {version}: set the version there first"
        ));
    }
    let found = fragments(root)?;
    let entries: Vec<(u64, Entries)> = found
        .iter()
        .map(|(_, number, entries)| (*number, entries.clone()))
        .collect();
    let path = root.join(CHANGELOG);
    let assembled = changelog::assemble(&read(&path)?, version, date, &entries)?;
    fs::write(&path, assembled)
        .map_err(|e| format!("{} could not be written: {e}", path.display()))?;
    for (fragment, _, _) in &found {
        fs::remove_file(fragment)
            .map_err(|e| format!("{} could not be removed: {e}", fragment.display()))?;
    }
    Ok(format!(
        "changelog: v{version} written from {} fragment(s), which were removed",
        found.len()
    ))
}

fn notes(root: &Path, version: &str) -> Result<String, String> {
    let log = read(&root.join(CHANGELOG))?;
    match changelog::release_body(&log, version) {
        Some(body) if !body.is_empty() => Ok(body.to_owned()),
        Some(_) => Err(format!("the changelog's section for v{version} is empty")),
        None => Err(format!("the changelog has no section for v{version}")),
    }
}

/// Builds the disk of `scenario` where sample mode looks for it, in place
/// of the one built before. A folder there that is no sample disk is left
/// alone and refuses the build, as does a scenario there is none of. This
/// process writes nowhere else after.
///
/// Holds the sample disks' build lock from removing the old disk to the
/// end of the build, so another build waits, unless the `sample-disks`
/// that started this process holds it already.
fn sample_disk(scenario: &str) -> Result<String, String> {
    let root = cuvee_core::sample_disk(scenario).map_err(|e| e.to_string())?;
    let held = std::env::var(LOCK_HELD_BY).ok();
    let _lock = if held_by_parent(held.as_deref(), std::os::unix::process::parent_id()) {
        None
    } else {
        Some(lock_sample_disks()?)
    };
    if root.exists() {
        sample::remove(&root)?;
    }
    sample::build(scenario, &root)?;
    Ok(format!(
        "sample-disk: {scenario} built in {}",
        root.display()
    ))
}

/// Builds every scenario's disk, each by a process of its own: a process
/// that builds a disk writes nowhere else after, so one cannot build two.
/// Holds the build lock for all of them, so another build waits for the
/// whole set rather than finding some disks of each.
fn sample_disks() -> Result<String, String> {
    let xtask = std::env::current_exe().map_err(|e| format!("xtask cannot find itself: {e}"))?;
    let _lock = lock_sample_disks()?;
    sample_disks_with(&|scenario| {
        child_build(&xtask, scenario)
            .status()
            .map_err(|e| format!("sample-disk {scenario} could not start: {e}"))
            .and_then(|status| {
                status
                    .success()
                    .then_some(())
                    .ok_or_else(|| format!("sample-disk {scenario} failed ({status})"))
            })
    })
}

/// The `sample-disk` process `xtask sample-disks` starts for `scenario`,
/// told that its parent holds the build lock.
fn child_build(xtask: &Path, scenario: &str) -> std::process::Command {
    let mut command = std::process::Command::new(xtask);
    command
        .args(["sample-disk", scenario])
        .env(LOCK_HELD_BY, std::process::id().to_string())
        .stdout(std::process::Stdio::null());
    command
}

/// Whether the parent of this process, `parent`, holds the sample disks'
/// build lock, as `held`, the value of [`LOCK_HELD_BY`], says.
fn held_by_parent(held: Option<&str>, parent: u32) -> bool {
    held == Some(parent.to_string().as_str())
}

/// Takes the sample disks' build lock, waiting, and saying so, while
/// another build holds it. Two builds at once would each delete the disk
/// the other is building. The lock goes when the file returned is dropped,
/// or when the process ends however it ends.
fn lock_sample_disks() -> Result<File, String> {
    let path = sample::build_lock();
    let at = |e: std::io::Error| format!("{}: {e}", path.display());
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(at)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(at)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            eprintln!(
                "Another build of the sample disks holds {}: waiting for it to end.",
                path.display()
            );
            file.lock().map_err(at)?;
        }
        Err(TryLockError::Error(e)) => return Err(at(e)),
    }
    Ok(file)
}

/// Builds each scenario's disk with `build`, in order, stopping at the
/// first that fails.
fn sample_disks_with(build: &dyn Fn(&str) -> Result<(), String>) -> Result<String, String> {
    for scenario in sample::SCENARIOS {
        build(scenario)?;
    }
    Ok(format!(
        "sample-disks: built {}",
        sample::SCENARIOS.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuvee_core::testing::tempdir;

    const HEAD: &str = "# Changelog\n\nWhat changed.\n";
    const ADDED: &str = "### Added\n\n- **One.** ([#1](u))\n";
    const FIXED: &str = "### Fixed\n\n- **Two.** ([#2](u))\n";

    /// A made-up repository at version 0.2.0 with the given fragment files.
    fn repo(fragments: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempdir();
        let root = dir.path();
        fs::write(
            root.join(CARGO_TOML),
            "[workspace.package]\nversion = \"0.2.0\"\n",
        )
        .unwrap();
        fs::write(root.join(CHANGELOG), HEAD).unwrap();
        fs::create_dir(root.join(FRAGMENTS_DIR)).unwrap();
        fs::write(root.join(FRAGMENTS_DIR).join(FRAGMENTS_README), "About.\n").unwrap();
        for (name, text) in fragments {
            fs::write(root.join(FRAGMENTS_DIR).join(name), text).unwrap();
        }
        dir
    }

    fn fragment_files(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(root.join(FRAGMENTS_DIR))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_root_is_the_workspace() {
        let cargo = fs::read_to_string(root().join(CARGO_TOML)).unwrap();
        assert!(cargo.contains("[workspace]"));
    }

    #[test]
    fn check_counts_the_fragments_and_skips_the_readme_and_hidden_files() {
        let repo = repo(&[("1.md", ADDED), ("2.md", FIXED), (".DS_Store", "x")]);
        assert_eq!(
            run(repo.path(), &["changelog", "check"]),
            Ok("changelog: 2 fragment(s), all well formed".into())
        );
    }

    #[test]
    fn check_names_every_bad_fragment() {
        let repo = repo(&[("1.md", "prose\n"), ("notes.md", ADDED), ("2.md", FIXED)]);
        let error = run(repo.path(), &["changelog", "check"]).unwrap_err();
        assert_eq!(error.lines().count(), 2, "{error}");
        assert!(error.contains("1.md:1:"), "{error}");
        assert!(error.contains("notes.md: a fragment is named"), "{error}");
    }

    #[test]
    fn check_fails_without_the_fragments_folder() {
        let repo = repo(&[]);
        fs::remove_dir_all(repo.path().join(FRAGMENTS_DIR)).unwrap();
        let error = run(repo.path(), &["changelog", "check"]).unwrap_err();
        assert!(error.contains("could not be read"), "{error}");
    }

    #[test]
    fn assemble_writes_the_release_and_removes_only_the_fragments() {
        let repo = repo(&[("1.md", ADDED), ("2.md", FIXED)]);
        let said = run(
            repo.path(),
            &["changelog", "assemble", "0.2.0", "2026-12-01"],
        )
        .unwrap();
        assert_eq!(
            said,
            "changelog: v0.2.0 written from 2 fragment(s), which were removed"
        );
        assert_eq!(
            fs::read_to_string(repo.path().join(CHANGELOG)).unwrap(),
            "# Changelog\n\nWhat changed.\n\n## [v0.2.0] - 2026-12-01\n\n### Fixed\n\n- **Two.** ([#2](u))\n\n### Added\n\n- **One.** ([#1](u))\n"
        );
        assert_eq!(fragment_files(repo.path()), [FRAGMENTS_README]);
        assert_eq!(
            run(repo.path(), &["changelog", "notes", "0.2.0"]),
            Ok("### Fixed\n\n- **Two.** ([#2](u))\n\n### Added\n\n- **One.** ([#1](u))".into())
        );
    }

    #[test]
    fn assemble_refuses_a_version_cargo_does_not_carry_and_changes_nothing() {
        let repo = repo(&[("1.md", ADDED)]);
        let error = run(
            repo.path(),
            &["changelog", "assemble", "0.3.0", "2026-12-01"],
        )
        .unwrap_err();
        assert_eq!(
            error,
            "Cargo.toml says 0.2.0, not 0.3.0: set the version there first"
        );
        assert_eq!(
            fs::read_to_string(repo.path().join(CHANGELOG)).unwrap(),
            HEAD
        );
        assert_eq!(fragment_files(repo.path()), ["1.md", FRAGMENTS_README]);
    }

    #[test]
    fn assemble_refuses_what_is_not_a_version() {
        let repo = repo(&[("1.md", ADDED)]);
        let error = run(
            repo.path(),
            &["changelog", "assemble", "v0.2.0", "2026-12-01"],
        )
        .unwrap_err();
        assert!(error.contains("is not a version"), "{error}");
        assert_eq!(fragment_files(repo.path()), ["1.md", FRAGMENTS_README]);
    }

    #[test]
    fn assemble_refuses_a_bad_fragment_and_changes_nothing() {
        let repo = repo(&[("1.md", ADDED), ("2.md", "prose\n")]);
        assert!(
            run(
                repo.path(),
                &["changelog", "assemble", "0.2.0", "2026-12-01"]
            )
            .is_err()
        );
        assert_eq!(
            fs::read_to_string(repo.path().join(CHANGELOG)).unwrap(),
            HEAD
        );
        assert_eq!(
            fragment_files(repo.path()),
            ["1.md", "2.md", FRAGMENTS_README]
        );
    }

    #[test]
    fn ngx_exports_lists_the_real_file_s_names_and_the_entry_sorted() {
        let repo = repo(&[]);
        let listed = run(repo.path(), &["ngx-exports"]).unwrap();
        let names: Vec<&str> = listed.lines().collect();
        assert_eq!(names.len(), cuvee_ngx::ngx::EXPORTS + 1);
        assert!(names.is_sorted());
        assert_eq!(names[0], NGX_ENTRY);
        assert!(names.contains(&"NVSDK_NGX_D3D12_EvaluateFeature"));
        assert!(names.contains(&"NVSDK_NGX_D3D11_Init"));
    }

    #[test]
    fn fg_scenes_writes_into_the_folder_it_is_given() {
        let repo = repo(&[]);
        let taken = repo.path().join("taken");
        fs::write(&taken, "").unwrap();
        let folder = taken.join("scenes");
        let said = run(repo.path(), &["fg-scenes", folder.to_str().unwrap()]).unwrap_err();
        assert!(said.contains(&*taken.to_string_lossy()), "{said}");
    }

    #[test]
    fn notes_fail_for_a_version_the_changelog_lacks_or_leaves_empty() {
        let repo = repo(&[]);
        fs::write(
            repo.path().join(CHANGELOG),
            "# Changelog\n\n## [v0.1.0] - 2026-12-01\n\n## [v0.0.1] - 2026-11-01\n\nFirst.\n",
        )
        .unwrap();
        assert_eq!(
            run(repo.path(), &["changelog", "notes", "0.2.0"]),
            Err("the changelog has no section for v0.2.0".into())
        );
        assert_eq!(
            run(repo.path(), &["changelog", "notes", "0.1.0"]),
            Err("the changelog's section for v0.1.0 is empty".into())
        );
        assert_eq!(
            run(repo.path(), &["changelog", "notes", "0.0.1"]),
            Ok("First.".into())
        );
    }

    #[test]
    fn anything_else_prints_the_usage() {
        let repo = repo(&[]);
        for args in [&[][..], &["changelog"], &["changelog", "assemble", "0.2.0"]] {
            assert_eq!(run(repo.path(), args), Err(USAGE.to_owned()));
        }
    }

    #[test]
    fn the_mutants_commands_reach_the_check() {
        let repo = repo(&[]);
        fs::create_dir(repo.path().join(".cargo")).unwrap();
        fs::write(repo.path().join(mutants::LIST), "caught_by_time_re = []\n").unwrap();
        let folder = repo.path().join("mutants.out");
        let path = folder.to_str().unwrap();
        assert_eq!(
            run(repo.path(), &["mutants", "mark", path]),
            Ok("none".to_owned())
        );
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("outcomes.json"), r#"{"outcomes":[]}"#).unwrap();
        assert_eq!(
            run(repo.path(), &["mutants", "check", path]),
            Ok(format!("0 caught mutants in {path}: 0 failed a test."))
        );
        let mark = run(repo.path(), &["mutants", "mark", path]).unwrap();
        assert_eq!(
            run(repo.path(), &["mutants", "check", path, "--since", &mark]),
            Ok(format!(
                "cargo-mutants tested no mutant, so there is nothing to check: {path} is the one from before this run."
            ))
        );
    }

    #[test]
    fn every_scenario_s_disk_is_built_once_in_order() {
        let asked = std::cell::RefCell::new(Vec::new());
        let said = sample_disks_with(&|scenario| {
            asked.borrow_mut().push(scenario.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(asked.into_inner(), sample::SCENARIOS);
        assert!(said.ends_with(&sample::SCENARIOS.join(", ")), "{said}");
    }

    #[test]
    fn a_build_started_by_sample_disks_is_told_its_parent_holds_the_lock() {
        let command = child_build(Path::new("xtask"), "typical");
        let own = std::process::id().to_string();
        let told = command
            .get_envs()
            .find(|(name, _)| *name == LOCK_HELD_BY)
            .and_then(|(_, value)| value);
        assert_eq!(told, Some(std::ffi::OsStr::new(&own)));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["sample-disk", "typical"]);
    }

    #[test]
    fn only_the_parent_named_holds_the_lock() {
        assert!(held_by_parent(Some("4242"), 4242));
        assert!(!held_by_parent(Some("4243"), 4242));
        assert!(!held_by_parent(None, 4242));
        assert!(!held_by_parent(Some(""), 4242));
    }

    #[test]
    fn the_disks_stop_at_the_first_that_fails() {
        let asked = std::cell::RefCell::new(Vec::new());
        let error = sample_disks_with(&|scenario| {
            asked.borrow_mut().push(scenario.to_owned());
            Err(format!("sample-disk {scenario} failed"))
        })
        .unwrap_err();
        assert_eq!(
            error,
            format!("sample-disk {} failed", sample::SCENARIOS[0])
        );
        assert_eq!(asked.into_inner(), [sample::SCENARIOS[0]]);
    }

    #[test]
    fn a_sample_disk_of_no_scenario_is_refused_naming_the_scenarios() {
        let dir = tempdir();
        let error = run(dir.path(), &["sample-disk", "noSuchScenario"]).unwrap_err();
        assert!(
            error.contains("no sample scenario is called noSuchScenario"),
            "{error}"
        );
        assert!(error.contains("typical"), "{error}");
    }

    #[test]
    fn a_sample_disk_named_out_of_the_sample_disks_is_refused() {
        let dir = tempdir();
        let error = run(dir.path(), &["sample-disk", "../typical"]).unwrap_err();
        assert!(error.contains("is not a sample disk"), "{error}");
    }
}
