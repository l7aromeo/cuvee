//! The GPTK jobs: Apple's image downloaded once and installed into each
//! CrossOver named, then into each bottle named; or all of it put back.
//!
//! The rules, each tested in `gptk_jobs::tests`:
//!
//! 1. A job with nothing named is an error: it names a CrossOver or a
//!    bottle. An install that names bottles alone downloads nothing, asks
//!    nothing of Apple and needs no key store. Everything named is checked before
//!    anything is downloaded or touched: each path must be a CrossOver app
//!    or a bottle, none may be running or awaiting its first launch, every folder written to must
//!    be writable and every volume must have room. Installing into a
//!    CrossOver also needs a key store. While a bottle is to change, no CrossOver found or named
//!    may be running: ps cannot tell which bottle a Wine serves, and Wine
//!    writes user.reg back when it stops.
//! 2. A cancel is seen between steps, never inside one. With nothing
//!    changed yet, the job is [`Error::Cancelled`]; once something changed,
//!    the report says which changed and which were left.
//! 3. The image is detached on every way out. One downloaded, attached and
//!    opened without fault, with no cancel by then, is kept for reuse (see
//!    [`crate::downloads`]); any other is deleted. A cancel that comes
//!    later, during the installs, still keeps it. A kept image is used only
//!    once it is the size and SHA-256 recorded when it was kept, ends in a
//!    UDIF trailer, attaches with hdiutil's checksums checked and its
//!    payload passes the signature checks a downloaded one does; one that
//!    fails is removed and downloaded again, saying so. An image ejected
//!    while it is checked stops the job, saying so, and a kept one stays
//!    kept.
//! 4. Each install and each bottle gets one outcome and is read again from
//!    disk after.
//! 5. A bottle gets Cuvee's root, then GPTK's NVIDIA DLLs, from the
//!    CrossOver the job names as its source: the CrossOver whose page it
//!    was picked on, as every CrossOver runs the same bottles. The source
//!    is read once the job's installs are done, so one installed into in
//!    the same job serves; one named only as the source is not installed
//!    into. A source that does not hold Cuvee's GPTK by then leaves the
//!    bottle alone, naming it; no other CrossOver serves instead. A source
//!    that is no CrossOver is refused before anything starts. Earlier roots of Cuvee's are taken out. Then
//!    DLSS is turned on as CrossOver's own setting does it:
//!    D3DM_ENABLE_METALFX and DXMT_ENABLE_NVEXT, each where the bottle does
//!    not set it, noted as relied on by this step. Below macOS 26 both are
//!    left alone, saying why.
//! 6. An install leaves a DXMT bottle alone whole: the DXMT job puts
//!    DXMT's DLLs into it.
//! 7. Restore puts back what GPTK's copies replaced, whatever the bottle
//!    runs games with by then, leaving DXMT's, then takes out Cuvee's
//!    roots once no DLL in the bottle is Cuvee's copy.
//!    It takes out each DLSS switch this step added once no other step
//!    relies on it; a value the bottle sets itself stays.
//! 8. An image that carries a licence is attached only once the user has
//!    agreed to that build's licence (see [`crate::gptk::licence`]); the
//!    licence is read from the image's resources, never by attaching it.
//!    One not agreed to ends the job before anything changes, and a
//!    downloaded one is kept first, so the app shows its licence without
//!    downloading it again.

use crate::fsx::fs;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use x509_cert::Certificate;

use super::{Engine, log_files, unsupported};
use crate::apple::{AppleCookies, GptkRelease};
use crate::bottle::{self, Backend, Bottle, METALFX, NVIDIA_EXTENSION, Switch, SwitchStep};
use crate::certstore::RootTrust;
use crate::crossover::{self, CrossOverInstall, GptkDir};
use crate::digest;
use crate::dmg::{self, Attached};
use crate::downloads::{Found, Kind, Shelf};
use crate::error::{Blocker, Error, Result, io_at};
use crate::gptk::install::{self, Done, GptkKind, GptkSource, Stop, Work};
use crate::gptk::licence::{Agreements, GptkLicence};
use crate::gptk::mirror::{self, Copier, MIRRORED, Mirror};
use crate::gptk::{Payload, PayloadError, tree};
use crate::gptk_words as words;
use crate::identity::{Card, GpuIdentity};
use crate::jobs::{
    self, CancelToken, GptkBottleResult, GptkBottles, GptkInstallResult, GptkJobReport, JobSink,
    TargetOutcome,
};
use crate::net::{self, Download};
use crate::paths::Paths;
use crate::report::{FileReport, FileState};
use crate::runner::{Arch, RunnerKind};
use crate::signing::{self, SigningError};
use crate::udif::{self, UdifError, is_udif};

/// Bytes one GPTK tree takes, with room to grow: 4.0 beta 4's, whose
/// D3DMetal is universal, measures 139 MB with the CrossArchitecture tree
/// beside it, which is under 1 MB and on the same volume.
const TREE_BYTES: u64 = 200_000_000;
/// Bytes Apple's image takes. It holds one tree, compressed, so a tree's
/// room is enough.
const IMAGE_BYTES: u64 = TREE_BYTES;
/// The name the image is downloaded under, whatever the release.
const IMAGE_NAME: &str = "GPTK.dmg";
/// A bottle's per-user registry, holding its trusted roots.
const USER_REG: &str = "user.reg";
/// In a bottle's keep folder, the thumbprints of the roots Cuvee added,
/// which any feature's DLLs may need.
const CA_RECORD: &str = "ca.added";
/// In a bottle's keep folder, the mirror's: what GPTK's and DXMT's copies
/// replaced, and the record of who wrote each. Both write DLLs of the same
/// names, so they share it.
const MIRROR_KEEP: &str = "mirror";
/// Why restore leaves the root in a bottle whose DLL it could not put back.
pub(super) const KEPT_FOR_DLLS: &str =
    "kept, because a DLL in the bottle is still Cuvee's copy, which needs it";
/// Why install leaves the DLLs of a bottle that does not trust the root.
pub(super) const NOT_TRUSTED: &str =
    "left as it was, because the bottle does not trust Cuvee's root";
/// Why a bottle named alone is left alone when Cuvee's root, which its
/// DLLs are signed with, cannot be read.
const NO_ROOT: &str = "Cuvee's signing root could not be read, so it was left as it was.";
/// The first macOS on which CrossOver turns D3DM_ENABLE_METALFX on. Its
/// DLSS setting checks Python's mac_ver against 16, which is macOS 26
/// under SYSTEM_VERSION_COMPAT; below it CrossOver keeps D3DMetal's DLSS
/// off, and so does Cuvee.
pub(crate) const METALFX_MACOS: u32 = 26;
/// Why a bottle step leaves D3DMetal's DLSS switches alone below
/// [`METALFX_MACOS`].
pub(crate) const DLSS_NEEDS_MACOS: &str = "DLSS needs macOS 26; CrossOver keeps it off here.";
/// Why a bottle step leaves them alone when the version cannot be read.
const DLSS_MACOS_UNKNOWN: &str =
    "DLSS needs macOS 26, and this Mac's version could not be read, so it was left off.";
/// In a bottle's keep folder, the notes that its DXMT_ENABLE_NVEXT and its
/// D3DM_ENABLE_METALFX are Cuvee's, each naming the steps that rely on it.
pub(super) const NVEXT_RECORD: &str = "nvext.added";
pub(super) const METALFX_RECORD: &str = "metalfx.added";

/// The error of an install of `release` whose licence the user has not
/// agreed to.
fn not_agreed(release: &GptkRelease) -> Error {
    Error::LicenceNotAgreed {
        version: release.version.to_string(),
    }
}

/// The name `release`'s image is kept under: its file's name on Apple's
/// host without the extension. `None` for a file named like a hidden one,
/// whose folder the shelf would take for an unfinished keep.
fn kept_name(release: &GptkRelease) -> Option<String> {
    Path::new(&release.remote_path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.starts_with('.'))
        .map(str::to_owned)
}

/// The downloaded image, deleted when the job is done with it unless it
/// was kept for reuse.
struct Image(PathBuf);

impl Drop for Image {
    fn drop(&mut self) {
        // Nobody to report to here; a leftover is replaced by the next
        // download.
        let _ = fs::remove_file(&self.0);
    }
}

impl Engine {
    /// Whether `release`'s image is kept for reuse, so an install of it
    /// downloads nothing. A look that changes nothing; the checksum is
    /// checked when the install reuses it.
    pub fn is_gptk_kept(&self, release: &GptkRelease) -> bool {
        kept_name(release)
            .is_some_and(|name| Shelf::new(&self.paths, Kind::Gptk).holds(&name, None))
    }

    /// Where `release`'s build stands with its licence, read from the kept
    /// image's resources without attaching it. A look that changes nothing:
    /// the image is taken to be the checksum recorded when it was kept,
    /// which an install checks before it uses it. A kept file that is no
    /// disk image reads as not kept: an install or a fetch downloads it
    /// again, as rule 3 says.
    pub fn gptk_licence(&self, release: &GptkRelease) -> Result<GptkLicence> {
        let shelf = Shelf::new(&self.paths, Kind::Gptk);
        let kept = kept_name(release)
            .filter(|name| shelf.holds(name, None))
            .and_then(|name| shelf.recorded(&name, IMAGE_NAME));
        match kept {
            Some((image, build)) => match self.licence_of(&image, build) {
                Err(Error::Udif(UdifError::NotImage { .. })) => Ok(GptkLicence::NotKept),
                read => read,
            },
            None => Ok(GptkLicence::NotKept),
        }
    }

    /// Records that the user agreed to the licence of `release`'s build
    /// `build`, the SHA-256 [`Engine::gptk_licence`] gave with it. Only the
    /// user's own answer may call this.
    pub fn agree_gptk_licence(&self, release: &GptkRelease, build: &str) -> Result<()> {
        Agreements::new(&self.paths).agree(build, &release.version.to_string())
    }

    /// Downloads `release`'s image with `cookies` and keeps it, without
    /// attaching it, so its licence can be shown before any install; then
    /// where its build stands, as [`Engine::gptk_licence`] says. An image
    /// kept already is not downloaded again. `cookies` come back as Apple
    /// left them.
    pub fn fetch_gptk(
        &self,
        release: &GptkRelease,
        cookies: &mut AppleCookies,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<GptkLicence> {
        self.fetch_gptk_with(release, cookies, sink, cancel, free_space)
    }

    /// [`Engine::fetch_gptk`], with each volume's free space read by
    /// `volume`.
    fn fetch_gptk_with(
        &self,
        release: &GptkRelease,
        cookies: &mut AppleCookies,
        sink: &dyn JobSink,
        cancel: &CancelToken,
        volume: impl Fn(&Path) -> Option<(u64, u64)>,
    ) -> Result<GptkLicence> {
        let name = kept_name(release).ok_or_else(|| {
            io_at(Path::new(&release.remote_path))(std::io::Error::other(words::NO_KEPT_NAME))
        })?;
        match self.gptk_licence(release)? {
            GptkLicence::NotKept => {}
            known => return Ok(known),
        }
        let reasons = space_blockers(&[(self.paths.downloads(), IMAGE_BYTES)], volume);
        if !reasons.is_empty() {
            return Err(Error::Blocked { reasons });
        }
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let image = Image(self.paths.downloads().join(IMAGE_NAME));
        self.download_image(release, cookies, &image.0, sink, cancel)?;
        // Replaces a kept file that was no disk image.
        Shelf::new(&self.paths, Kind::Gptk).keep(&name, &[(&image.0, IMAGE_NAME)])?;
        self.gptk_licence(release)
    }

    /// Where the build `build` of the image at `image` stands with its
    /// licence.
    fn licence_of(&self, image: &Path, build: String) -> Result<GptkLicence> {
        Ok(match udif::licence(image)? {
            None => GptkLicence::Unlicensed,
            Some(_) if Agreements::new(&self.paths).has(&build) => GptkLicence::Agreed,
            Some(licence) => GptkLicence::Asks { build, licence },
        })
    }

    /// Downloads Apple's `release` with `cookies` and installs it into each
    /// CrossOver at `apps`, its D3DMetal made to report the card named with
    /// it, then into each bottle `bottles` names, from its source. `cookies`
    /// come back as Apple left them. With bottles alone, `release` and
    /// `cookies` go unused, as in [`Engine::install_gptk_bottles_alone`]. The
    /// rules are in this module's documentation.
    pub fn install_gptk(
        &self,
        apps: &[(PathBuf, Card)],
        bottles: Option<GptkBottles<'_>>,
        release: &GptkRelease,
        cookies: &mut AppleCookies,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<GptkJobReport> {
        let bottles = bottles.filter(|named| !named.bottles.is_empty());
        if apps.is_empty() {
            return match bottles {
                Some(bottles) => self.install_gptk_bottles_alone(bottles, sink, cancel),
                None => Err(Error::NothingNamed),
            };
        }
        let source = bottles
            .map(|named| self.gptk_source(named.source))
            .transpose()?;
        let bottles = bottles.map_or(&[][..], |named| named.bottles);
        let store = self.key_store.as_deref().ok_or_else(|| {
            Error::Signing(SigningError::KeyStore("no key store was given".into()))
        })?;
        let paths: Vec<PathBuf> = apps.iter().map(|(app, _)| app.clone()).collect();
        let (installs, bottles) = self.prepare_gptk(&paths, bottles, Purpose::Install)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        sink.step(words::KEYCHAIN_STEP);
        let chain = self.signing_chain(store, sink)?;
        let mounts = self.paths.mounts();
        for mount in dmg::sweep(&mounts)? {
            sink.log(&words::detached_left_over(&mount.display().to_string()));
        }
        let shelf = Shelf::new(&self.paths, Kind::Gptk);
        let entry = kept_name(release);
        let image = Image(self.paths.downloads().join(IMAGE_NAME));
        let kept = match entry.as_deref() {
            Some(name) => self.kept_image(&shelf, name, release, &mounts, sink)?,
            None => None,
        };
        let fresh = kept.is_none();
        let (attached, payload) = match kept {
            Some(opened) => opened,
            None => {
                self.download_image(release, cookies, &image.0, sink, cancel)?;
                if udif::licence(&image.0)?.is_some() {
                    let build = digest::sha256_file_hex(&image.0).map_err(io_at(&image.0))?;
                    if !Agreements::new(&self.paths).has(&build) {
                        // Kept, so the licence is shown without a second
                        // download; reuse checks it again first.
                        if let Some(name) = &entry
                            && let Err(error) = shelf.keep(name, &[(&image.0, IMAGE_NAME)])
                        {
                            sink.log(&words::not_kept(
                                &release.version.to_string(),
                                &error.to_string(),
                            ));
                        }
                        return Err(not_agreed(release));
                    }
                }
                sink.step(words::CHECKING);
                let attached = Attached::attach(&image.0, &mounts)?;
                let payload = Payload::open_attached(&attached, self.verifier.as_ref())?;
                (attached, payload)
            }
        };
        // Kept only when it came down whole and passed its checks before
        // any cancel.
        let keeps = fresh && !cancel.is_cancelled();
        let mut installs_done = Vec::new();
        let mut changed = false;
        for (install, (_, card)) in installs.iter().zip(apps) {
            let outcome = if cancel.is_cancelled() {
                let reason = words::CANCELLED_BEFORE_INSTALL;
                sink.log(&words::crossover_line(&install.name, reason));
                TargetOutcome::Cancelled {
                    reason: reason.into(),
                }
            } else {
                sink.step(&words::installing_into(&install.name));
                let identity = RunnerKind::CrossOver.identity(*card);
                let done = self.with_work(install, identity, sink, |work| {
                    install::install(
                        work,
                        &payload,
                        &release.version,
                        self.verifier.as_ref(),
                        &chain,
                    )
                });
                outcome_of(done, &install.name, sink)
            };
            changed |= outcome == TargetOutcome::Done;
            installs_done.push(self.gptk_result(install, outcome, sink));
        }
        if let Err(e) = attached.detach() {
            sink.log(&e.to_string());
        }
        // An image that opened and passed its checks is kept for the next
        // install; one from the shelf is there already.
        if let (true, Some(name)) = (keeps, &entry)
            && let Err(error) = shelf.keep(name, &[(&image.0, IMAGE_NAME)])
        {
            sink.log(&words::not_kept(
                &release.version.to_string(),
                &error.to_string(),
            ));
        }
        for line in shelf.left_behind() {
            sink.log(&line);
        }
        // Read again from disk: a source left with Cuvee's GPTK of an
        // earlier run serves as well as one that took it now. Bottles always
        // come with their source.
        let bottles_done = match &source {
            Some(source) => {
                let gptk = self.serving_gptk(source, Some(chain.root()));
                self.install_gptk_bottles(&bottles, source, gptk, Some(chain.root()), sink, cancel)
            }
            None => Vec::new(),
        };
        finished(installs_done, bottles_done, changed, cancel)
    }

    /// Puts Cuvee's GPTK into each bottle `bottles` names, from its source
    /// CrossOver, without a download or a change to that CrossOver. Nothing
    /// asks Apple, so no release or sign-in is needed.
    pub fn install_gptk_bottles_alone(
        &self,
        bottles: GptkBottles<'_>,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<GptkJobReport> {
        if bottles.bottles.is_empty() {
            return Err(Error::NothingNamed);
        }
        let source = self.gptk_source(bottles.source)?;
        let (_, bottles) = self.prepare_gptk(&[], bottles.bottles, Purpose::Copy)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let root = signing::kept_root(&self.paths.signing());
        let gptk = self.serving_gptk(&source, root.as_ref());
        let bottles =
            self.install_gptk_bottles(&bottles, &source, gptk, root.as_ref(), sink, cancel);
        finished(Vec::new(), bottles, false, cancel)
    }

    /// The CrossOver at `path`, which a job's bottles take GPTK from; an
    /// error when it is not one Cuvee may touch or not a CrossOver.
    fn gptk_source(&self, path: &Path) -> Result<CrossOverInstall> {
        self.admit(std::iter::once(path))?;
        crossover::inspect(path).map_err(|e| match e {
            Error::NotCrossOver { path, why } => Error::NotRunner { path, why },
            e => e,
        })
    }

    /// The GPTK folder of `source`, read from disk now, when it holds
    /// Cuvee's GPTK; else why the bottles cannot take it.
    fn serving_gptk(
        &self,
        source: &CrossOverInstall,
        root: Option<&Certificate>,
    ) -> std::result::Result<PathBuf, String> {
        install::current_dir(source)
            .filter(|dir| {
                let dlls = install::dlls(dir, root);
                matches!(
                    install::source(&self.paths, source, dir, &dlls),
                    GptkSource::Cuvee { .. }
                )
            })
            .ok_or_else(|| words::install_into_first(&source.name))
    }

    /// Puts the GPTK in `gptk`, the GPTK folder of `source`, into each of
    /// `bottles`, or says why not. An Arm bottle takes the Arm DLLs, and
    /// only from a CrossOver that loads D3DMetal in Arm bottles.
    fn install_gptk_bottles(
        &self,
        bottles: &[Bottle],
        source: &CrossOverInstall,
        gptk: std::result::Result<PathBuf, String>,
        root: Option<&Certificate>,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Vec<GptkBottleResult> {
        let arm = source.d3dmetal_in_arm();
        bottles
            .iter()
            .map(|bottle| {
                let gate = if cancel.is_cancelled() {
                    Err(TargetOutcome::Cancelled {
                        reason: words::CANCELLED_BEFORE_BOTTLE.into(),
                    })
                } else if let Some(reason) = left_alone(bottle, arm) {
                    Err(TargetOutcome::refused(reason))
                } else {
                    match (&gptk, root) {
                        (Err(reason), _) => Err(TargetOutcome::refused(reason.clone())),
                        (Ok(_), None) => Err(TargetOutcome::refused(NO_ROOT)),
                        (Ok(gptk), Some(_))
                            if bottle.arch == Arch::Arm && !mirror::serves_arm(gptk) =>
                        {
                            Err(TargetOutcome::refused(words::no_arm_files(
                                &bottle.name,
                                &source.name,
                            )))
                        }
                        (Ok(gptk), Some(root)) => Ok((gptk, root)),
                    }
                };
                let step = words::putting_into(&bottle.name);
                self.gptk_bottle_step(
                    bottle,
                    &step,
                    gate,
                    root,
                    sink,
                    |(gptk, root), trust, mirror| {
                        let trusted = trust.set(root);
                        let trusts = matches!(
                            trusted.after,
                            FileState::Patched | FileState::OwnValues { .. }
                        );
                        let mut files = vec![trusted];
                        // Without the DLLs DLSS has no nvngx.dll, so its
                        // switches stay as they are too.
                        files.extend(if trusts {
                            self.dlss_on(&bottle.dir, SwitchStep::Gptk)
                        } else {
                            self.dlss_switches(&bottle.dir).map(|s| s.status()).to_vec()
                        });
                        for dll in MIRRORED {
                            files.push(if trusts {
                                let from = mirror::source(gptk, dll, bottle.arch);
                                mirror.mirror(dll, &from, root, Copier::Gptk)
                            } else {
                                untouched(mirror.status(dll), NOT_TRUSTED)
                            });
                        }
                        files
                    },
                )
            })
            .collect()
    }

    /// Downloads `release`'s image to `to`.
    fn download_image(
        &self,
        release: &GptkRelease,
        cookies: &mut AppleCookies,
        to: &Path,
        sink: &dyn JobSink,
        cancel: &CancelToken,
    ) -> Result<()> {
        sink.step(words::DOWNLOADING);
        let download = net::logging(&|line| sink.log(line), || {
            self.apple.download(cookies, release, to, &mut |progress| {
                sink.progress(progress.received, progress.total);
                if cancel.is_cancelled() {
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
        })?;
        if download == Download::Cancelled {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    /// The image kept as `name`, attached and opened, when it passes every
    /// check a downloaded one does: the size and SHA-256 recorded when it
    /// was kept, the UDIF trailer, hdiutil's checksums and the payload's
    /// signatures. One that fails is removed, saying why. One ejected while
    /// it is checked stays kept and stops the job, as nothing is wrong with
    /// it. One whose licence the user has not agreed to, or whose licence
    /// cannot be read, is an error before it is attached, and stays kept.
    fn kept_image(
        &self,
        shelf: &Shelf,
        name: &str,
        release: &GptkRelease,
        mounts: &Path,
        sink: &dyn JobSink,
    ) -> Result<Option<(Attached, Payload)>> {
        let refused = |why: &str| {
            sink.log(&words::not_reused(&release.version.to_string(), why));
        };
        let entry = match shelf.find(name, None) {
            Found::Missing => return Ok(None),
            Found::Refused(why) => {
                refused(&why);
                return Ok(None);
            }
            Found::Ready(entry) => entry,
        };
        sink.step(words::CHECKING);
        let checked = match (
            is_udif(&entry.join(IMAGE_NAME)),
            shelf.recorded(name, IMAGE_NAME),
        ) {
            (Ok(true), Some(kept)) => Ok(kept),
            (Ok(true), None) => Err(format!("its record does not list {IMAGE_NAME}")),
            (Ok(false), _) => Err(format!("{IMAGE_NAME} is not a disk image")),
            (Err(error), _) => Err(format!("{IMAGE_NAME} could not be read: {error}")),
        };
        let checked = match checked {
            Ok((image, build)) => match self.licence_of(&image, build) {
                Ok(GptkLicence::Asks { .. }) => return Err(not_agreed(release)),
                Ok(_) => Ok(image),
                // Damaged, as hdiutil would find it: downloaded again.
                Err(Error::Udif(UdifError::NotImage { why, .. })) => {
                    Err(format!("{IMAGE_NAME} is not a disk image: {why}"))
                }
                Err(error) => return Err(error),
            },
            Err(why) => Err(why),
        };
        let opened = match checked {
            Ok(image) => match Attached::attach(&image, mounts) {
                Ok(attached) => match Payload::open_attached(&attached, self.verifier.as_ref()) {
                    Ok(payload) => Ok((attached, payload)),
                    Err(PayloadError::Ejected) => return Err(PayloadError::Ejected.into()),
                    Err(error) => Err(error.to_string()),
                },
                Err(error) => Err(error.to_string()),
            },
            Err(why) => Err(why),
        };
        match opened {
            Ok(opened) => {
                sink.log(&words::reusing_kept(&release.version.to_string()));
                Ok(Some(opened))
            }
            Err(why) => {
                refused(&crate::downloads::discard(&entry, why));
                Ok(None)
            }
        }
    }

    /// Puts CrossOver's own GPTK back into each CrossOver at `apps`, where
    /// it was kept for that version, and what each bottle at `bottles` had
    /// before.
    pub fn restore_gptk(
        &self,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        sink: &dyn JobSink,
    ) -> Result<GptkJobReport> {
        // Bottles alone may be restored: their CrossOver may be gone.
        if apps.is_empty() && bottles.is_empty() {
            return Err(Error::NothingNamed);
        }
        let (installs, bottles) = self.prepare_gptk(apps, bottles, Purpose::Restore)?;
        let installs = installs
            .iter()
            .map(|install| {
                sink.step(&words::putting_back_in(&install.name));
                // Any card's D3DMetal is a form restore recognises.
                let identity = RunnerKind::CrossOver.identity(Card::DEFAULT);
                let done = self.with_work(install, identity, sink, install::restore);
                let outcome = outcome_of(done, &install.name, sink);
                self.gptk_result(install, outcome, sink)
            })
            .collect();
        let root = signing::kept_root(&self.paths.signing());
        let bottles = bottles
            .iter()
            .map(|bottle| {
                let step = words::putting_back_into(&bottle.name);
                self.gptk_bottle_step(
                    bottle,
                    &step,
                    Ok(()),
                    root.as_ref(),
                    sink,
                    |(), trust, mirror| {
                        // The DLLs go first, the root they need last, and only
                        // once none is Cuvee's copy; the report still lists the
                        // root first.
                        let mut files: Vec<FileReport> = MIRRORED
                            .iter()
                            .map(|dll| mirror.restore(dll, Copier::Gptk))
                            .collect();
                        let needed = files.iter().any(|f| f.after == FileState::Patched);
                        let trusted = match (&root, needed) {
                            (Some(root), false) => trust.unset(root),
                            (None, false) => trust.unset_without_root(),
                            (Some(root), true) => untouched(trust.status(root), KEPT_FOR_DLLS),
                            (None, true) => untouched(trust.status_without_root(), KEPT_FOR_DLLS),
                        };
                        let switches = self
                            .dlss_switches(&bottle.dir)
                            .map(|s| s.unset(SwitchStep::Gptk));
                        files.splice(0..0, [trusted].into_iter().chain(switches));
                        files
                    },
                )
            })
            .collect();
        Ok(GptkJobReport { installs, bottles })
    }

    /// What installing GPTK into the CrossOvers at `apps` and the bottles
    /// at `bottles` would meet, read from disk without changing it: what a
    /// run refuses to start on, as it refuses, else for each bottle the
    /// reason the run would leave it alone, if any. App Management is not
    /// probed: macOS shows it only by refusing a real write, so only a run
    /// finds it. `source` is the CrossOver the bottles take GPTK from,
    /// which decides whether Arm bottles may; without one they may not.
    pub fn check_gptk(
        &self,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        source: Option<&Path>,
    ) -> Result<Vec<Option<String>>> {
        self.check_gptk_with(apps, bottles, source, free_space)
    }

    /// [`Engine::check_gptk`], with each volume's free space read by
    /// `volume`.
    fn check_gptk_with(
        &self,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        source: Option<&Path>,
        volume: impl Fn(&Path) -> Option<(u64, u64)>,
    ) -> Result<Vec<Option<String>>> {
        if apps.is_empty() && bottles.is_empty() {
            return Err(Error::NothingNamed);
        }
        let arm = source
            .map(|path| self.gptk_source(path))
            .transpose()?
            .is_some_and(|source| source.d3dmetal_in_arm());
        let (_, bottles) = self.preflight_gptk(apps, bottles, Purpose::installing(apps), volume)?;
        Ok(bottles
            .iter()
            .map(|bottle| left_alone(bottle, arm))
            .collect())
    }

    /// Checks every app and bottle named and what a job on them needs,
    /// before anything is touched.
    fn prepare_gptk(
        &self,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        purpose: Purpose,
    ) -> Result<(Vec<CrossOverInstall>, Vec<Bottle>)> {
        self.prepare_gptk_with(apps, bottles, purpose, free_space)
    }

    /// [`Engine::prepare_gptk`], with each volume's free space read by
    /// `volume`: [`Engine::preflight_gptk`], then a write tried in each
    /// CrossOver for App Management.
    fn prepare_gptk_with(
        &self,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        purpose: Purpose,
        volume: impl Fn(&Path) -> Option<(u64, u64)>,
    ) -> Result<(Vec<CrossOverInstall>, Vec<Bottle>)> {
        let (installs, bottles) = self.preflight_gptk(apps, bottles, purpose, volume)?;
        let dirs: Vec<PathBuf> = installs.iter().filter_map(install::current_dir).collect();
        let reasons = self.app_management(&dirs);
        if reasons.is_empty() {
            Ok((installs, bottles))
        } else {
            Err(Error::Blocked { reasons })
        }
    }

    /// Every check of [`Engine::prepare_gptk`] that only reads: the apps
    /// and bottles named, what runs, what must be writable and the room
    /// needed.
    fn preflight_gptk(
        &self,
        apps: &[PathBuf],
        bottles: &[PathBuf],
        purpose: Purpose,
        volume: impl Fn(&Path) -> Option<(u64, u64)>,
    ) -> Result<(Vec<CrossOverInstall>, Vec<Bottle>)> {
        self.admit(apps.iter().chain(bottles).map(PathBuf::as_path))?;
        let installs = apps
            .iter()
            .map(|app| {
                crossover::inspect(app).map_err(|e| match e {
                    Error::NotCrossOver { path, why } => Error::NotRunner { path, why },
                    e => e,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let family = RunnerKind::CrossOver.identities();
        let bottles = bottles
            .iter()
            .map(|dir| bottle::inspect(dir, family))
            .collect::<Result<Vec<_>>>()?;
        let mut reasons = self.bottles_in_use(&bottles);
        for install in &installs {
            reasons.extend(install.blockers(self.processes.as_ref(), &[]));
            let Some(dir) = install::current_dir(install) else {
                continue;
            };
            let originals = self.paths.originals(&install.name, &install.version);
            let record = self.paths.installed_gptk(&install.name, &install.version);
            // CrossArchitecture's folder changes with GPTK's where there is one.
            let cross = install::cross_dir(&dir);
            let cross_record = self
                .paths
                .installed_cross_architecture(&install.name, &install.version);
            reasons.extend(crossover::not_writable(
                &[dir.clone(), cross.clone()],
                &[
                    tree::incoming(&dir),
                    originals,
                    record,
                    tree::incoming(&cross),
                    cross_record,
                ],
            ));
        }
        let changing: Vec<&Bottle> = bottles.iter().filter(|b| purpose.changes(b)).collect();
        if !changing.is_empty() {
            reasons.extend(self.others_running(&installs));
        }
        for bottle in changing {
            let (trust, mirror) = self.bottle_mirror(&bottle.dir);
            let (mut existing, mut created) = mirror.written();
            existing.extend([trust.user_reg, trust.added_record.clone()]);
            created.push(trust.added_record);
            for switch in self.dlss_switches(&bottle.dir) {
                existing.extend([switch.config(), switch.added_record.clone()]);
                created.push(switch.added_record);
            }
            reasons.extend(crossover::not_writable(&existing, &created));
        }
        reasons.extend(space_blockers(
            &space_needs(&self.paths, &installs, purpose == Purpose::Install),
            volume,
        ));
        if reasons.is_empty() {
            Ok((installs, bottles))
        } else {
            Err(Error::Blocked { reasons })
        }
    }

    /// Blockers for each CrossOver found but not named that is running: a
    /// bottle may be running in it. Those named have their own.
    pub(super) fn others_running(&self, named: &[CrossOverInstall]) -> Vec<Blocker> {
        let others: Vec<PathBuf> = crossover::find(&self.paths)
            .into_iter()
            .map(|install| install.app)
            .filter(|app| !named.iter().any(|n| n.app == *app))
            .collect();
        if others.is_empty() {
            return Vec::new();
        }
        let mut reasons: Vec<Blocker> = match self.processes.executables() {
            Ok(running) => others
                .iter()
                .filter(|app| running.iter().any(|exe| exe.starts_with(app)))
                .map(|app| Blocker::Running { app: app.clone() })
                .collect(),
            Err(why) => others
                .iter()
                .map(|app| Blocker::CannotCheckRunning {
                    app: app.clone(),
                    why: why.clone(),
                })
                .collect(),
        };
        for app in &others {
            crossover::extend_new(
                &mut reasons,
                crossover::wine_in(self.processes.as_ref(), app),
            );
        }
        reasons
    }

    /// The trusted root and the mirrored DLLs of the bottle at `dir`, which
    /// GPTK's and DXMT's jobs share.
    pub(crate) fn bottle_mirror(&self, dir: &Path) -> (RootTrust, Mirror) {
        let keep = self.paths.bottle(dir);
        let trust = RootTrust {
            user_reg: dir.join(USER_REG),
            added_record: keep.join(CA_RECORD),
        };
        (trust, Mirror::new(dir, &keep.join(MIRROR_KEEP)))
    }

    /// The bottle at `dir`'s DXMT_ENABLE_NVEXT, which the DXMT and GPTK
    /// steps share.
    pub(crate) fn nvidia_switch(&self, dir: &Path) -> Switch {
        Switch::new(
            NVIDIA_EXTENSION,
            dir,
            self.paths.bottle(dir).join(NVEXT_RECORD),
        )
    }

    /// DLSS's two switches in the bottle at `dir`, as CrossOver pairs them:
    /// D3DM_ENABLE_METALFX, then DXMT_ENABLE_NVEXT. Both bottle steps write
    /// and restore the pair, since CrossOver turns either on again while
    /// the other is on.
    pub(super) fn dlss_switches(&self, dir: &Path) -> [Switch; 2] {
        [
            Switch::new(METALFX, dir, self.paths.bottle(dir).join(METALFX_RECORD)),
            self.nvidia_switch(dir),
        ]
    }

    /// Why DLSS stays off on this Mac, if it does.
    pub(super) fn dlss_unavailable(&self) -> Option<&'static str> {
        match self.macos_major {
            Some(major) if major >= METALFX_MACOS => None,
            Some(_) => Some(DLSS_NEEDS_MACOS),
            None => Some(DLSS_MACOS_UNKNOWN),
        }
    }

    /// Turns DLSS on in the bottle at `dir` for `step`, as CrossOver's DLSS
    /// setting does, where this Mac allows it. The DXMT step needs the
    /// NVIDIA extension on any macOS, so it turns that on regardless. A
    /// bottle that turns either key off keeps both as they are: CrossOver
    /// syncs the pair when it loads the bottle, so adding the other would
    /// turn the bottle's own choice back on.
    pub(super) fn dlss_on(&self, dir: &Path, step: SwitchStep) -> Vec<FileReport> {
        let unavailable = self.dlss_unavailable();
        let switches = self.dlss_switches(dir);
        let turned_off = switches
            .iter()
            .find(|switch| matches!(switch.state(), FileState::OwnValues { .. }))
            .map(|switch| {
                format!(
                    "Left alone, since this bottle turns {} off and CrossOver keeps the pair alike",
                    switch.kind.key
                )
            });
        switches
            .iter()
            .map(|switch| match (&turned_off, unavailable) {
                (Some(_), _) if matches!(switch.state(), FileState::OwnValues { .. }) => {
                    switch.set(step)
                }
                (Some(why), _) => switch.left(why),
                (None, Some(_)) if step == SwitchStep::Dxmt && switch.kind == NVIDIA_EXTENSION => {
                    switch.set(step)
                }
                (None, Some(why)) => switch.left(why),
                (None, None) => switch.set(step),
            })
            .collect()
    }

    /// One bottle's part of a job: `act` when `gate` lets it, else its
    /// state with the outcome the gate gives.
    fn gptk_bottle_step<T>(
        &self,
        bottle: &Bottle,
        step: &str,
        gate: std::result::Result<T, TargetOutcome>,
        root: Option<&Certificate>,
        sink: &dyn JobSink,
        act: impl FnOnce(T, &RootTrust, &Mirror) -> Vec<FileReport>,
    ) -> GptkBottleResult {
        let (trust, mirror) = self.bottle_mirror(&bottle.dir);
        let (outcome, files) = match gate {
            Err(outcome) => {
                sink.log(&words::bottle_line(
                    &bottle.name,
                    outcome.reason().unwrap_or_default(),
                ));
                let mut files = vec![match root {
                    Some(root) => trust.status(root),
                    None => trust.status_without_root(),
                }];
                files.extend(self.dlss_switches(&bottle.dir).map(|s| s.status()));
                files.extend(MIRRORED.map(|dll| mirror.status(dll)));
                (outcome, files)
            }
            Ok(ready) => {
                sink.step(step);
                let files = act(ready, &trust, &mirror);
                log_files(sink, &jobs::bottle_prefix(&bottle.name), &files);
                (jobs::fold(&files), files)
            }
        };
        sink.target_finished(&bottle.dir, &outcome);
        GptkBottleResult {
            path: bottle.dir.clone(),
            name: bottle.name.clone(),
            outcome,
            files,
        }
    }

    fn with_work<T>(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
        sink: &dyn JobSink,
        act: impl FnOnce(&Work) -> T,
    ) -> T {
        let d3dmetal = |dir: &Path| install::d3dmetal_of(&self.paths, install, identity, dir);
        let log = |line: &str| sink.log(&words::crossover_line(&install.name, line));
        act(&Work {
            paths: &self.paths,
            install,
            d3dmetal: &d3dmetal,
            signer: self.signer.as_ref(),
            log: &log,
        })
    }

    /// One install's result, read again from disk.
    fn gptk_result(
        &self,
        install: &CrossOverInstall,
        outcome: TargetOutcome,
        sink: &dyn JobSink,
    ) -> GptkInstallResult {
        sink.target_finished(&install.app, &outcome);
        let read = crossover::inspect(&install.app).unwrap_or_else(|_| install.clone());
        let current = read
            .gptk
            .iter()
            .find(|gptk| install::kind(&gptk.dir) == GptkKind::Current)
            .cloned()
            .or_else(|| {
                install::current_dir(&read).map(|dir| GptkDir {
                    dir,
                    d3dmetal_version: None,
                })
            });
        let (source, dlls, identity) = match current {
            Some(gptk) => {
                let view = self.gptk_view(&read, &gptk);
                (view.source, view.dlls, view.identity)
            }
            None => (
                install::GptkSource::Unrecognised {
                    reason: "there is no library folder".into(),
                },
                Vec::new(),
                unsupported(Error::NotSupported {
                    path: install.app.clone(),
                    why: "there is no library folder".into(),
                }),
            ),
        };
        GptkInstallResult {
            path: install.app.clone(),
            name: install.name.clone(),
            outcome,
            source,
            dlls,
            identity,
        }
    }
}

/// `report` of a file a step did not touch, refused with `reason`.
pub(super) fn untouched(report: FileReport, reason: &str) -> FileReport {
    FileReport {
        outcome: crate::report::Outcome::Refused {
            reason: reason.to_owned(),
        },
        note: None,
        ..report
    }
}

/// The report of an install job: an error when a cancel came before
/// anything changed.
fn finished(
    installs: Vec<GptkInstallResult>,
    bottles: Vec<GptkBottleResult>,
    changed: bool,
    cancel: &CancelToken,
) -> Result<GptkJobReport> {
    let changed = changed
        || bottles.iter().any(|b| {
            matches!(
                b.outcome,
                TargetOutcome::Done | TargetOutcome::PartlyDone { .. }
            )
        });
    if !changed && cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    Ok(GptkJobReport { installs, bottles })
}

/// What a GPTK job is for, which decides what must hold before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    /// GPTK goes into CrossOvers, and into bottles with them.
    Install,
    /// Bottles alone take the GPTK a CrossOver holds.
    Copy,
    /// What was there before Cuvee's GPTK goes back.
    Restore,
}

impl Purpose {
    /// The purpose of an install into `apps`, or, with none, into bottles
    /// alone.
    fn installing(apps: &[PathBuf]) -> Purpose {
        if apps.is_empty() {
            Purpose::Copy
        } else {
            Purpose::Install
        }
    }

    /// Whether the job may change `bottle`. A restore may change any: one
    /// that runs games with something else now got GPTK's files before. For
    /// the others an Arm bottle counts: the CrossOver it takes GPTK from
    /// decides at run time whether it gets any.
    fn changes(self, bottle: &Bottle) -> bool {
        self == Purpose::Restore || left_alone(bottle, true).is_none()
    }
}

/// Why installing GPTK leaves `bottle` alone whole, if it does: an Arm
/// bottle unless `arm`, its CrossOver loading D3DMetal in Arm bottles; a
/// DXMT bottle always.
fn left_alone(bottle: &Bottle, arm: bool) -> Option<String> {
    if bottle.arch == Arch::Arm && !arm {
        return Some(format!(
            "The bottle “{}” is an Arm bottle, and D3DMetal does not run in Arm bottles, so GPTK \
             leaves it alone.",
            bottle.name
        ));
    }
    (bottle.backend == Backend::Dxmt).then(|| {
        format!(
            "The bottle “{}” runs games with DXMT, which brings its own nvapi64 and nvngx, so GPTK \
             leaves it alone.",
            bottle.name
        )
    })
}

/// The outcome of an install or restore, with its reason logged.
pub(super) fn outcome_of(
    done: std::result::Result<Done, Stop>,
    name: &str,
    sink: &dyn JobSink,
) -> TargetOutcome {
    let (outcome, line) = match done {
        Ok(Done::Changed) => (TargetOutcome::Done, words::DONE.to_owned()),
        Ok(Done::Unchanged(reason)) => (TargetOutcome::Unchanged, words::unchanged(&reason)),
        Err(Stop::Refused(reason)) => (
            TargetOutcome::Refused {
                reason: reason.clone(),
            },
            words::left_alone(&reason),
        ),
        Err(Stop::Failed(reason)) => (
            TargetOutcome::Failed {
                reason: reason.clone(),
            },
            words::failed(&reason),
        ),
    };
    sink.log(&words::crossover_line(name, &line));
    outcome
}

/// What a job writes where: the image once when installing, a new tree
/// beside each CrossOver's, and CrossOver's own tree kept the first time.
fn space_needs(
    paths: &Paths,
    installs: &[CrossOverInstall],
    installing: bool,
) -> Vec<(PathBuf, u64)> {
    let mut needs = Vec::new();
    if installing {
        needs.push((paths.downloads(), IMAGE_BYTES));
    }
    for install in installs {
        let Some(dir) = install::current_dir(install) else {
            continue;
        };
        needs.push((dir, TREE_BYTES));
        if installing && !install::original_kept(paths, install) {
            needs.push((paths.originals(&install.name, &install.version), TREE_BYTES));
        }
    }
    needs
}

/// Blockers for volumes without room for what is written to them: `needs`
/// pairs a path with the bytes written below it, and `volume` tells the
/// volume a path is on and its free bytes.
pub(super) fn space_blockers(
    needs: &[(PathBuf, u64)],
    volume: impl Fn(&Path) -> Option<(u64, u64)>,
) -> Vec<Blocker> {
    let mut volumes: Vec<(u64, PathBuf, u64, u64)> = Vec::new();
    for (path, bytes) in needs {
        let Some((id, available)) = volume(path) else {
            continue;
        };
        match volumes.iter_mut().find(|(seen, ..)| *seen == id) {
            Some((_, _, needed, _)) => *needed = needed.saturating_add(*bytes),
            None => volumes.push((id, path.clone(), *bytes, available)),
        }
    }
    volumes
        .into_iter()
        .filter(|(_, _, needed, available)| available < needed)
        .map(|(_, path, needed, available)| Blocker::NotEnoughSpace {
            path,
            needed,
            available,
        })
        .collect()
}

/// The volume `path` is on, or will be once made, and its free bytes.
pub(super) fn free_space(path: &Path) -> Option<(u64, u64)> {
    let existing = path.ancestors().find(|dir| dir.exists())?;
    let stat = rustix::fs::statvfs(existing).ok()?;
    Some((stat.f_fsid, stat.f_bavail.saturating_mul(stat.f_frsize)))
}

#[cfg(any(test, feature = "test-support"))]
impl Engine {
    /// Moves the disk image at `image` into Downloads as `release`'s, as an
    /// install that downloaded it keeps it, so installing `release`
    /// downloads nothing. For the sample disks, which are built offline.
    pub(crate) fn keep_gptk(&self, release: &GptkRelease, image: &Path) -> Result<()> {
        let name = kept_name(release).ok_or_else(|| {
            io_at(Path::new(&release.remote_path))(std::io::Error::other(words::NO_KEPT_NAME))
        })?;
        let shelf = Shelf::new(&self.paths, Kind::Gptk);
        shelf.keep(&name, &[(image, IMAGE_NAME)])?;
        crate::downloads::nothing_left_behind(&shelf)
    }
}

#[cfg(test)]
mod tests;
