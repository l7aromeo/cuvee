//! Bottles moved to Cuvee's current root, on made-up bottles in a temporary
//! folder; never a real bottle. Certificates are throwaway.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use super::*;
use crate::certstore::RootTrust;
use crate::crossover::{ProcessProbe, WineProcess};
use crate::jobs::TargetOutcome;
use crate::paths::Paths;
use crate::report::FileState;
use crate::signing::testing::{identity, kept, other_identity};
use crate::signing::{MemoryKeyStore, SigningIdentity};
use crate::testing::tempdir;

const USER_REG: &str =
    "WINE REGISTRY Version 2\n\n[Environment] 1794223111\n\"TEMP\"=\"C:\\\\temp\"\n";

/// The log lines a job wrote.
#[derive(Default)]
struct Lines(RefCell<Vec<String>>);

impl JobSink for Lines {
    fn step(&self, _: &str) {}

    fn log(&self, line: &str) {
        self.0.borrow_mut().push(line.to_owned());
    }

    fn target_finished(&self, _: &Path, _: &TargetOutcome) {}
}

impl Lines {
    fn all(&self) -> Vec<String> {
        self.0.borrow().clone()
    }
}

/// Wine processes with files open in the folders given.
struct Running(Vec<PathBuf>);

impl ProcessProbe for Running {
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        Ok(Vec::new())
    }

    fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String> {
        Ok(self
            .0
            .iter()
            .enumerate()
            .map(|(pid, dir)| WineProcess {
                pid: u32::try_from(pid).unwrap() + 100,
                name: "Game.exe".into(),
                path: r"C:\Game\Game.exe".into(),
                files: vec![dir.join("drive_c/Game/Game.exe")],
            })
            .collect())
    }

    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        Err(format!("no test of this probe quits pid {pid}"))
    }
}

struct Mac {
    _tmp: tempfile::TempDir,
    paths: Paths,
}

impl Mac {
    fn new() -> Mac {
        let tmp = tempdir();
        let paths = Paths::under_home(&tmp.path().join("home"));
        Mac { _tmp: tmp, paths }
    }

    /// An engine of this Mac whose Wine runs in `running`.
    fn engine(&self, running: &[&Path]) -> Engine {
        Engine::new(self.paths.clone()).with_process_probe(Box::new(Running(
            running.iter().map(|dir| dir.to_path_buf()).collect(),
        )))
    }

    /// A bottle named `name` in CrossOver's bottle folder.
    fn bottle(&self, name: &str) -> PathBuf {
        let dir = self.paths.bottle_dir.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cxbottle.conf"), "[Bottle]\n").unwrap();
        std::fs::write(dir.join("user.reg"), USER_REG).unwrap();
        dir
    }

    fn trust(&self, dir: &Path) -> RootTrust {
        self.engine(&[]).bottle_mirror(dir).0
    }

    /// A bottle trusting `earlier`'s root, as an earlier run left it.
    fn bottle_trusting(&self, name: &str, earlier: &SigningIdentity) -> PathBuf {
        let dir = self.bottle(name);
        let report = self.trust(&dir).set(earlier.root());
        assert_eq!(report.after, FileState::Patched);
        dir
    }

    /// The store of the current chain, `identity()`, with its certificates
    /// kept.
    fn current(&self) -> MemoryKeyStore {
        kept(&self.paths.signing(), identity())
    }
}

fn user_reg(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("user.reg")).unwrap()
}

/// What the log says of a bottle moved to the current root.
fn moved(name: &str) -> String {
    format!("Bottle {name}: now trusts Cuvee's new signing key in place of the earlier one")
}

#[test]
fn a_bottle_trusting_an_earlier_root_trusts_the_current_one_instead() {
    let mac = Mac::new();
    let dir = mac.bottle_trusting("Steam", other_identity());
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    let trust = mac.trust(&dir);
    assert_eq!(trust.state(identity().root()), FileState::Patched);
    assert_eq!(trust.state(other_identity().root()), FileState::Original);
    assert_eq!(lines.all(), [moved("Steam")]);
}

#[test]
fn a_bottle_trusting_the_current_root_is_left_as_it_is() {
    let mac = Mac::new();
    let dir = mac.bottle_trusting("Steam", identity());
    let before = user_reg(&dir);
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    assert_eq!(user_reg(&dir), before);
    assert!(lines.all().is_empty(), "{:?}", lines.all());
}

#[test]
fn a_bottle_cuvee_never_trusted_anything_in_is_left_as_it_is() {
    let mac = Mac::new();
    let dir = mac.bottle("Steam");
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    assert_eq!(user_reg(&dir), USER_REG);
    assert!(lines.all().is_empty(), "{:?}", lines.all());
}

#[test]
fn a_root_cuvee_added_but_whose_key_no_longer_holds_it_is_left_as_it_is() {
    let mac = Mac::new();
    let dir = mac.bottle_trusting("Steam", other_identity());
    // The user took the key out by hand; the record still names it.
    std::fs::write(dir.join("user.reg"), USER_REG).unwrap();
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    assert_eq!(user_reg(&dir), USER_REG);
    assert!(lines.all().is_empty(), "{:?}", lines.all());
}

#[test]
fn a_bottle_whose_wine_runs_is_left_and_named() {
    let mac = Mac::new();
    let dir = mac.bottle_trusting("Steam", other_identity());
    let before = user_reg(&dir);
    let lines = Lines::default();
    mac.engine(&[&dir])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    assert_eq!(user_reg(&dir), before);
    let lines = lines.all();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with(
            "Bottle Steam: still trusts an earlier Cuvee signing key, left until the next Apply: "
        ),
        "{lines:?}"
    );
}

#[test]
fn a_bottle_whose_user_reg_cannot_be_written_is_left_and_named() {
    use std::os::unix::fs::PermissionsExt;
    let mac = Mac::new();
    let dir = mac.bottle_trusting("Steam", other_identity());
    let before = user_reg(&dir);
    let read_only = std::fs::Permissions::from_mode(0o444);
    std::fs::set_permissions(dir.join("user.reg"), read_only).unwrap();
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    assert_eq!(user_reg(&dir), before);
    let lines = lines.all();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("Bottle Steam: still trusts an earlier Cuvee signing key"),
        "{lines:?}"
    );
}

#[test]
fn bottles_left_by_an_earlier_job_are_moved_by_the_next_one() {
    let mac = Mac::new();
    let steam = mac.bottle_trusting("Steam", other_identity());
    let games = mac.bottle_trusting("Games", other_identity());
    mac.engine(&[&steam])
        .signing_chain(&mac.current(), &Lines::default())
        .unwrap();
    assert_eq!(
        mac.trust(&games).state(identity().root()),
        FileState::Patched
    );
    assert_eq!(
        mac.trust(&steam).state(identity().root()),
        FileState::Original
    );
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    assert_eq!(
        mac.trust(&steam).state(identity().root()),
        FileState::Patched
    );
    assert_eq!(lines.all(), [moved("Steam")]);
}

#[test]
fn a_lost_key_makes_a_new_chain_says_so_and_moves_every_bottle_to_it() {
    let mac = Mac::new();
    // An earlier run's chain is kept on disk, but its key is gone, as after
    // a Keychain reset: the store holds nothing.
    let _ = kept(&mac.paths.signing(), other_identity());
    let steam = mac.bottle_trusting("Steam", other_identity());
    let lines = Lines::default();
    let chain = mac
        .engine(&[])
        .signing_chain(&MemoryKeyStore::default(), &lines)
        .unwrap();
    assert_ne!(chain.root(), other_identity().root());
    assert_eq!(mac.trust(&steam).state(chain.root()), FileState::Patched);
    assert_eq!(
        mac.trust(&steam).state(other_identity().root()),
        FileState::Original
    );
    assert_eq!(lines.all(), [NEW_SIGNING_KEY.to_owned(), moved("Steam")]);
}

#[test]
fn a_first_chain_is_made_without_saying_a_key_was_lost() {
    let mac = Mac::new();
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&MemoryKeyStore::default(), &lines)
        .unwrap();
    assert!(lines.all().is_empty(), "{:?}", lines.all());
    assert!(mac.engine(&[]).has_signing_chain());
}

#[test]
fn no_chain_is_kept_before_the_first_job() {
    assert!(!Mac::new().engine(&[]).has_signing_chain());
}

#[test]
fn a_chain_kept_in_the_home_folder_is_seen() {
    let mac = Mac::new();
    crate::testing::keep_signing_chain(&mac.paths.home);
    assert!(mac.engine(&[]).has_signing_chain());
}

#[test]
fn a_bottle_that_cannot_take_the_new_root_is_named_with_the_reason() {
    let mac = Mac::new();
    let dir = mac.bottle_trusting("Steam", other_identity());
    let before = user_reg(&dir);
    // Every file it writes may be written, but a folder stands where the
    // record of added roots is written first, so it cannot be replaced.
    let record = mac.trust(&dir).added_record;
    std::fs::create_dir(crate::fsx::temp_path(&record)).unwrap();
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    assert_eq!(user_reg(&dir), before);
    let lines = lines.all();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("Bottle Steam: could not trust Cuvee's new signing key: "),
        "{lines:?}"
    );
}

#[test]
fn a_bottle_folder_that_cannot_be_read_is_named() {
    let mac = Mac::new();
    let folder = mac.paths.bottle_dir.clone();
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(&folder, "not a folder").unwrap();
    let lines = Lines::default();
    mac.engine(&[])
        .signing_chain(&mac.current(), &lines)
        .unwrap();
    let lines = lines.all();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with(&format!(
            "Bottles in {} could not be checked for an earlier signing key: ",
            folder.display()
        )),
        "{lines:?}"
    );
}
