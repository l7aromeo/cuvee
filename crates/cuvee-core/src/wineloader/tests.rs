//! Hiding WINELOADER, on made-up ntdll.so, dbghelp.dll and launcher files
//! in temporary folders.

use std::fs;
use std::path::Path;

use super::testing::{LAUNCHER, cstrings, ntdll, ntdll_of};
use super::*;
use crate::authenticode::{self, sign_pe};
use crate::macho::{CPU_TYPE_ARM64, CPU_TYPE_X86_64};
use crate::ntdll::Ntdll;
use crate::patch::testing::FakeSigner;
use crate::patch::{Files as Binary, Target};
use crate::pe::testing::{AMD64, ARM64, I386, dll, wide as utf16};
use crate::report::Summary;
use crate::runner::Arch;
use crate::signing::testing::foreign_identity;
use crate::testing::tempdir;
use tempfile::TempDir;

/// `.rdata` holding each of `strings`, each terminated, as UTF-16.
fn rdata(strings: &[&str]) -> Vec<u8> {
    strings
        .iter()
        .flat_map(|s| utf16(&format!("{s}\0")))
        .collect()
}

/// A DLL for `machine` with `strings` in `.rdata`; an ARM64X one adds the
/// section that marks it.
fn dbghelp_of(machine: u16, strings: &[&str], arm64x: bool) -> Vec<u8> {
    let rdata = rdata(strings);
    let mut sections: Vec<(&str, &[u8])> = vec![(".text", &[0xc3; 16]), (".rdata", &rdata)];
    if arm64x {
        sections.push((".a64xrm", &[0; 16]));
    }
    dll(machine, &sections)
}

/// A dbghelp.dll as CodeWeavers ships one: the name once, signed.
fn dbghelp(machine: u16) -> Vec<u8> {
    let data = dbghelp_of(machine, &["dbghelp", "WINELOADER", "<wine-loader>"], false);
    sign_pe(&data, foreign_identity()).unwrap()
}

/// The ARM64X build: the name twice, the second time right after the
/// unterminated `<wine-loader` the code copies a counted part of.
fn dbghelp_arm64x(first: &str, second: &str) -> Vec<u8> {
    let second = format!("<wine-loader{second}");
    let data = dbghelp_of(ARM64, &[first, "dbghelp", &second], true);
    sign_pe(&data, foreign_identity()).unwrap()
}

fn layouts() -> Vec<Vec<Site>> {
    dbghelp_layouts()
}

fn target(dir: &Path, name: &str, layouts: Vec<Vec<Site>>) -> Target {
    let binary = dir.join("app").join(name);
    Target {
        label: name.into(),
        installed: Binary {
            binary: binary.clone(),
            companions: vec![],
        },
        sign_path: binary,
        layouts,
        keep: Binary {
            binary: dir.join("keep").join(name),
            companions: vec![],
        },
        legacy: vec![],
    }
}

fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// How many times `needle` is in `data`.
fn count(data: &[u8], needle: &[u8]) -> usize {
    data.windows(needle.len()).filter(|w| *w == needle).count()
}

fn state(target: &Target, data: &[u8]) -> FileState {
    put(&target.installed.binary, data);
    patch::status(target, &FakeSigner::default()).after
}

fn unrecognised(state: FileState) -> String {
    match state {
        FileState::Unrecognised { reason, .. } => reason,
        other => panic!("expected an unknown build, got {other:?}"),
    }
}

#[test]
fn ntdll_entry_is_found_between_its_neighbours_on_both_processors() {
    for cpu in [CPU_TYPE_X86_64, CPU_TYPE_ARM64] {
        let dir = tempdir();
        let t = target(dir.path(), "ntdll.so", vec![super::ntdll()]);
        let original = ntdll_of(&cstrings(NAME), cpu);
        assert_eq!(state(&t, &original), FileState::Original);
        let signer = FakeSigner::default();
        let report = patch::apply(&t, &signer);
        assert_eq!(report.outcome, Outcome::Patched, "{report:?}");
        assert_eq!(report.after, FileState::Patched);
        let now = fs::read(&t.installed.binary).unwrap();
        assert_eq!(now, ntdll_of(&cstrings(HIDDEN), cpu));
        // The longer name that starts with it is another string, left as is.
        assert_eq!(count(&now, b"WINELOADERNOEXEC\0"), 1);
        assert_eq!(signer.signed.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(fs::read(&t.keep.binary).unwrap(), original);
    }
}

#[test]
fn ntdll_without_both_neighbours_is_not_supported() {
    let dir = tempdir();
    let t = target(dir.path(), "ntdll.so", vec![super::ntdll()]);
    let moved = [b"WINELOADER\0".as_slice(), NTDLL_BEFORE, NTDLL_AFTER].concat();
    for cstring in [
        moved,
        cstrings(NAME).replacen(NTDLL_AFTER, b"\0WINEDLLDIR\0"),
        cstrings(b"WINELOADERX"),
    ] {
        unrecognised(state(&t, &ntdll_of(&cstring, CPU_TYPE_X86_64)));
    }
}

trait Replace {
    fn replacen(&self, from: &[u8], to: &[u8]) -> Vec<u8>;
}

impl Replace for Vec<u8> {
    fn replacen(&self, from: &[u8], to: &[u8]) -> Vec<u8> {
        let at = self.windows(from.len()).position(|w| w == from).unwrap();
        [&self[..at], to, &self[at + from.len()..]].concat()
    }
}

#[test]
fn dbghelp_is_renamed_unsigned_and_put_back_signed() {
    for machine in [I386, AMD64] {
        let dir = tempdir();
        let t = target(dir.path(), "dbghelp.dll", layouts());
        let vendor = dbghelp(machine);
        assert!(authenticode::digest_holds(&vendor));
        assert_eq!(state(&t, &vendor), FileState::Original);
        let report = patch::apply(&t, &FakeSigner::default());
        assert_eq!(report.outcome, Outcome::Patched, "{report:?}");
        assert_eq!(report.after, FileState::Patched);
        let now = fs::read(&t.installed.binary).unwrap();
        assert!(!authenticode::is_signed(&now));
        assert_eq!(count(&now, &utf16("XINELOADER\0")), 1);
        assert_eq!(count(&now, &utf16("WINELOADER\0")), 0);
        let field = authenticode::checksum_field(&now).unwrap();
        assert_eq!(
            now[field..field + 4],
            authenticode::checksum(&now, field).unwrap().to_le_bytes()
        );
        assert_eq!(fs::read(&t.keep.binary).unwrap(), vendor);
        let report = patch::restore(&t, &FakeSigner::default());
        assert_eq!(
            report.outcome,
            Outcome::Restored {
                signature_verified: true
            }
        );
        assert_eq!(report.after, FileState::Original);
        assert_eq!(fs::read(&t.installed.binary).unwrap(), vendor);
    }
}

#[test]
fn dbghelp_renamed_under_its_old_signature_reads_not_signed_until_applied() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    let vendor = dbghelp(AMD64);
    let renamed = vendor.replacen(&utf16("WINELOADER\0"), &utf16("XINELOADER\0"));
    assert_eq!(state(&t, &renamed), FileState::PatchedUnsigned);
    let report = patch::apply(&t, &FakeSigner::default());
    assert_eq!(report.after, FileState::Patched, "{report:?}");
    assert!(!authenticode::is_signed(
        &fs::read(&t.installed.binary).unwrap()
    ));
    // That renamed file is never kept as the original.
    assert!(!t.keep.binary.exists());
}

#[test]
fn dbghelp_names_that_only_end_in_it_are_not_the_site() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    for longer in ["CX_WINELOADER", "AWINELOADER", "0WINELOADER"] {
        let data = dbghelp_of(AMD64, &["dbghelp", longer], false);
        let reason = unrecognised(state(&t, &data));
        assert!(reason.contains("not found"), "{longer}: {reason}");
    }
    // A name after a lower-case letter, as `<wine-loader` ends, is one.
    let data = dbghelp_of(AMD64, &["dbghelp", "rWINELOADER", "x"], false);
    assert_eq!(state(&t, &data), FileState::Original);
    // A longer name beside the real one is no second copy.
    let data = dbghelp_of(AMD64, &["CX_WINELOADER", "WINELOADER"], false);
    assert_eq!(state(&t, &data), FileState::Original);
}

#[test]
fn dbghelp_without_the_name_names_its_site() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    let data = dbghelp_of(AMD64, &["dbghelp", "CX_WINELOADER"], false);
    let FileState::Unrecognised { site, .. } = state(&t, &data) else {
        panic!("judged a dbghelp.dll without the name");
    };
    assert_eq!(site.as_deref(), Some("WINELOADER"));
}

#[test]
fn dbghelp_name_at_an_odd_offset_or_outside_rdata_is_not_the_site() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    let odd = [b"x".as_slice(), &rdata(&["WINELOADER"])].concat();
    let data = dll(AMD64, &[(".text", &[0xc3; 16]), (".rdata", &odd)]);
    unrecognised(state(&t, &data));
    let named = rdata(&["WINELOADER"]);
    let data = dll(AMD64, &[(".rdata", &[0; 16]), (".data", &named)]);
    unrecognised(state(&t, &data));
    let data = dll(AMD64, &[(".text", &named)]);
    let reason = unrecognised(state(&t, &data));
    assert!(reason.contains("no one .rdata section"), "{reason}");
}

#[test]
fn dbghelp_holding_it_twice_is_only_supported_as_arm64x() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    for (machine, arm64x) in [(AMD64, false), (AMD64, true), (ARM64, false)] {
        let data = dbghelp_of(machine, &["WINELOADER", "x", "WINELOADER"], arm64x);
        let reason = unrecognised(state(&t, &data));
        assert!(reason.contains("found 2 times"), "{reason}");
        assert!(reason.contains("which this is not"), "{reason}");
    }
}

#[test]
fn arm64x_dbghelp_renames_both_copies_and_puts_them_back() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    let vendor = dbghelp_arm64x("WINELOADER", "WINELOADER");
    assert_eq!(state(&t, &vendor), FileState::Original);
    let report = patch::apply(&t, &FakeSigner::default());
    assert_eq!(report.after, FileState::Patched, "{report:?}");
    let now = fs::read(&t.installed.binary).unwrap();
    assert_eq!(count(&now, &utf16("XINELOADER\0")), 2);
    assert_eq!(count(&now, &utf16("<wine-loaderXINELOADER\0")), 1);
    assert_eq!(count(&now, &utf16("WINELOADER\0")), 0);
    let report = patch::restore(&t, &FakeSigner::default());
    assert_eq!(report.after, FileState::Original, "{report:?}");
    assert_eq!(fs::read(&t.installed.binary).unwrap(), vendor);
}

#[test]
fn arm64x_dbghelp_with_one_copy_renamed_is_partly_patched_and_completed() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    let unsigned = |data: Vec<u8>| authenticode::unsigned(&data).unwrap();
    let half = unsigned(dbghelp_arm64x("XINELOADER", "WINELOADER"));
    let reason = unrecognised(state(&t, &half));
    assert!(reason.contains("different forms"), "{reason}");
    let report = patch::apply(&t, &FakeSigner::default());
    assert!(
        matches!(report.outcome, Outcome::Refused { .. }),
        "{report:?}"
    );
    assert_eq!(fs::read(&t.installed.binary).unwrap(), half);
}

#[test]
fn arm64x_dbghelp_with_another_count_is_not_supported() {
    let dir = tempdir();
    let t = target(dir.path(), "dbghelp.dll", layouts());
    for strings in [
        vec!["WINELOADER"],
        vec!["WINELOADER", "WINELOADER", "WINELOADER"],
    ] {
        let data = dbghelp_of(ARM64, &strings, true);
        let reason = unrecognised(state(&t, &data));
        assert!(
            reason.contains("where an ARM64X image holds it twice"),
            "{reason}"
        );
    }
}

/// Accepts every script, as `perl -c` does a good one.
struct Accept;

impl Checker for Accept {
    fn check(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

struct Install {
    dir: TempDir,
    files: Files,
    /// One signer throughout, which knows what it signed.
    signer: FakeSigner,
}

impl Install {
    /// One of each file, all as shipped.
    fn new() -> Install {
        let dir = tempdir();
        let ntdlls = Arch::ALL.map(|arch| {
            let (name, cpu) = match arch {
                Arch::Intel => ("ntdll.so (x86_64)", CPU_TYPE_X86_64),
                Arch::Arm => ("ntdll.so (arm64)", CPU_TYPE_ARM64),
            };
            let ntdll = Ntdll {
                arch,
                label: name.into(),
                installed: dir.path().join("app").join(name),
                keep: dir.path().join("keep").join(name),
            };
            put(&ntdll.installed, &ntdll_of(&cstrings(NAME), cpu));
            ntdll
        });
        let binaries = vec![target(dir.path(), "dbghelp.dll", layouts())];
        put(&binaries[0].installed.binary, &dbghelp(AMD64));
        let script = Script {
            installed: dir.path().join("app/bin/wine"),
            keep: dir.path().join("keep/bin/wine"),
        };
        put(&script.installed, LAUNCHER.as_bytes());
        Install {
            dir,
            files: Files {
                ntdlls: ntdlls.into(),
                binaries,
                script,
            },
            signer: FakeSigner::default(),
        }
    }

    /// [`Install::new`] with a second dbghelp.dll, as CrossOver has one for
    /// each kind of Windows program.
    fn with_two_dlls() -> Install {
        let mut install = Install::new();
        let second = target(install.dir.path(), "dbghelp.dll (i386)", layouts());
        put(&second.installed.binary, &dbghelp(I386));
        install.files.binaries.push(second);
        install
    }

    fn set(&self, hidden: bool) -> Report {
        set(&self.files, hidden, &self.signer, &Accept)
    }

    /// Every file's bytes, to see nothing changed.
    fn snapshot(&self) -> Vec<Option<Vec<u8>>> {
        let (existing, created) = self.files.paths();
        existing
            .iter()
            .chain(&created)
            .map(|p| fs::read(p).ok())
            .collect()
    }
}

#[test]
fn hiding_changes_every_file_and_showing_puts_each_back() {
    let install = Install::new();
    let shipped = install.snapshot();
    let report = install.set(true);
    assert_eq!(report.summary, Summary::Patched, "{report:#?}");
    let script = fs::read_to_string(&install.files.script.installed).unwrap();
    assert!(
        script.contains("delete $ENV{WINELOADER};\nexec $cmd"),
        "{script}"
    );
    assert_eq!(
        status(&install.files, &install.signer).summary,
        Summary::Patched
    );
    let report = install.set(false);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
    let now = install.snapshot();
    // Each ntdll.so, the other binaries and the launcher.
    let installed = install.files.ntdlls.len() + install.files.binaries.len() + 1;
    assert_eq!(now[..installed], shipped[..installed]);
}

#[test]
fn hiding_changes_nothing_when_one_file_is_unknown() {
    let install = Install::new();
    let other = dbghelp_of(AMD64, &["CX_WINELOADER"], false);
    put(&install.files.binaries[0].installed.binary, &other);
    let before = install.snapshot();
    let report = install.set(true);
    assert_eq!(install.snapshot(), before);
    assert!(matches!(report.summary, Summary::Unsupported { .. }));
    assert_eq!(refused(&report), ["dbghelp.dll"]);
}

#[test]
fn hiding_says_so_when_the_launcher_holds_another_versions_edit() {
    let install = Install::new();
    let installed = fs::read_to_string(&install.files.script.installed).unwrap();
    let block = crate::launcher_env::LAUNCHER_EDIT.lines;
    let anchor = crate::launcher_env::LAUNCHER_EDIT.anchor;
    // The launcher variables' anchor with its block's last line left out,
    // as no version of Cuvee here wrote it.
    let other = installed.replace(
        "my $cmd",
        &format!("{anchor}\n{}\nmy $cmd", block[..block.len() - 1].join("\n")),
    );
    assert_ne!(other, installed);
    put(&install.files.script.installed, other.as_bytes());
    let before = install.snapshot();
    let report = install.set(true);
    assert_eq!(install.snapshot(), before);
    match &report.files[3].outcome {
        Outcome::Refused { reason } => assert!(
            reason.contains("another version of Cuvee") && !reason.contains("not supported"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        report.files[3].before,
        FileState::AnotherVersion { .. }
    ));
}

#[test]
fn hiding_changes_nothing_when_a_needed_file_is_missing() {
    let install = Install::new();
    fs::remove_file(&install.files.script.installed).unwrap();
    let before = install.snapshot();
    let report = install.set(true);
    assert_eq!(install.snapshot(), before);
    match &report.files[3].outcome {
        Outcome::Refused { reason } => assert!(reason.contains("was not found"), "{reason}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn showing_changes_nothing_when_a_hidden_file_has_no_original_kept() {
    for lost in 0..4 {
        let install = Install::new();
        install.set(true);
        let keep = match lost {
            0 | 1 => &install.files.ntdlls[lost].keep,
            2 => &install.files.binaries[0].keep.binary,
            _ => &install.files.script.keep,
        };
        fs::remove_file(keep).unwrap();
        let before = install.snapshot();
        let report = install.set(false);
        assert_eq!(install.snapshot(), before, "{lost}");
        assert!(
            matches!(&report.files[lost].outcome, Outcome::Refused { reason } if reason.ends_with("Nothing was changed.")),
            "{lost}: {report:#?}"
        );
        assert_eq!(report.summary, Summary::Patched);
    }
}

#[test]
fn showing_changes_nothing_when_the_kept_launcher_is_another_build_s() {
    let install = Install::new();
    install.set(true);
    put(
        &install.files.script.keep,
        LAUNCHER.replace("wine", "wine64").as_bytes(),
    );
    let before = install.snapshot();
    let report = install.set(false);
    assert_eq!(install.snapshot(), before);
    assert!(
        matches!(&report.files[3].outcome, Outcome::Refused { reason } if reason.contains("is not this build's original") && reason.ends_with("Nothing was changed.")),
        "{report:#?}"
    );
    assert_eq!(report.summary, Summary::Patched);
}

#[test]
fn hiding_changes_nothing_when_a_kept_file_must_not_be_lost() {
    let other_ntdll = ntdll_of(
        &[cstrings(NAME), b"wine-9.0\0".to_vec()].concat(),
        CPU_TYPE_X86_64,
    );
    // The last two: a kept ntdll.so Cuvee cannot read, perhaps another
    // build's.
    for (case, kept) in [0, 2, 3, 0, 1].into_iter().enumerate() {
        let install = Install::new();
        match case {
            0 => put(&install.files.ntdlls[0].keep, &other_ntdll),
            1 => put(&install.files.binaries[0].keep.binary, &dbghelp(I386)),
            2 => put(
                &install.files.script.keep,
                b"#!/usr/bin/perl\nexec \"wine\", @ARGV\n",
            ),
            case => put(&install.files.ntdlls[case - 3].keep, b"no library"),
        }
        let before = install.snapshot();
        let report = install.set(true);
        assert_eq!(install.snapshot(), before, "{case}");
        assert!(
            matches!(&report.files[kept].outcome, Outcome::Refused { reason } if reason.contains("must not be lost") && reason.ends_with("Nothing was changed.")),
            "{case}: {report:#?}"
        );
        assert_eq!(report.summary, Summary::Original, "{case}");
    }
}

/// The labels of the files of `report` that were refused.
fn refused(report: &Report) -> Vec<&str> {
    report
        .files
        .iter()
        .filter(|f| matches!(f.outcome, Outcome::Refused { .. }))
        .map(|f| f.label.as_str())
        .collect()
}

#[test]
fn a_second_dll_that_stops_the_change_is_the_one_named() {
    let install = Install::with_two_dlls();
    let label = install.files.binaries[1].label.clone();
    put(&install.files.binaries[1].keep.binary, &dbghelp(AMD64));
    let before = install.snapshot();
    let report = install.set(true);
    assert_eq!(install.snapshot(), before);
    assert_eq!(refused(&report), [&label], "{report:#?}");

    let install = Install::with_two_dlls();
    install.set(true);
    fs::remove_file(&install.files.binaries[1].keep.binary).unwrap();
    let before = install.snapshot();
    let report = install.set(false);
    assert_eq!(install.snapshot(), before);
    assert_eq!(refused(&report), [&label], "{report:#?}");
}

#[test]
fn showing_puts_back_only_what_was_hidden() {
    let install = Install::new();
    install.set(true);
    // The launcher shipped again, as after a reinstall: nothing to put back.
    put(&install.files.script.installed, LAUNCHER.as_bytes());
    fs::remove_file(&install.files.script.keep).unwrap();
    let report = install.set(false);
    assert_eq!(report.summary, Summary::Original, "{report:#?}");
}

#[test]
fn crossover_files_are_found_by_build_the_optional_ones_when_present() {
    use crate::crossover::inspect;
    use crate::paths::Paths;
    let dir = tempdir();
    let app = crate::testing::crossover_bundle(dir.path(), "CrossOver", "26.3.0.39832");
    let wine = app.join("Contents/SharedSupport/CrossOver/lib/wine");
    let paths = Paths::under_home(&dir.path().join("home"));
    let labels = |files: &Files| -> Vec<String> {
        let ntdlls = files.ntdlls.iter().map(|n| n.label.clone());
        ntdlls
            .chain(files.binaries.iter().map(|t| t.label.clone()))
            .collect()
    };
    let install = inspect(&app).unwrap();
    let files = install.wineloader_files(&paths);
    assert_eq!(files.ntdlls[0].installed, wine.join("x86_64-unix/ntdll.so"));
    assert!(files.ntdlls[0].keep.starts_with(&paths.keep_root));
    assert_eq!(labels(&files), ["ntdll.so (x86_64)"]);
    assert_eq!(
        files.script.installed,
        app.join("Contents/SharedSupport/CrossOver/bin/wine")
    );
    assert!(files.script.keep.starts_with(&paths.keep_root));
    for (dir, name) in [
        ("aarch64-unix", "ntdll.so"),
        ("i386-windows", "dbghelp.dll"),
        ("x86_64-windows", "dbghelp.dll"),
        ("aarch64-windows", "dbghelp.dll"),
    ] {
        put(&wine.join(dir).join(name), b"present");
    }
    let files = install.wineloader_files(&paths);
    assert_eq!(
        labels(&files),
        [
            "ntdll.so (x86_64)",
            "ntdll.so (arm64)",
            "dbghelp.dll (i386)",
            "dbghelp.dll (x86_64)",
            "dbghelp.dll (arm64)",
        ]
    );
    // Where Cuvee 0.4.0 kept each ntdll.so, so its originals stay valid.
    for (ntdll, dir) in files.ntdlls.iter().zip(["x86_64-unix", "aarch64-unix"]) {
        assert_eq!(
            ntdll.keep,
            paths
                .originals(&install.name, &install.version)
                .join("Contents/SharedSupport/CrossOver/lib/wine")
                .join(dir)
                .join("ntdll.so")
        );
    }
    let report = status(&files, &FakeSigner::default());
    let seen: Vec<&str> = report.files.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(
        seen,
        [
            "ntdll.so (x86_64)",
            "ntdll.so (arm64)",
            "dbghelp.dll (i386)",
            "dbghelp.dll (x86_64)",
            "dbghelp.dll (arm64)",
            "bin/wine (WINELOADER)",
        ]
    );
    assert!(files.binaries.iter().all(|t| t.legacy.is_empty()));
    assert!(
        files
            .binaries
            .iter()
            .all(|t| t.keep.binary.starts_with(&paths.keep_root))
    );
}

#[test]
fn an_ntdll_so_cuvee_0_4_hid_reads_as_hidden_and_shows_again() {
    let install = Install::new();
    // As 0.4.0 left it: the entry renamed and signed ad hoc, the shipped
    // file kept.
    let hidden = ntdll(b"XINELOADER");
    put(&install.files.ntdlls[0].installed, &hidden);
    put(&install.files.ntdlls[0].keep, &ntdll(NAME));
    install.signer.contents.lock().unwrap().push(hidden);
    let now = status(&install.files, &install.signer);
    assert_eq!(now.files[0].after, FileState::Patched, "{now:#?}");
    let shown = install.set(false);
    assert_eq!(shown.files[0].after, FileState::Original, "{shown:#?}");
    assert_eq!(
        fs::read(&install.files.ntdlls[0].installed).unwrap(),
        ntdll(NAME)
    );
}
