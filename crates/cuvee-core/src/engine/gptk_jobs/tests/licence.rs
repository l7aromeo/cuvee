//! Apple's licence in the GPTK image: read without attaching it, asked for
//! once per build, and no image attached whose licence the user has not
//! agreed to. Every licence here is made up, written into the made-up
//! image's resources.

use super::*;
use crate::udif::testing::{MADE_UP_RTF, with_licence, with_resources};
use crate::udif::{Licence, UdifError};

/// The made-up image with a made-up licence, as Apple's carries one.
fn licensed() -> Vec<u8> {
    with_licence(&image(), MADE_UP_RTF)
}

/// The made-up image with a licence other than [`licensed`]'s: another
/// build of the same release.
fn relicensed() -> Vec<u8> {
    with_licence(
        &image(),
        b"{\\rtf1\\ansi Another made-up licence, of another build.\\par}",
    )
}

/// What `licensed` asks for until the user agrees.
fn asks(image: &[u8], rtf: &[u8]) -> GptkLicence {
    GptkLicence::Asks {
        build: crate::digest::sha256_hex(image),
        licence: Licence { rtf: rtf.to_vec() },
    }
}

/// Whether an image was ever attached. Both attach calls of an install
/// pass the paths' mounts folder, and `Attached::attach` makes that folder
/// first, before hdiutil runs, so an attach that was tried leaves it even
/// when hdiutil fails. Counting calls would need a seam in `dmg` that only
/// tests use. The made-up images are not real volumes either: an attach
/// would fail as an attach error, never as the licence refusal these
/// tests expect.
fn never_attached(f: &Fixture) -> bool {
    !f.paths.mounts().exists()
}

fn refused_for_licence(result: Result<GptkJobReport>) {
    match result {
        Err(Error::LicenceNotAgreed { version }) => assert_eq!(version, "9.0"),
        other => panic!("expected the licence to stop the job, got {other:?}"),
    }
}

/// Fetches `release()`, as the app does before it asks.
fn fetch(engine: &Engine) -> Result<GptkLicence> {
    engine.fetch_gptk(
        &release(),
        &mut Fixture::cookies(),
        &Recorder::default(),
        &CancelToken::new(),
    )
}

#[test]
fn a_downloaded_image_whose_licence_is_not_agreed_to_is_kept_and_never_attached() {
    let f = fixture_with(licensed());
    let app = f.app("CrossOver");
    let before = Manifest::of_tree(&app, None).unwrap();
    let engine = f.engine();
    let sink = Recorder::default();
    refused_for_licence(f.install(
        &engine,
        std::slice::from_ref(&app),
        &sink,
        &CancelToken::new(),
    ));
    assert!(never_attached(&f));
    assert_eq!(Manifest::of_tree(&app, None).unwrap(), before);
    assert_eq!(
        *sink.steps.borrow(),
        [signing::KEYCHAIN_STEP, "Downloading GPTK"]
    );
    // Kept, so the app shows the licence without downloading it again.
    assert_eq!(fs::read(kept_image(&f)).unwrap(), licensed());
    assert!(!f.paths.downloads().join(IMAGE_NAME).exists());
    assert_eq!(
        engine.gptk_licence(&release()).unwrap(),
        asks(&licensed(), MADE_UP_RTF)
    );
}

#[test]
fn once_agreed_to_the_kept_image_installs_without_a_second_download() {
    let f = fixture_with(licensed());
    let app = f.app("CrossOver");
    let engine = f.engine();
    let GptkLicence::Asks { build, .. } = fetch(&engine).unwrap() else {
        panic!("the licence was not asked for");
    };
    engine.agree_gptk_licence(&release(), &build).unwrap();
    assert_eq!(
        engine.gptk_licence(&release()).unwrap(),
        GptkLicence::Agreed
    );
    let sink = Recorder::default();
    let report = f
        .install(&engine, &[app], &sink, &CancelToken::new())
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done], "{:?}", sink.lines);
    assert_eq!(image_downloads(&f), 1);
    // Agreeing is kept across launches, in Cuvee's own folder.
    assert_eq!(
        Engine::new(f.paths.clone())
            .gptk_licence(&release())
            .unwrap(),
        GptkLicence::Agreed
    );
}

#[test]
fn a_kept_image_whose_licence_is_not_agreed_to_is_never_attached_and_stays() {
    let f = fixture();
    let app = f.app("CrossOver");
    let engine = f.engine();
    let staged = f.tmp.path().join("staged.dmg");
    fs::write(&staged, licensed()).unwrap();
    engine.keep_gptk(&release(), &staged).unwrap();
    let sink = Recorder::default();
    refused_for_licence(f.install(&engine, &[app], &sink, &CancelToken::new()));
    assert!(never_attached(&f));
    assert_eq!(image_downloads(&f), 0);
    assert_eq!(fs::read(kept_image(&f)).unwrap(), licensed());
    assert_eq!(
        *sink.steps.borrow(),
        [signing::KEYCHAIN_STEP, "Checking GPTK"]
    );
}

#[test]
fn another_build_of_the_same_release_asks_again() {
    let f = fixture_with(licensed());
    let app = f.app("CrossOver");
    let engine = f.engine();
    let GptkLicence::Asks { build, .. } = fetch(&engine).unwrap() else {
        panic!("the licence was not asked for");
    };
    engine.agree_gptk_licence(&release(), &build).unwrap();
    // Apple serves the same version again, with other bytes.
    let staged = f.tmp.path().join("staged.dmg");
    fs::write(&staged, relicensed()).unwrap();
    engine.keep_gptk(&release(), &staged).unwrap();
    let rtf = b"{\\rtf1\\ansi Another made-up licence, of another build.\\par}";
    assert_eq!(
        engine.gptk_licence(&release()).unwrap(),
        asks(&relicensed(), rtf)
    );
    refused_for_licence(f.install(&engine, &[app], &Recorder::default(), &CancelToken::new()));
    assert!(never_attached(&f));
}

#[test]
fn fetching_downloads_once_and_attaches_nothing() {
    let f = fixture_with(licensed());
    let engine = f.engine();
    assert_eq!(
        engine.gptk_licence(&release()).unwrap(),
        GptkLicence::NotKept
    );
    let sink = Recorder::default();
    let fetched = engine
        .fetch_gptk(
            &release(),
            &mut Fixture::cookies(),
            &sink,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(fetched, asks(&licensed(), MADE_UP_RTF));
    assert_eq!(*sink.steps.borrow(), ["Downloading GPTK"]);
    assert!(!sink.progress.borrow().is_empty());
    assert_eq!(fetch(&engine).unwrap(), fetched);
    assert_eq!(image_downloads(&f), 1);
    assert!(never_attached(&f));
    assert!(engine.is_gptk_kept(&release()));
}

#[test]
fn an_image_without_a_licence_asks_nothing() {
    let f = fixture();
    let engine = f.engine();
    assert_eq!(fetch(&engine).unwrap(), GptkLicence::Unlicensed);
    assert!(never_attached(&f));
    let app = f.app("CrossOver");
    let report = f
        .install(&engine, &[app], &Recorder::default(), &CancelToken::new())
        .unwrap();
    assert_eq!(outcomes(&report), [TargetOutcome::Done]);
}

#[test]
fn a_licence_that_cannot_be_read_stops_the_install_before_any_attach() {
    // A table of languages, but no text for any of them.
    let unreadable = with_resources(
        &image(),
        &[("LPic", 5000, vec![0, 0, 0, 1, 0, 0, 0, 0, 0, 0])],
    );
    let unreadable_licence = |result: Result<GptkLicence>| match result {
        Err(Error::Udif(UdifError::Licence { .. })) => {}
        other => panic!("expected an unreadable licence, got {other:?}"),
    };
    let f = fixture_with(unreadable);
    let engine = f.engine();
    unreadable_licence(fetch(&engine));
    unreadable_licence(engine.gptk_licence(&release()));
    let app = f.app("CrossOver");
    match f.install(&engine, &[app], &Recorder::default(), &CancelToken::new()) {
        Err(Error::Udif(UdifError::Licence { .. })) => {}
        other => panic!("expected an unreadable licence, got {other:?}"),
    }
    assert!(never_attached(&f));
    // It is what Apple served, so it stays kept.
    assert!(engine.is_gptk_kept(&release()));
}

#[test]
fn a_fresh_download_whose_licence_cannot_be_read_installs_nothing() {
    let unreadable = with_resources(&image(), &[("LPic", 5000, vec![0, 0, 0, 1])]);
    let f = fixture_with(unreadable);
    let app = f.app("CrossOver");
    let engine = f.engine();
    match f.install(&engine, &[app], &Recorder::default(), &CancelToken::new()) {
        Err(Error::Udif(UdifError::Licence { .. })) => {}
        other => panic!("expected an unreadable licence, got {other:?}"),
    }
    assert!(never_attached(&f));
}

#[test]
fn fetching_needs_room_for_the_image_and_starts_on_no_cancel() {
    let f = fixture_with(licensed());
    let engine = f.engine();
    let full = |_: &Path| Some((1, IMAGE_BYTES - 1));
    match engine.fetch_gptk_with(
        &release(),
        &mut Fixture::cookies(),
        &Recorder::default(),
        &CancelToken::new(),
        full,
    ) {
        Err(Error::Blocked { reasons }) => assert_eq!(
            reasons,
            [Blocker::NotEnoughSpace {
                path: f.paths.downloads(),
                needed: IMAGE_BYTES,
                available: IMAGE_BYTES - 1,
            }]
        ),
        other => panic!("expected no room, got {other:?}"),
    }
    let room = |_: &Path| Some((1, IMAGE_BYTES));
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(matches!(
        engine.fetch_gptk_with(
            &release(),
            &mut Fixture::cookies(),
            &Recorder::default(),
            &cancel,
            room,
        ),
        Err(Error::Cancelled)
    ));
    assert!(f.server.seen().is_empty());
    assert!(!engine.is_gptk_kept(&release()));
}

#[test]
fn a_release_with_no_name_to_keep_it_under_is_not_fetched() {
    let f = fixture_with(licensed());
    let engine = f.engine();
    let result = engine.fetch_gptk(
        &release_at("/Developer_Tools/x/.hidden.dmg"),
        &mut Fixture::cookies(),
        &Recorder::default(),
        &CancelToken::new(),
    );
    assert!(
        matches!(&result, Err(Error::Io { source, .. }) if source.to_string() == words::NO_KEPT_NAME),
        "{result:?}"
    );
    assert!(f.server.seen().is_empty());
}

#[test]
fn a_kept_file_that_is_no_disk_image_reads_as_not_kept_and_is_fetched_again() {
    let f = fixture_with(licensed());
    let engine = f.engine();
    fetch(&engine).unwrap();
    fs::write(kept_image(&f), b"not a disk image").unwrap();
    record_as_is(&kept_image(&f));
    assert_eq!(
        engine.gptk_licence(&release()).unwrap(),
        GptkLicence::NotKept
    );
    assert_eq!(fetch(&engine).unwrap(), asks(&licensed(), MADE_UP_RTF));
    assert_eq!(image_downloads(&f), 2);
    assert_eq!(fs::read(kept_image(&f)).unwrap(), licensed());
    assert!(never_attached(&f));
}
