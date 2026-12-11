//! Installs into made-up CrossOver bundles in temporary folders, from
//! made-up payloads: DLLs built byte by byte, a D3DMetal that is a small
//! Mach-O with one identity site found by its bytes, and throwaway chains.
//! The vendor's signature on DLLs is a made-up foreign chain's.

use std::cell::RefCell;

use tempfile::TempDir;

use super::testing::*;
use super::*;
use crate::patch::{Locator, Site};
use crate::pattern::Pattern;
use crate::signing::testing::identity;
use crate::testing::tempdir;

const VERSION: &str = "27.0.0.1";
/// Versions of Apple's releases, as the listing writes them.
const RELEASE: &str = "9.0";
const OTHER_RELEASE: &str = "8.0";

fn version(text: &str) -> GptkVersion {
    GptkVersion::parse(text).unwrap()
}
struct Fixture {
    _tmp: TempDir,
    paths: Paths,
    install: CrossOverInstall,
    image: PathBuf,
}

fn fixture() -> Fixture {
    let tmp = tempdir();
    let app = tmp.path().join("Applications/CrossOver.app");
    let wine = app.join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix");
    fs::create_dir_all(&wine).unwrap();
    let paths = Paths::under_home(&tmp.path().join("home"));
    let install = CrossOverInstall {
        app,
        name: "CrossOver".into(),
        version: VERSION.into(),
        wine_unix_dir: Some(wine),
        wine_arm64_unix_dir: None,
        gptk: Vec::new(),
        dxmt_dir: None,
    };
    let image = tmp.path().join("image");
    Fixture {
        _tmp: tmp,
        paths,
        install,
        image,
    }
}

/// A verifier that accepts every framework, or refuses every one.
struct Apple(bool);

impl Verifier for Apple {
    fn verify_apple(&self, _: &Path) -> Result<(), String> {
        if self.0 {
            Ok(())
        } else {
            Err("made-up refusal".into())
        }
    }
}

/// codesign as far as these tests need: signing succeeds unless told to
/// fail, and every signature verifies.
struct Codesigner(bool);

impl Signer for Codesigner {
    fn sign(&self, _: &Path, _: Option<&str>) -> Result<(), String> {
        if self.0 {
            Ok(())
        } else {
            Err("made-up signing failure".into())
        }
    }

    fn verify(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
}

impl Fixture {
    fn dir(&self) -> PathBuf {
        current_dir(&self.install).unwrap()
    }

    fn existing(&self, gptk: &Gptk) -> &Self {
        gptk.write(&self.dir());
        self
    }

    fn payload(&self, gptk: &Gptk) -> Payload {
        let lib = self.image.join("redist/lib");
        let _ = fs::remove_dir_all(&self.image);
        gptk.write(&lib);
        Payload::open(&self.image, &Apple(true)).unwrap()
    }

    /// D3DMetal of a GPTK folder with the made-up site, kept where
    /// CrossOver's files are kept.
    fn target(&self, dir: &Path) -> Target {
        let binary = dir.join(IDENTITY_FILES[0]);
        let companion = dir.join(IDENTITY_FILES[1]);
        let kept = |file: &Path| {
            self.paths
                .originals(&self.install.name, &self.install.version)
                .join(file.strip_prefix(&self.install.app).unwrap())
        };
        Target {
            label: "D3DMetal".into(),
            keep: Files {
                binary: kept(&binary),
                companions: vec![kept(&companion)],
            },
            installed: Files {
                binary,
                companions: vec![companion],
            },
            sign_path: dir.join(EXTERNAL).join(FRAMEWORK),
            layouts: vec![vec![Site::new(
                "identity",
                Locator::Unique,
                Pattern::exact(ORIGINAL_SITE),
                IDENTITY_SITE.to_vec(),
                vec![],
            )]],
            legacy: vec![],
        }
    }

    fn kept_identity(&self) -> PathBuf {
        self.target(&self.dir()).keep.binary
    }

    /// Keeps `data` as D3DMetal's identity original, as the identity patch
    /// does.
    fn keep_identity_original(&self, data: &[u8]) {
        let kept = self.kept_identity();
        fs::create_dir_all(kept.parent().unwrap()).unwrap();
        fs::write(kept, data).unwrap();
    }

    fn run<T>(&self, signer: &dyn Signer, act: impl FnOnce(&Work) -> T) -> (T, Vec<String>) {
        let lines = RefCell::new(Vec::new());
        let log = |line: &str| lines.borrow_mut().push(line.to_owned());
        let target = |dir: &Path| Ok(self.target(dir));
        let work = Work {
            paths: &self.paths,
            install: &self.install,
            d3dmetal: &target,
            signer,
            log: &log,
        };
        let result = act(&work);
        (result, lines.into_inner())
    }

    fn install(&self, payload: &Payload, release: &str) -> (Result<Done, Stop>, Vec<String>) {
        self.run(&Codesigner(true), |work| {
            install(work, payload, &version(release), &Apple(true), identity())
        })
    }

    fn restore(&self) -> (Result<Done, Stop>, Vec<String>) {
        self.run(&Codesigner(true), restore)
    }

    fn installed_d3dmetal(&self) -> Vec<u8> {
        fs::read(self.dir().join(IDENTITY_FILES[0])).unwrap()
    }

    fn source(&self) -> GptkSource {
        let dir = self.dir();
        source(
            &self.paths,
            &self.install,
            &dir,
            &dlls(&dir, Some(identity().root())),
        )
    }

    fn kept_tree(&self) -> PathBuf {
        kept_dir(&self.paths, &self.install)
    }

    /// Everything under the library folder and the keep root, to show
    /// nothing changed.
    fn snapshot(&self) -> (Manifest, Option<Manifest>) {
        let lib = self.dir().parent().unwrap().to_path_buf();
        let keep = Manifest::of_tree(&self.paths.keep_root, None).ok();
        (Manifest::of_tree(&lib, None).unwrap(), keep)
    }
}

fn states(dir: &Path) -> Vec<(String, SignatureState)> {
    dlls(dir, Some(identity().root()))
        .into_iter()
        .map(|dll| (dll.label, dll.state))
        .collect()
}

#[test]
fn crossover_s_own_tree_is_kept_once_and_apple_s_goes_in_signed_with_the_identity() {
    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    let before = Manifest::of_tree(&f.dir(), None).unwrap();
    assert_eq!(f.source(), GptkSource::CodeWeavers);
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let (done, log) = f.install(&payload, RELEASE);
    assert_eq!(done, Ok(Done::Changed), "{log:?}");

    let kept = f.kept_tree();
    assert!(before.matches(&kept).unwrap());
    let record = Manifest::read(&kept_manifest(&f.paths, &f.install))
        .unwrap()
        .unwrap();
    assert_eq!(record.files, before.files);

    let dir = f.dir();
    let mut expected: Vec<(String, SignatureState)> = MODULES
        .iter()
        .map(|m| (format!("{m}.dll"), SignatureState::Ours))
        .collect();
    expected.push(("nvngx.dll".into(), SignatureState::Others));
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(states(&dir), expected);
    assert!(dir.join(WINE).join(UNIX_DIR).join("nvngx.so").exists());
    assert!(
        !dir.join(WINE)
            .join(UNIX_DIR)
            .join("nvngx-on-metalfx.so")
            .exists()
    );
    assert_eq!(f.installed_d3dmetal(), d3dmetal(IDENTITY_SITE, 2));
    assert_eq!(
        fs::read(f.kept_identity()).unwrap(),
        d3dmetal(ORIGINAL_SITE, 2)
    );
    assert_eq!(
        f.source(),
        GptkSource::Cuvee {
            release: RELEASE.into()
        }
    );
    assert!(!tree::incoming(&dir).exists());
    assert!(
        log.iter()
            .any(|l| l.starts_with("kept CrossOver's own GPTK")),
        "{log:?}"
    );
    assert_eq!(
        log.iter().filter(|l| l.ends_with(": signed")).count(),
        MODULES.len()
    );

    // A second install keeps the first original as it is.
    let again = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&again, OTHER_RELEASE).0, Ok(Done::Changed));
    assert!(before.matches(&kept).unwrap());
    assert_eq!(
        f.source(),
        GptkSource::Cuvee {
            release: OTHER_RELEASE.into()
        }
    );
}

#[test]
fn the_record_names_the_release_by_its_version_as_the_listing_writes_it() {
    let listed = crate::apple::gptk_releases(
        br#"{"resultCode":0,"downloads":[{"name":"Evaluation environment for Windows games 4.0 beta 3","dateModified":"11/30/26 18:19","files":[{"remotePath":"/Developer_Tools/Sample/Sample.dmg"}]}]}"#,
    )
    .unwrap()
    .remove(0);
    let f = fixture();
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let (done, _) = f.run(&Codesigner(true), |work| {
        install(work, &payload, &listed.version, &Apple(true), identity())
    });
    assert_eq!(done, Ok(Done::Changed));
    let stamped = GptkSource::Cuvee {
        release: "4.0 beta 3".into(),
    };
    assert_eq!(f.source(), stamped);
    let record = Manifest::read(&f.paths.installed_gptk(&f.install.name, &f.install.version))
        .unwrap()
        .unwrap();
    assert_eq!(record.release.as_deref(), Some("4.0 beta 3"));
}

#[test]
fn the_release_already_installed_goes_in_again_from_scratch() {
    let f = fixture();
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    let before = f.snapshot();
    let (done, lines) = f.install(&payload, RELEASE);
    assert_eq!(done, Ok(Done::Changed));
    // Built again beside it and swapped in; the kept original stays.
    assert!(
        lines.iter().any(|line| line.ends_with(": signed")),
        "{lines:?}"
    );
    assert_eq!(f.snapshot(), before);
    assert_eq!(
        f.source(),
        GptkSource::Cuvee {
            release: RELEASE.into()
        }
    );
}

#[test]
fn a_tree_that_is_not_crossover_s_own_is_replaced_without_keeping_it() {
    let earlier = |dir: &Path| fs::write(dir.join(STAMP), "Made-up 4.0\n").unwrap();
    let unsigned = |dir: &Path| {
        fs::write(
            dir.join(WINE).join(WINDOWS_DIR).join("dxgi.dll"),
            signed_dll(None, 9),
        )
        .unwrap();
    };
    type Case<'a> = (&'a dyn Fn(&Path), GptkSource);
    let cases: [Case; 2] = [
        (
            &earlier,
            GptkSource::EarlierTool {
                stamp: "Made-up 4.0".into(),
            },
        ),
        (
            &unsigned,
            GptkSource::Unrecognised {
                reason: "dxgi.dll is not signed".into(),
            },
        ),
    ];
    for (change, source) in cases {
        let f = fixture();
        f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
        change(&f.dir());
        assert_eq!(f.source(), source);
        let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
        assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
        assert!(!f.kept_tree().exists());
        assert!(!original_kept(&f.paths, &f.install));
    }
}

#[test]
fn a_crossover_without_gptk_gets_one() {
    let f = fixture();
    assert!(!f.dir().exists());
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    assert_eq!(f.installed_d3dmetal(), d3dmetal(IDENTITY_SITE, 2));
    assert!(!f.kept_tree().exists());
}

#[test]
fn an_identity_on_crossover_s_d3dmetal_is_kept_as_its_original_and_retired_for_the_new_build() {
    let f = fixture();
    f.existing(&Gptk::crossover(IDENTITY_SITE, 1));
    f.keep_identity_original(&d3dmetal(ORIGINAL_SITE, 1));
    let installed = f.installed_d3dmetal();
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let (done, log) = f.install(&payload, RELEASE);
    assert_eq!(done, Ok(Done::Changed), "{log:?}");
    let kept = fs::read(f.kept_tree().join(IDENTITY_FILES[0])).unwrap();
    assert_eq!(
        kept,
        d3dmetal(ORIGINAL_SITE, 1),
        "the true original is kept"
    );
    assert_ne!(kept, installed);
    assert_eq!(
        fs::read(f.kept_identity()).unwrap(),
        d3dmetal(ORIGINAL_SITE, 2)
    );
    assert!(
        log.iter().any(|l| l.ends_with(&format!(
            "no longer kept apart, {}",
            "since the kept GPTK holds the same file"
        ))),
        "{log:?}"
    );
    assert_eq!(f.installed_d3dmetal(), d3dmetal(IDENTITY_SITE, 2));
}

#[test]
fn another_build_s_identity_original_with_nowhere_else_to_live_refuses_and_changes_nothing() {
    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    fs::write(f.dir().join(STAMP), "Made-up").unwrap();
    f.keep_identity_original(&d3dmetal(ORIGINAL_SITE, 1));
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let before = f.snapshot();
    let (done, _) = f.install(&payload, RELEASE);
    let Err(Stop::Refused(reason)) = done else {
        panic!("{done:?}");
    };
    assert!(
        reason.contains("holds the original of another build"),
        "{reason}"
    );
    assert_eq!(f.snapshot(), before);
}

#[test]
fn crossover_s_tree_whose_original_cannot_be_found_is_refused_and_left_as_it_is() {
    let f = fixture();
    f.existing(&Gptk::crossover(IDENTITY_SITE, 1));
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let before = f.snapshot();
    let (done, _) = f.install(&payload, RELEASE);
    let Err(Stop::Refused(reason)) = done else {
        panic!("{done:?}");
    };
    assert!(
        reason.starts_with("CrossOver's own GPTK cannot be kept"),
        "{reason}"
    );
    assert_eq!(f.snapshot(), before);
}

#[test]
fn a_d3dmetal_without_sites_goes_in_without_the_identity() {
    let f = fixture();
    let payload = f.payload(&Gptk::image(UNKNOWN_SITE, 2));
    let (done, log) = f.install(&payload, RELEASE);
    assert_eq!(done, Ok(Done::Changed));
    assert_eq!(f.installed_d3dmetal(), d3dmetal(UNKNOWN_SITE, 2));
    assert!(
        log.iter()
            .any(|l| l.starts_with("D3DMetal: installed without the identity")),
        "{log:?}"
    );
}

#[test]
fn every_refusal_or_failure_while_building_leaves_the_old_tree_and_nothing_else() {
    let broken = |f: &Fixture| {
        let path = f.image.join("redist/lib/wine/x86_64-windows/dxgi.dll");
        let mut data = signed_dll(Some(identity()), 3);
        data[0x300] ^= 1;
        fs::write(path, data).unwrap();
    };
    type Case<'a> = (&'a dyn Fn(&Fixture), bool, bool, &'a str);
    let cases: [Case; 3] = [
        (&broken, true, true, "carries a broken signature"),
        (
            &|_| {},
            false,
            true,
            "does not carry Apple's signature after the copy",
        ),
        (&|_| {}, true, false, "made-up signing failure"),
    ];
    for (spoil, apple, signs, words) in cases {
        let f = fixture();
        f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
        fs::write(f.dir().join(STAMP), "Made-up").unwrap();
        let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
        spoil(&f);
        let before = f.snapshot();
        let (done, _) = f.run(&Codesigner(signs), |work| {
            install(work, &payload, &version(RELEASE), &Apple(apple), identity())
        });
        let reason = match done {
            Err(Stop::Refused(reason) | Stop::Failed(reason)) => reason,
            other => panic!("{words}: {other:?}"),
        };
        assert!(reason.contains(words), "{reason}");
        assert_eq!(f.snapshot(), before, "{words}");
    }
}

#[test]
fn what_an_interrupted_install_left_is_repaired_first() {
    let f = fixture();
    let dir = f.dir();
    let aside = dir.with_file_name("apple_gptk.cuvee-previous");
    Gptk::crossover(ORIGINAL_SITE, 1).write(&aside);
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let (done, log) = f.install(&payload, RELEASE);
    assert_eq!(done, Ok(Done::Changed));
    assert!(log[0].contains("put back the tree"), "{log:?}");
    assert!(
        f.kept_tree().exists(),
        "the tree put back was CrossOver's own"
    );
}

#[test]
fn restore_puts_crossover_s_own_tree_back_and_forgets_the_new_build_s_original() {
    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    let own = Manifest::of_tree(&f.dir(), None).unwrap();
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    assert!(f.kept_identity().exists());
    let (done, log) = f.restore();
    assert_eq!(done, Ok(Done::Changed), "{log:?}");
    assert!(own.matches(&f.dir()).unwrap());
    assert_eq!(f.source(), GptkSource::CodeWeavers);
    assert!(!f.paths.installed_gptk(&f.install.name, VERSION).exists());
    assert!(!f.kept_identity().exists());
    assert!(f.kept_tree().exists(), "the original stays kept");
    assert_eq!(
        f.restore().0,
        Ok(Done::Unchanged(
            "it already holds CrossOver's own GPTK".into()
        ))
    );
}

#[test]
fn restore_without_a_kept_tree_or_with_a_changed_one_is_refused() {
    let f = fixture();
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    let Err(Stop::Refused(reason)) = f.restore().0 else {
        panic!("restored without an original");
    };
    assert_eq!(
        reason,
        format!(
            "CrossOver {VERSION}'s own GPTK was never kept, so there is nothing to put back. Reinstalling CrossOver brings it back."
        )
    );

    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    fs::write(f.kept_tree().join("external/libd3dshared.dylib"), "changed").unwrap();
    let before = f.snapshot();
    let Err(Stop::Refused(reason)) = f.restore().0 else {
        panic!("restored a changed original");
    };
    assert!(reason.contains("has changed since it was kept"), "{reason}");
    assert_eq!(f.snapshot(), before);
}

#[test]
fn a_folder_s_kind_dlls_and_source_are_read_from_disk() {
    let f = fixture();
    let lib = f.dir().parent().unwrap().to_path_buf();
    assert_eq!(kind(&lib.join("apple_gptk")), GptkKind::Current);
    assert_eq!(kind(&lib.join("apple_gptk3")), GptkKind::Fallback);
    let dir = f.dir();
    assert_eq!(
        f.source(),
        GptkSource::Unrecognised {
            reason: "it holds no Windows DLLs in wine/x86_64-windows".into()
        }
    );
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    let windows = dir.join(WINE).join(WINDOWS_DIR);
    fs::write(windows.join("notes.txt"), "").unwrap();
    assert_eq!(dlls(&dir, None).len(), MODULES.len() + 1);
    assert!(dlls(&dir, None).windows(2).all(|w| w[0].label < w[1].label));
    let cases = [
        (
            signed_dll(Some(identity()), 5),
            "dxgi.dll is signed by Cuvee, but Cuvee has no record of installing this folder",
        ),
        (b"not a dll".to_vec(), "dxgi.dll's signature is broken"),
    ];
    for (data, reason) in cases {
        fs::write(windows.join("dxgi.dll"), data).unwrap();
        let GptkSource::Unrecognised { reason: read } = f.source() else {
            panic!("{reason}");
        };
        assert!(read.starts_with(reason), "{read}");
    }
}

#[test]
fn a_tree_cuvee_installed_reads_as_its_own_only_while_unchanged_but_for_the_identity() {
    let f = fixture();
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    let cuvee = GptkSource::Cuvee {
        release: RELEASE.into(),
    };
    fs::write(f.dir().join(IDENTITY_FILES[0]), d3dmetal(ORIGINAL_SITE, 2)).unwrap();
    assert_eq!(f.source(), cuvee, "the identity's files do not count");
    fs::write(f.dir().join("external/libd3dshared.dylib"), "changed").unwrap();
    assert!(matches!(f.source(), GptkSource::Unrecognised { .. }));
}

#[test]
fn the_current_folder_sits_beside_the_others_or_in_wine_s_library_folder() {
    let mut f = fixture();
    let lib = f.install.app.join("Contents/SharedSupport/CrossOver/lib");
    assert_eq!(current_dir(&f.install), Some(lib.join(CURRENT_DIR)));
    f.install.gptk = vec![GptkDir {
        dir: PathBuf::from("/x/lib64/apple_gptk3"),
        d3dmetal_version: None,
    }];
    assert_eq!(
        current_dir(&f.install),
        Some(PathBuf::from("/x/lib64/apple_gptk"))
    );
    f.install.gptk.clear();
    f.install.wine_unix_dir = None;
    assert_eq!(current_dir(&f.install), None);
    let Err(Stop::Refused(reason)) = f.restore().0 else {
        panic!("no library folder");
    };
    assert_eq!(
        reason,
        "CrossOver has no library folder to install GPTK into."
    );
}

#[test]
fn another_build_s_identity_original_refuses_before_crossover_s_tree_is_kept() {
    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    f.keep_identity_original(&d3dmetal(ORIGINAL_SITE, 3));
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let before = f.snapshot();
    let (done, _) = f.install(&payload, RELEASE);
    assert!(matches!(done, Err(Stop::Refused(_))), "{done:?}");
    assert_eq!(f.snapshot(), before);
    assert!(!f.kept_tree().exists());
}

#[test]
fn another_build_of_apple_s_replaces_the_one_cuvee_installed() {
    let f = fixture();
    let first = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&first, RELEASE).0, Ok(Done::Changed));
    let next = f.payload(&Gptk::image(ORIGINAL_SITE, 3));
    let (done, log) = f.install(&next, OTHER_RELEASE);
    assert_eq!(done, Ok(Done::Changed), "{log:?}");
    assert!(
        log.iter()
            .any(|l| l.ends_with(&format!("no longer kept apart, {}", "since it is the original of the Apple GPTK being replaced, which comes again with its download"))),
        "{log:?}"
    );
    assert_eq!(
        fs::read(f.kept_identity()).unwrap(),
        d3dmetal(ORIGINAL_SITE, 3)
    );
    assert_eq!(f.installed_d3dmetal(), d3dmetal(IDENTITY_SITE, 3));
}

#[test]
fn a_record_of_a_kept_tree_that_is_gone_is_no_kept_tree() {
    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    fs::remove_dir_all(f.kept_tree()).unwrap();
    let Err(Stop::Refused(reason)) = f.restore().0 else {
        panic!("restored a tree that is gone");
    };
    assert!(reason.contains("was never kept"), "{reason}");
}

/// CrossOver's own tree put back over the one Cuvee installed, with the
/// identity original of Cuvee's build still kept, as after CrossOver is
/// put back as it shipped while Cuvee's originals stay.
fn shipped_again_with_apple_s_original_kept() -> Fixture {
    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    fs::remove_dir_all(f.dir()).unwrap();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    assert_eq!(f.source(), GptkSource::CodeWeavers);
    assert_eq!(
        fs::read(f.kept_identity()).unwrap(),
        d3dmetal(ORIGINAL_SITE, 2)
    );
    f
}

#[test]
fn the_identity_after_the_install_finds_the_new_build_patched_and_its_original_kept() {
    let f = shipped_again_with_apple_s_original_kept();
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    let (done, log) = f.install(&payload, RELEASE);
    assert_eq!(done, Ok(Done::Changed), "{log:?}");
    let report = patch::apply(&f.target(&f.dir()), &Codesigner(true));
    assert_eq!(
        (report.before, report.after, report.outcome),
        (FileState::Patched, FileState::Patched, Outcome::Unchanged)
    );
    assert_eq!(f.installed_d3dmetal(), d3dmetal(IDENTITY_SITE, 2));
    assert_eq!(
        fs::read(f.kept_identity()).unwrap(),
        d3dmetal(ORIGINAL_SITE, 2)
    );
}

#[test]
fn the_identity_before_the_install_refuses_the_build_the_install_then_patches() {
    let f = shipped_again_with_apple_s_original_kept();
    let report = patch::apply(&f.target(&f.dir()), &Codesigner(true));
    let Outcome::Refused { reason } = report.outcome else {
        panic!("{report:?}");
    };
    assert!(
        reason.contains("holds the original of another build"),
        "{reason}"
    );
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    assert_eq!(
        patch::status(&f.target(&f.dir()), &Codesigner(true)).after,
        FileState::Patched
    );
}

#[test]
fn putting_crossover_s_tree_back_says_why_apple_s_original_goes() {
    let f = fixture();
    f.existing(&Gptk::crossover(ORIGINAL_SITE, 1));
    let payload = f.payload(&Gptk::image(ORIGINAL_SITE, 2));
    assert_eq!(f.install(&payload, RELEASE).0, Ok(Done::Changed));
    let (done, log) = f.restore();
    assert_eq!(done, Ok(Done::Changed), "{log:?}");
    assert_eq!(f.installed_d3dmetal(), d3dmetal(ORIGINAL_SITE, 1));
    assert!(!f.kept_identity().exists());
    assert!(
        log.iter()
            .any(|l| l.ends_with(&format!("no longer kept apart, {}", "since it is the original of the Apple GPTK being replaced, which comes again with its download"))),
        "{log:?}"
    );
}
