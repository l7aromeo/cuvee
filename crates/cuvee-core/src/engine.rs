//! The entry point: one value holding where to look and how to sign and
//! check for running processes, with every operation the app needs.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use crate::app_management;
use crate::apple::{AppleClient, AppleCookies, AppleError, GptkRelease};
use crate::bottle::{self, Bottle, BottleChange, SwitchStep};
use crate::crash_handlers::{self, LeftHandler};
use crate::crossover::{
    self, CrossOverInstall, GptkDir, ProcessProbe, Ps, QuitOutcome, QuitResult, SampleProcesses,
    WineProcess,
};
use crate::downloads;
use crate::dxmt::{NvapiIdentity, nvapi};
use crate::error::{Blocker, Error, Result};
use crate::frame_generation::{self, FrameGenerationView};
use crate::games_see::{self, GamesSee};
use crate::github::{DxmtBuilds, GithubClient, GithubError};
use crate::gptk::mirror::{self, Copier};
use crate::gptk::{self, Verifier};
use crate::identity::{Card, GpuIdentity};
use crate::jobs::{self, BottleResult, GptkResult, JobReport, JobSink, RunnerResult};
use crate::launcher_env;
use crate::library::{self, Folder};
use crate::patch::{self, Codesign, Signer, Target};
use crate::paths::Paths;
use crate::ray_tracing;
use crate::reach::Reaches;
use crate::report::{FileReport, Outcome, Report, Summary};
use crate::rosetta_cpu;
use crate::runner::{self, Arch, CrossArchitectureView, GptkView, Runner, RunnerKind};
use crate::script::{Checker, PerlCheck};
use crate::shader_cache::probe::{Declared, Limits, Probe, ThisMac};
use crate::shader_cache::{self, ShaderCacheSize};
use crate::signing::{self, KeyStore, MemoryKeyStore};
use crate::video_decoder;
use crate::wineloader;
use crate::yaagl::{self, YaaglInstall};

/// How many times the Wine processes are listed after Force Quit before one
/// still listed counts as surviving it: `-KILL` cannot be refused, but the
/// process is torn down after `kill` returns.
const QUIT_CHECKS: u32 = 5;
/// The wait between those listings, giving a process 0.4 s in all to go.
const QUIT_CHECK_WAIT: Duration = Duration::from_millis(100);

/// The card `bottle`'s `nvapi64.dll` tells, read only when its mirror record
/// says it is DXMT's copy and the file is still that copy: one GPTK or
/// anyone else put there, or that replaced DXMT's since, is not Cuvee's
/// DXMT, whatever it tells.
fn dxmt_card(bottle: &Bottle) -> Option<Card> {
    let nvapi = bottle
        .mirrored_dlls
        .iter()
        .find(|dll| dll.file.label == mirror::NVAPI_DLL)?;
    if nvapi.copier != Some(Copier::Dxmt) || nvapi.file.after != crate::report::FileState::Patched {
        return None;
    }
    let data = crate::fsx::fs::read(mirror::in_bottle(&bottle.dir, mirror::NVAPI_DLL)).ok()?;
    match nvapi::tells(&data, bottle.family.identities()) {
        NvapiIdentity::Patched { card } => Some(card),
        // A copy left as shipped, or of a build that names no card, tells
        // none Cuvee writes.
        NvapiIdentity::AsShipped { .. } | NvapiIdentity::NoCard => None,
    }
}

/// One pid a Force Quit was asked for, before it is known whether it ended.
struct Asked {
    pid: u32,
    /// Its name, when the listing before the signal showed it.
    name: Option<String>,
    /// What `kill` said when it was signalled, or else what that came to.
    sent: std::result::Result<std::result::Result<(), String>, QuitOutcome>,
}

/// Whether one runner runs now, read without its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerRunning {
    pub path: PathBuf,
    /// Its blockers for its app, launcher or Wine running; none at all
    /// when no runner is at the path any more.
    pub blockers: Option<Vec<Blocker>>,
    /// Crash handlers closed games left running on its Wine.
    pub handlers: Vec<LeftHandler>,
    /// The handlers are all that keeps it in use: once they end, the rest
    /// ends with them.
    pub only_handlers: bool,
}

/// Those of `listed` whose Wine has been removed.
fn leftovers(listed: Vec<WineProcess>) -> Vec<WineProcess> {
    listed
        .into_iter()
        .filter(WineProcess::left_behind)
        .collect()
}

/// A runner whose running programs are watched.
enum Watched {
    CrossOver(CrossOverInstall),
    Yaagl(YaaglInstall),
}

impl Watched {
    /// Its blockers for its app, launcher or Wine running.
    fn running(&self, paths: &Paths, processes: &dyn ProcessProbe) -> Vec<Blocker> {
        match self {
            Watched::CrossOver(install) => install.running(processes),
            Watched::Yaagl(install) => install.running(paths, processes),
        }
    }

    /// Those of `executables` that are its own programs.
    fn own(&self, paths: &Paths, executables: &[PathBuf]) -> Vec<PathBuf> {
        match self {
            Watched::CrossOver(install) => install.own(executables),
            Watched::Yaagl(install) => install.own(paths, executables),
        }
    }
}

/// A runner a job works on, with what it needs, checked.
enum Prepared {
    CrossOver(CrossOverInstall, Vec<Bottle>),
    Yaagl(YaaglInstall),
}

/// Logs what was done to each file, each line starting with `prefix` and
/// ending with the file's note, if it has one.
fn log_files(sink: &dyn JobSink, prefix: &str, files: &[FileReport]) {
    for f in files {
        let what = match &f.outcome {
            Outcome::Unchanged => "unchanged".to_owned(),
            Outcome::Patched => "patched".to_owned(),
            Outcome::Resigned => "signed again".to_owned(),
            Outcome::Removed => "removed".to_owned(),
            Outcome::Restored {
                signature_verified: true,
            } => "restored".to_owned(),
            Outcome::Restored {
                signature_verified: false,
            } => "restored, but codesign rejects the original".to_owned(),
            Outcome::Refused { reason } => format!("left alone: {reason}"),
            Outcome::Failed { reason } => format!("failed: {reason}"),
        };
        match &f.note {
            Some(note) => sink.log(&format!("{prefix}{}: {what}. {note}", f.label)),
            None => sink.log(&format!("{prefix}{}: {what}", f.label)),
        }
    }
}

/// Why a Yaagl folder cannot be asked what a bottle tells games: its Wine
/// runs its own prefix, never a CrossOver bottle.
const YAAGL_RUNS_NO_BOTTLE: &str = "it is a Yaagl folder, and Yaagl runs no CrossOver bottle";

/// The CrossOver app at `path`, for a caller that has found no Yaagl folder
/// there.
fn crossover_runner(path: &Path) -> Result<CrossOverInstall> {
    crossover::inspect(path).map_err(|e| match e {
        Error::NotCrossOver { why, .. } => Error::NotRunner {
            path: path.to_path_buf(),
            why: format!("it is neither a Yaagl folder nor a CrossOver app ({why})"),
        },
        e => e,
    })
}

/// The report of a runner whose files could not be judged at all.
fn unsupported(e: Error) -> Report {
    Report {
        files: Vec::new(),
        summary: Summary::Unsupported {
            reason: e.to_string(),
        },
    }
}

fn describe_unsupported(summary: &Summary) -> String {
    match summary {
        Summary::Unsupported { reason } => reason.clone(),
        _ => "no file of this runner could be worked on".into(),
    }
}

pub struct Engine {
    paths: Paths,
    /// CrossOver's bottle folder now: `paths.bottle_dir` until CrossOver is
    /// set to another while the engine runs.
    bottle_dir: RwLock<PathBuf>,
    signer: Box<dyn Signer>,
    /// Compiles a changed launcher script before it replaces the original.
    checker: Box<dyn Checker>,
    processes: Box<dyn ProcessProbe>,
    apple: AppleClient,
    github: GithubClient,
    /// Where the key that signs GPTK's DLLs is kept. None until the app
    /// gives one: a key kept nowhere would make a new chain every launch.
    key_store: Option<Box<dyn KeyStore>>,
    verifier: Box<dyn Verifier>,
    /// The write a job tries inside a bundle before changing it, to learn
    /// whether macOS's App Management lets it.
    bundle_write: fn(&Path) -> std::io::Result<()>,
    /// This Mac's macOS major version, which decides whether the GPTK
    /// bottle step turns DLSS on.
    macos_major: Option<u32>,
    /// A sample disk's made-up processes, which `processes` lists; None
    /// on a real Mac.
    sample_processes: Option<Arc<SampleProcesses>>,
    /// The app's own libraries, which the CPU, shader and ray tracing
    /// switches install beside Wine's ntdll.so: the Intel one, then the Arm
    /// one; None where the app holds none.
    libraries: [Option<PathBuf>; 2],
    /// The app's own file D3DMetal is opened through, which the ray tracing
    /// switch installs for both kinds of bottle; None where the app holds
    /// none.
    d3dmetal_library: Option<PathBuf>,
    /// What tells whether Metal's shader limit can be raised.
    shader_probe: Box<dyn Probe>,
    /// The open files of every process, as the last check of what runs
    /// listed them for a crash handler.
    open_files: Mutex<crash_handlers::Held>,
    /// The app's own WMV and WMA decoder plugin, which the video switch
    /// installs; None where the app holds none.
    gst_plugin: Option<PathBuf>,
    /// Every CrossOver this engine has read, found or picked by hand,
    /// whose launchers decide whether the shared plugin is still used.
    crossovers: Mutex<BTreeSet<PathBuf>>,
}

/// Where a sample disk holds the app's library for `arch`, laid out as in
/// the app, so sample mode installs the disk's made-up one and never the
/// app's own.
pub(crate) fn sample_library(arch: Arch) -> &'static str {
    match arch {
        Arch::Intel => "Cuvee.app/Contents/Frameworks/cuvee.dylib",
        Arch::Arm => "Cuvee.app/Contents/Frameworks/cuvee-arm64.dylib",
    }
}

/// Where a sample disk holds the app's file D3DMetal is opened through, as
/// [`sample_library`].
pub(crate) const SAMPLE_D3DMETAL_LIBRARY: &str =
    "Cuvee.app/Contents/Frameworks/cuvee-d3dmetal.dylib";
/// Where a sample disk holds the app's decoder plugin, beside its
/// libraries.
pub(crate) const SAMPLE_GST_PLUGIN: &str = "Cuvee.app/Contents/Frameworks/libgstlibav.dylib";

impl Engine {
    /// An engine signing with codesign, listing processes with ps and
    /// talking to developer.apple.com and api.github.com.
    pub fn new(paths: Paths) -> Engine {
        Engine {
            bottle_dir: RwLock::new(paths.bottle_dir.clone()),
            paths,
            signer: Box::new(Codesign),
            checker: Box::new(PerlCheck),
            processes: Box::new(Ps),
            open_files: Mutex::default(),
            apple: AppleClient::new(),
            github: GithubClient::new(),
            key_store: None,
            bundle_write: app_management::try_write,
            verifier: Box::new(Codesign),
            macos_major: crate::macos::major(),
            sample_processes: None,
            libraries: [None, None],
            d3dmetal_library: None,
            shader_probe: Box::new(ThisMac::default()),
            gst_plugin: None,
            crossovers: Mutex::default(),
        }
    }

    /// The engine for the app's sample mode, on the sample disk at `root`:
    /// every folder it reads is in the disk ([`Paths::sample`]), a runner
    /// or bottle a caller names off it is refused, every write of this
    /// process is kept in it, GitHub is read from the
    /// answers the disk holds and no network request leaves, and the only
    /// processes are the ones the disk makes up: the Mac's are never
    /// listed or ended. Cuvee's signing key is kept in memory, never in the
    /// Keychain. Signing and checking signatures run as on a real Mac. The
    /// permissions the disk declares its build left to set are set on
    /// opening it. Each process runs on one disk at most.
    pub fn sample(root: &Path) -> Result<Engine> {
        let paths = Paths::sample(root)?;
        let disk = root.canonicalize().map_err(crate::error::io_at(root))?;
        crate::fsx::confine_to(&disk).map_err(|set| Error::NotSampleDisk {
            path: disk.clone(),
            why: format!("this process runs on the sample disk {}", set.display()),
        })?;
        crate::sample_launch::apply_locks(&disk)?;
        let processes = SampleProcesses::of_sample_disk(&disk)?;
        Ok(Engine {
            libraries: Arch::ALL.map(|arch| Some(disk.join(sample_library(arch)))),
            d3dmetal_library: Some(disk.join(SAMPLE_D3DMETAL_LIBRARY)),
            gst_plugin: Some(disk.join(SAMPLE_GST_PLUGIN)),
            shader_probe: Box::new(Declared::of_sample_disk(&disk)?),
            sample_processes: Some(Arc::clone(&processes)),
            key_store: Some(Box::new(MemoryKeyStore::default())),
            processes: Box::new(processes),
            github: GithubClient::on_sample_disk(&disk)?,
            ..Engine::new(paths)
        })
    }

    /// Opens or quits the sample disk's runner at `runner`, as the user
    /// would; only an engine on a sample disk has runners to open.
    pub fn set_sample_running(&self, runner: &Path, running: bool) -> Result<()> {
        let processes = self
            .sample_processes
            .as_ref()
            .ok_or_else(|| Error::NotSampleDisk {
                path: runner.to_path_buf(),
                why: "only Cuvee running on a sample disk opens and quits its runners".into(),
            })?;
        processes.set_running(runner, running)
    }

    /// Runs as if on macOS `major`, or on one whose version cannot be
    /// read, so a test gives the same answers on every Mac.
    pub fn with_macos_major(mut self, major: Option<u32>) -> Engine {
        self.macos_major = major;
        self
    }

    /// Installs `library`, the app's own for `arch`, when a switch that
    /// needs it turns on; without it none can for such bottles.
    pub fn with_library(mut self, arch: Arch, library: PathBuf) -> Engine {
        match arch {
            Arch::Intel => self.libraries[0] = Some(library),
            Arch::Arm => self.libraries[1] = Some(library),
        }
        self
    }

    /// Installs `library`, the app's own file D3DMetal is opened through,
    /// when the ray tracing switch turns on; without it that cannot.
    pub fn with_d3dmetal_library(mut self, library: PathBuf) -> Engine {
        self.d3dmetal_library = Some(library);
        self
    }

    /// Installs `plugin`, the app's own WMV and WMA decoder, when the video
    /// switch turns on; without it the switch changes the DLLs alone.
    pub fn with_gst_plugin(mut self, plugin: PathBuf) -> Engine {
        self.gst_plugin = Some(plugin);
        self
    }

    /// Looks for Metal's shader limit with `program`, the app's own
    /// `cuvee-metal-check`; without it the shader switch cannot turn on.
    pub fn with_metal_check(mut self, program: PathBuf) -> Engine {
        self.shader_probe = Box::new(ThisMac {
            program: Some(program),
        });
        self
    }

    /// Takes what `probe` says of Metal and the free space, so a test can
    /// make it up. Never in a release: it decides what is offered.
    #[cfg(test)]
    pub(crate) fn with_shader_probe(mut self, probe: Box<dyn Probe>) -> Engine {
        self.shader_probe = probe;
        self
    }

    /// Keeps the key that signs GPTK's DLLs in `store`; installing GPTK
    /// needs one.
    pub fn with_key_store(mut self, store: Box<dyn KeyStore>) -> Engine {
        self.key_store = Some(store);
        self
    }

    /// Checks GPTK's D3DMetal for Apple's signature with `verifier`, so a
    /// test can accept a made-up D3DMetal. Never in a release: it can
    /// replace that check.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_verifier(mut self, verifier: Box<dyn Verifier>) -> Engine {
        self.verifier = verifier;
        self
    }

    /// Signs changed binaries with `signer`, so a test can make signing
    /// fail. Never in a release: it can replace the signing.
    #[cfg(test)]
    pub(crate) fn with_signer(mut self, signer: Box<dyn Signer>) -> Engine {
        self.signer = signer;
        self
    }

    /// Checks changed launcher scripts with `checker`, so a test can make
    /// the check fail. Never in a release: it can replace the check.
    #[cfg(test)]
    pub(crate) fn with_checker(mut self, checker: Box<dyn Checker>) -> Engine {
        self.checker = checker;
        self
    }

    /// An engine whose test write inside a bundle is `write`, so a test can
    /// stand in for macOS refusing it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_bundle_write(mut self, write: fn(&Path) -> std::io::Result<()>) -> Engine {
        self.bundle_write = write;
        self
    }

    /// Blockers for each bundle among `dirs` that refuses a write for want
    /// of App Management.
    pub(crate) fn app_management(&self, dirs: &[PathBuf]) -> Vec<Blocker> {
        app_management::probe_with(dirs, &self.bundle_write)
    }

    /// Lists and ends runner processes with `processes`, so a test can
    /// stand in for them. Never in a release: it decides what counts as
    /// running and what Force Quit may end.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_process_probe(mut self, processes: Box<dyn ProcessProbe>) -> Engine {
        self.processes = processes;
        self
    }

    /// Talks to Apple through `apple`, so a test can answer as Apple.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_apple(mut self, apple: AppleClient) -> Engine {
        self.apple = apple;
        self
    }

    /// Reads GitHub through `github`, so a test can answer as GitHub.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_github(mut self, github: GithubClient) -> Engine {
        self.github = github;
        self
    }

    /// DXMT's releases, and the builds of the last commits on its `main`,
    /// as GitHub lists them. Needs no sign-in.
    pub fn list_dxmt_builds(&self) -> std::result::Result<DxmtBuilds, GithubError> {
        self.github.list_dxmt_builds()
    }

    /// The GPTK releases Apple offers this Apple ID, newest first, asked
    /// with the session cookies of the app's sign-in. `cookies` come back as
    /// Apple left them, whether the call succeeds or not, for the app to
    /// keep.
    pub fn list_gptk_releases(
        &self,
        cookies: &mut AppleCookies,
    ) -> std::result::Result<Vec<GptkRelease>, AppleError> {
        self.apple.list_releases(cookies)
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// CrossOver's bottle folder, as last read.
    pub fn bottle_dir(&self) -> PathBuf {
        // A path is whole whether or not a writer panicked.
        self.bottle_dir
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Asks CrossOver again where it keeps its bottles, for when its
    /// preferences changed. Returns the new folder when it moved, so the
    /// bottles are listed from there; None when it did not, or when the
    /// engine has no `defaults` to ask.
    pub fn reread_bottle_dir(&self) -> Option<PathBuf> {
        let now = self.paths.crossover_bottle_dir()?;
        let mut dir = self
            .bottle_dir
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if *dir == now {
            return None;
        }
        dir.clone_from(&now);
        Some(now)
    }

    /// CrossOver.app and CrossOver Preview.app in the applications folders.
    pub fn find_crossover(&self) -> Vec<CrossOverInstall> {
        crossover::find(&self.paths)
    }

    /// An app bundle picked by hand; refused unless it is CrossOver.
    pub fn inspect_crossover(&self, app: &Path) -> Result<CrossOverInstall> {
        crossover::inspect(app)
    }

    /// Bottles in CrossOver's bottle folder, judged against each card of
    /// `family`.
    pub fn find_bottles(&self, family: &[GpuIdentity; 4]) -> Result<Vec<Bottle>> {
        Ok(bottle::find(&self.bottle_dir(), family)?
            .into_iter()
            .map(|b| self.with_mirror(b))
            .collect())
    }

    /// A bottle folder picked by hand.
    pub fn inspect_bottle(&self, dir: &Path, family: &[GpuIdentity; 4]) -> Result<Bottle> {
        bottle::inspect(dir, family).map(|b| self.with_mirror(b))
    }

    /// `bottle` with what GPTK's and DXMT's steps put there, and whose
    /// Restore has something to put back.
    fn with_mirror(&self, mut bottle: Bottle) -> Bottle {
        (
            bottle.trusts_cuvee_ca,
            bottle.mirrored_dlls,
            bottle.nvidia_extension_added,
        ) = self.bottle_status(&bottle.dir);
        let (_, mirror) = self.bottle_mirror(&bottle.dir);
        let switches = self.dlss_switches(&bottle.dir);
        // Each step's Restore also turns off the DLSS switches it added
        // that no other step relies on.
        let has_work = |copier, step| {
            mirror.restore_has_work(copier, &bottle.trusts_cuvee_ca)
                || switches.iter().any(|s| s.removed_by(step))
        };
        // GPTK's Restore leaves a bottle alone where its step does.
        let gptk = gptk_jobs::left_alone(&bottle, true).is_none()
            && has_work(Copier::Gptk, SwitchStep::Gptk);
        let dxmt = has_work(Copier::Dxmt, SwitchStep::Dxmt);
        bottle.restorable = [(gptk, Copier::Gptk), (dxmt, Copier::Dxmt)]
            .into_iter()
            .filter_map(|(has, copier)| has.then_some(copier))
            .collect();
        bottle.dxmt_card = dxmt_card(&bottle);
        bottle
    }

    pub fn find_yaagl(&self) -> Vec<YaaglInstall> {
        yaagl::find(&self.paths.application_support)
    }

    /// Reasons patching `install` must not start now, as sentences a person
    /// can act on. Apply and restore refuse on the same conditions.
    pub fn preflight(&self, install: &CrossOverInstall, identity: &GpuIdentity) -> Vec<Blocker> {
        install.blockers(
            self.processes.as_ref(),
            &self.identity_targets(install, identity),
        )
    }

    /// What the files that hide WINELOADER from games hold in `install`.
    pub fn wineloader_status(&self, install: &CrossOverInstall) -> Report {
        wineloader::status(&install.wineloader_files(&self.paths), self.signer.as_ref())
    }

    /// Hides WINELOADER from the games of the CrossOver at `runner`, or
    /// shows it again by putting the kept originals back. Refused on the
    /// conditions any patch of the install is, and for Yaagl.
    pub fn set_wineloader_hidden(
        &self,
        runner: &Path,
        hidden: bool,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install = self.crossover_only(runner, "hiding WINELOADER is for CrossOver only")?;
        let files = install.wineloader_files(&self.paths);
        let (existing, created) = files.paths();
        self.may_write(&install, &existing, &created)?;
        sink.step(if hidden {
            "Hiding WINELOADER from games"
        } else {
            "Putting WINELOADER back"
        });
        let report = wineloader::set(&files, hidden, self.signer.as_ref(), self.checker.as_ref());
        Ok(finished(sink, &install, report))
    }

    /// What CrossOver's launcher in `install` holds of the patch that
    /// starts its launcher apps with the bottle's variables.
    pub fn launcher_env_status(&self, install: &CrossOverInstall) -> Report {
        launcher_env::status(&install.launcher_env_files(&self.paths))
    }

    /// Has CrossOver at `runner` start its launcher apps with the bottle's
    /// variables, or start them as it ships by writing its launcher from
    /// the kept original again. Refused on the conditions any patch of the
    /// install is, and for Yaagl, which has no launcher apps.
    pub fn set_launcher_env(
        &self,
        runner: &Path,
        on: bool,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install = self.crossover_only(
            runner,
            "starting launcher apps with the bottle's variables is for CrossOver only",
        )?;
        let files = install.launcher_env_files(&self.paths);
        let (existing, created) = files.paths();
        self.may_write(&install, &existing, &created)?;
        sink.step(if on {
            "Starting launcher apps with the bottle's variables"
        } else {
            "Starting launcher apps as CrossOver ships"
        });
        let report = launcher_env::set(&files, on, self.checker.as_ref());
        if !on {
            self.put_back_held();
        }
        Ok(finished(sink, &install, report))
    }

    /// What CrossOver's launcher in `install` holds of the line that turns
    /// on multi frame generation, and which kinds of bottle can use it.
    pub fn frame_generation_status(&self, install: &CrossOverInstall) -> FrameGenerationView {
        let ray_tracing = ray_tracing::view(&self.ray_tracing_files(install), self.signer.as_ref());
        frame_generation::view(
            &install.launcher_env_files(&self.paths).script,
            &ray_tracing,
            self.dlss_unavailable(),
        )
    }

    /// Has Cuvee's D3DMetal library make 3x and 4x frame generation in
    /// every D3DMetal bottle of the CrossOver at `runner`, or stop. Refused
    /// on the conditions any patch of the install is, for Yaagl, and, when
    /// turning on, where no kind of bottle can use it as the disk reads
    /// now: a ray tracing switch turned on earlier in the same run counts.
    /// Turning on puts this Cuvee's library in place of an earlier one's
    /// first.
    pub fn set_frame_generation(
        &self,
        runner: &Path,
        on: bool,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install =
            self.crossover_only(runner, "multi frame generation is for CrossOver only")?;
        let files = install.launcher_env_files(&self.paths);
        let libraries = self.ray_tracing_files(&install);
        let view = self.frame_generation_status(&install);
        let updates = on && view.earlier_library;
        let (mut existing, mut created) = files.paths();
        if updates {
            let (beside, kept) = libraries.wine.paths();
            existing.extend(beside);
            created.extend(kept);
        }
        self.may_write(&install, &existing, &created)?;
        let updated = updates.then(|| {
            sink.step("Updating the library that makes the frames");
            ray_tracing::update(&libraries, self.signer.as_ref())
        });
        sink.step(if on {
            "Turning on multi frame generation"
        } else {
            "Turning off multi frame generation"
        });
        let checker = self.checker.as_ref();
        let report = match updated {
            Some(update) => {
                frame_generation::turn_on_updated(&files.script, &view, update, checker)
            }
            None => frame_generation::set(&files.script, &view, on, checker),
        };
        Ok(finished(sink, &install, report))
    }

    /// Paces multi frame generation's frames to the display in every
    /// D3DMetal bottle of the CrossOver at `runner`, the default, or shows
    /// them as made. Refused on the conditions any patch of the install is,
    /// for Yaagl, and, when stopping, while multi frame generation is off as
    /// the disk reads now: turned on earlier in the same run counts.
    pub fn set_frame_pacing(
        &self,
        runner: &Path,
        paced: bool,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install = self.crossover_only(runner, "frame pacing is for CrossOver only")?;
        let files = install.launcher_env_files(&self.paths);
        let (existing, created) = files.paths();
        self.may_write(&install, &existing, &created)?;
        sink.step(if paced {
            "Pacing frames to the display"
        } else {
            "Showing frames as made"
        });
        let view = self.frame_generation_status(&install);
        let report =
            frame_generation::set_pacing(&files.script, &view, paced, self.checker.as_ref());
        Ok(finished(sink, &install, report))
    }

    /// What the files that fill in the CPU features Rosetta lacks hold in
    /// `install`.
    pub fn cpu_features_status(&self, install: &CrossOverInstall) -> Report {
        let folder = self.library_folder(install, Arch::Intel);
        rosetta_cpu::status(&folder, self.signer.as_ref())
    }

    /// Fills in the CPU features Rosetta lacks for the Intel bottles of the
    /// CrossOver at `runner`, or takes that out again. Refused on the
    /// conditions any patch of the install is, and for Yaagl.
    pub fn set_cpu_features(
        &self,
        runner: &Path,
        on: bool,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install =
            self.crossover_only(runner, "filling in CPU features is for CrossOver only")?;
        let folder = self.library_folder(&install, Arch::Intel);
        let (existing, created) = folder.paths();
        self.may_write(&install, &existing, &created)?;
        sink.step(if on {
            "Filling in the CPU features Rosetta lacks"
        } else {
            "Leaving the CPU features as Rosetta has them"
        });
        let report = rosetta_cpu::set(&folder, on, self.signer.as_ref());
        Ok(finished(sink, &install, report))
    }

    /// The folder of `arch`'s Wine the switches that load Cuvee's library
    /// write.
    fn library_folder(&self, install: &CrossOverInstall, arch: Arch) -> Folder {
        let [intel, arm] = &self.libraries;
        let bundled = match arch {
            Arch::Intel => intel,
            Arch::Arm => arm,
        };
        install.library_folder(
            &self.paths,
            arch,
            bundled.clone(),
            self.d3dmetal_library.clone(),
        )
    }

    /// The folders of both of `install`'s Wines, as [`Engine::library_folder`].
    fn library_files(&self, install: &CrossOverInstall) -> library::Files {
        library::Files {
            intel: self.library_folder(install, Arch::Intel),
            arm: self.library_folder(install, Arch::Arm),
        }
    }

    /// Has Metal keep `size` of compiled shaders for each game of the
    /// CrossOver at `runner`, in every kind of bottle it can, or with no
    /// size leaves macOS's own limit again. Refused on the conditions any
    /// patch of the install is, and for Yaagl.
    pub fn set_shader_cache(
        &self,
        runner: &Path,
        size: Option<ShaderCacheSize>,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install = self.crossover_only(
            runner,
            "keeping more compiled shaders is for CrossOver only",
        )?;
        let files = self.library_files(&install);
        let (existing, created) = files.paths();
        self.may_write(&install, &existing, &created)?;
        sink.step(if size.is_some() {
            "Keeping more compiled shaders"
        } else {
            "Leaving the shader limit as macOS has it"
        });
        let limits = Limits::new(self.shader_probe.as_ref());
        let report = shader_cache::set(&files, size, &limits, self.signer.as_ref());
        if size.is_none() {
            self.put_back_held();
        }
        Ok(finished(sink, &install, report))
    }

    /// Puts back the Metal folders the launcher block set aside and no
    /// library put back, once a switch it needs is turned off: the block
    /// sets none aside after, so nothing else would. Every launcher app is
    /// stopped by then, as no runner in use is changed.
    fn put_back_held(&self) {
        if let Some(caches) = &self.paths.caches {
            launcher_env::put_back_held(caches);
        }
    }

    fn ray_tracing_files(&self, install: &CrossOverInstall) -> ray_tracing::Files {
        ray_tracing::Files {
            wine: self.library_files(install),
            gptk: gptk::install::current_dir(install),
            d3dmetal_in_arm: install.d3dmetal_in_arm(),
        }
    }

    /// Keeps games with ray tracing running that D3DMetal stops, in every
    /// kind of bottle of the CrossOver at `runner` it can, or takes that
    /// out again. Refused on the conditions any patch of the install is,
    /// and for Yaagl.
    pub fn set_ray_tracing(
        &self,
        runner: &Path,
        on: bool,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install =
            self.crossover_only(runner, "fixing ray tracing crashes is for CrossOver only")?;
        let files = self.ray_tracing_files(&install);
        let (existing, created) = files.wine.paths();
        self.may_write(&install, &existing, &created)?;
        sink.step(if on {
            "Fixing ray tracing crashes"
        } else {
            "Leaving ray tracing as D3DMetal has it"
        });
        let report = ray_tracing::set(&files, on, self.signer.as_ref());
        Ok(finished(sink, &install, report))
    }

    /// What the switch that fixes in-game videos holds in `install`: its
    /// builds of winegstreamer.dll, the decoder plugin and its line.
    pub fn video_decoder_status(&self, install: &CrossOverInstall) -> Report {
        video_decoder::status(&self.video_decoder_files(install), self.signer.as_ref())
    }

    fn video_decoder_files(&self, install: &CrossOverInstall) -> video_decoder::Files {
        install.video_decoder_files(&self.paths, self.gst_plugin.clone())
    }

    /// Whether a CrossOver other than `install` holds the decoder plugin's
    /// line: each one in the usual places or read before, read from disk
    /// now. One that is gone does not; one that cannot be read may, so it
    /// says why instead.
    fn others_hold_gst_line(
        &self,
        install: &CrossOverInstall,
    ) -> std::result::Result<bool, String> {
        let mut apps: BTreeSet<PathBuf> = self
            .crossovers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        apps.extend(crossover::bundles(&self.paths));
        apps.remove(&install.app);
        for app in apps.iter().filter(|app| app.exists()) {
            let other = crossover::inspect(app)
                .map_err(|e| format!("{} could not be read ({e})", app.display()))?;
            if crate::gst_plugin::holds_line(&other.launcher_env_files(&self.paths).script)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Fixes in-game videos for the games of the CrossOver at `runner`, or
    /// puts its own video decoder back from the kept originals and takes
    /// the decoder plugin out when no other CrossOver uses it. Refused on
    /// the conditions any patch of the install is, and for Yaagl.
    pub fn set_video_decoder(
        &self,
        runner: &Path,
        on: bool,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let install = self.crossover_only(runner, "fixing in-game videos is for CrossOver only")?;
        let files = self.video_decoder_files(&install);
        let (existing, created) = files.paths();
        self.may_write(&install, &existing, &created)?;
        sink.step(if on {
            "Fixing in-game videos"
        } else {
            "Putting CrossOver's video decoder back"
        });
        let report = video_decoder::set(
            &files,
            on,
            self.signer.as_ref(),
            self.checker.as_ref(),
            &|| self.others_hold_gst_line(&install),
        );
        Ok(finished(sink, &install, report))
    }

    /// The CrossOver at `runner`, admitted for a patch only CrossOver
    /// takes; `yaagl` says why Yaagl does not.
    fn crossover_only(&self, runner: &Path, yaagl: &str) -> Result<CrossOverInstall> {
        self.admit(std::iter::once(runner))?;
        if yaagl::inspect(runner).is_some() {
            return Err(Error::NotRunner {
                path: runner.to_path_buf(),
                why: yaagl.into(),
            });
        }
        crossover::inspect(runner).map_err(|e| match e {
            Error::NotCrossOver { path, why } => Error::NotRunner { path, why },
            e => e,
        })
    }

    /// Refuses while `install` is in use, while a file in `existing` or a
    /// kept file in `created` is not writable, or while macOS's app
    /// management keeps Cuvee out of their folders.
    fn may_write(
        &self,
        install: &CrossOverInstall,
        existing: &[PathBuf],
        created: &[PathBuf],
    ) -> Result<()> {
        let mut reasons = install.blockers(self.processes.as_ref(), &[]);
        reasons.extend(crossover::not_writable(existing, created));
        if reasons.is_empty() {
            let dirs: Vec<PathBuf> = existing
                .iter()
                .filter_map(|file| file.parent().map(Path::to_path_buf))
                .collect();
            reasons = self.app_management(&dirs);
        }
        if reasons.is_empty() {
            Ok(())
        } else {
            Err(Error::Blocked { reasons })
        }
    }

    /// Wine's files and D3DMetal in every GPTK folder that has one: what a
    /// GPU identity job on `install` writes.
    fn identity_targets(&self, install: &CrossOverInstall, identity: &GpuIdentity) -> Vec<Target> {
        let mut targets = install
            .wine_targets(&self.paths, identity)
            .unwrap_or_default();
        for gptk in &install.gptk {
            if let Ok(target) = install.d3dmetal_target(&self.paths, gptk, identity) {
                targets.push(target);
            }
        }
        targets
    }

    /// State of Wine's identity (winemac.so, win32u.so) against `identity`.
    pub fn wine_identity_status(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let targets = install.wine_targets(&self.paths, identity)?;
        Ok(Report::new(
            targets
                .iter()
                .map(|t| patch::status(t, self.signer.as_ref()))
                .collect(),
        ))
    }

    pub fn apply_wine_identity(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let targets = install.wine_targets(&self.paths, identity)?;
        self.guarded(install, &targets, |t| patch::apply(t, self.signer.as_ref()))
    }

    pub fn restore_wine_identity(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let targets = install.wine_targets(&self.paths, identity)?;
        self.guarded(install, &targets, |t| {
            patch::restore(t, self.signer.as_ref())
        })
    }

    /// State of D3DMetal's NVAPI identity in one GPTK folder.
    pub fn d3dmetal_identity_status(
        &self,
        install: &CrossOverInstall,
        gptk: &GptkDir,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let target = install.d3dmetal_target(&self.paths, gptk, identity)?;
        Ok(Report::new(vec![patch::status(
            &target,
            self.signer.as_ref(),
        )]))
    }

    pub fn apply_d3dmetal_identity(
        &self,
        install: &CrossOverInstall,
        gptk: &GptkDir,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let target = install.d3dmetal_target(&self.paths, gptk, identity)?;
        self.guarded(install, &[target], |t| {
            patch::apply(t, self.signer.as_ref())
        })
    }

    pub fn restore_d3dmetal_identity(
        &self,
        install: &CrossOverInstall,
        gptk: &GptkDir,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        let target = install.d3dmetal_target(&self.paths, gptk, identity)?;
        self.guarded(install, &[target], |t| {
            patch::restore(t, self.signer.as_ref())
        })
    }

    /// Gives a bottle the DXGI identity its backend takes from settings,
    /// taking out what set wrote for CrossOver's other cards.
    pub fn set_bottle_identity(
        &self,
        bottle: &Bottle,
        identity: &GpuIdentity,
    ) -> Result<BottleChange> {
        bottle::set(bottle, identity, RunnerKind::CrossOver.identities())
    }

    /// Removes the settings set would write for any of CrossOver's cards,
    /// leaving the bottle's own.
    pub fn unset_bottle_identity(&self, bottle: &Bottle) -> Result<BottleChange> {
        bottle::unset(bottle, RunnerKind::CrossOver.identities())
    }

    /// Every runner found: CrossOver installs in the applications folders,
    /// then Yaagl folders.
    pub fn runners(&self) -> Vec<Runner> {
        let limits = Limits::new(self.shader_probe.as_ref());
        let mut found: Vec<Runner> = self
            .find_crossover()
            .iter()
            .map(|i| self.crossover_view(i, &limits))
            .collect();
        found.extend(self.find_yaagl().iter().map(|y| self.yaagl_view(y)));
        found
    }

    /// A runner picked by hand: a CrossOver app or a Yaagl folder.
    pub fn inspect_runner(&self, path: &Path) -> Result<Runner> {
        self.admit([path])?;
        if let Some(yaagl) = yaagl::inspect(path) {
            return Ok(self.yaagl_view(&yaagl));
        }
        let limits = Limits::new(self.shader_probe.as_ref());
        Ok(self.crossover_view(&crossover_runner(path)?, &limits))
    }

    /// Bottles of the CrossOver family, judged against its identity.
    pub fn bottles(&self) -> Result<Vec<Bottle>> {
        self.find_bottles(RunnerKind::CrossOver.identities())
    }

    /// A bottle folder picked by hand, judged against the identity of its
    /// family. Only CrossOver has bottles: Yaagl's prefix is part of the
    /// Yaagl runner.
    pub fn bottle_at(&self, dir: &Path) -> Result<Bottle> {
        self.admit([dir])?;
        self.inspect_bottle(dir, RunnerKind::CrossOver.identities())
    }

    /// Refuses the first of `paths`, each named by the caller, that this
    /// engine may not read: on a sample disk one off it, so a sample reads
    /// the disk alone whoever calls; on the Mac every path is taken.
    fn admit<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) -> Result<()> {
        paths
            .into_iter()
            .try_for_each(|path| self.paths.admits_pick(path))
    }

    /// `install` as the window shows it, with what `limits`, shared by every
    /// runner of one read, says of Metal.
    fn crossover_view(&self, install: &CrossOverInstall, limits: &Limits) -> Runner {
        self.crossovers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(install.app.clone());
        let kind = RunnerKind::CrossOver;
        let (wine, card) = by_card(kind, |identity| {
            self.wine_identity_status(install, identity)
        });
        let earlier_card = earlier_card(kind, &wine);
        let signer = self.signer.as_ref();
        let wineloader_files = install.wineloader_files(&self.paths);
        let wineloader = wineloader::status(&wineloader_files, signer);
        let launcher_env_files = install.launcher_env_files(&self.paths);
        let launcher_env = launcher_env::status(&launcher_env_files);
        let cpu_folder = self.library_folder(install, Arch::Intel);
        let cpu_features = rosetta_cpu::status(&cpu_folder, signer);
        let shader_cache = shader_cache::view(
            &self.library_files(install),
            limits,
            self.shader_probe.free_bytes(),
            signer,
        );
        let ray_tracing = ray_tracing::view(&self.ray_tracing_files(install), signer);
        let (video_decoder, video_reach) =
            video_decoder::view(&self.video_decoder_files(install), signer);
        let frame_generation = frame_generation::view(
            &launcher_env_files.script,
            &ray_tracing,
            self.dlss_unavailable(),
        );
        let reach = Reaches {
            frame_generation: frame_generation::reach(&frame_generation),
            wineloader: wineloader::reach(&wineloader_files, &wineloader),
            launcher_env: launcher_env::reach(&launcher_env_files, &launcher_env),
            cpu_features: rosetta_cpu::reach(&cpu_folder, &cpu_features),
            shader_cache: shader_cache::reach(&shader_cache),
            ray_tracing: ray_tracing::reach(&ray_tracing),
            video_decoder: video_reach,
        };
        Runner {
            kind: RunnerKind::CrossOver,
            name: install.name.clone(),
            path: install.app.clone(),
            version: (!install.version.is_empty()).then(|| install.version.clone()),
            wine_version: install
                .wine_unix_dir
                .as_deref()
                .and_then(runner::wine_version),
            wine: wine.unwrap_or_else(unsupported),
            card,
            earlier_card,
            gptk: install
                .gptk
                .iter()
                .map(|g| self.gptk_view(install, g))
                .collect(),
            dxmt_present: install.dxmt_dir.is_some(),
            arm_bottles: install.wine_arm64_unix_dir.is_some(),
            d3dmetal_in_arm: install.d3dmetal_in_arm(),
            render_backend: None,
            wineloader: Some(wineloader),
            launcher_env: Some(launcher_env),
            cpu_features: Some(cpu_features),
            shader_cache: Some(shader_cache),
            ray_tracing: Some(ray_tracing),
            video_decoder: Some(video_decoder),
            frame_generation: Some(frame_generation),
            reach: Some(reach),
            blockers: self.preflight(install, kind.identity(Card::DEFAULT)),
        }
    }

    /// One GPTK folder of `install` as the window shows it.
    pub(crate) fn gptk_view(&self, install: &CrossOverInstall, gptk: &GptkDir) -> GptkView {
        let (identity, card) = by_card(RunnerKind::CrossOver, |identity| {
            self.d3dmetal_identity_status(install, gptk, identity)
        });
        let root = signing::kept_root(&self.paths.signing());
        let dlls = gptk::install::dlls(&gptk.dir, root.as_ref());
        let kind = gptk::install::kind(&gptk.dir);
        let cross = gptk::install::cross_dir(&gptk.dir);
        let cross_architecture =
            (kind == gptk::GptkKind::Current && cross.is_dir()).then(|| CrossArchitectureView {
                source: gptk::install::cross_source(&self.paths, install, &cross, root.as_ref()),
                original_kept: gptk::install::cross_kept(&self.paths, install),
                dir: cross,
            });
        GptkView {
            dir: gptk.dir.clone(),
            d3dmetal_version: gptk.d3dmetal_version.clone(),
            identity: identity.unwrap_or_else(unsupported),
            card,
            kind,
            source: gptk::install::source(&self.paths, install, &gptk.dir, &dlls),
            original_kept: kind == gptk::GptkKind::Current
                && gptk::install::original_kept(&self.paths, install),
            serves_arm: gptk::mirror::serves_arm(&gptk.dir),
            dlls,
            cross_architecture,
        }
    }

    fn yaagl_view(&self, install: &YaaglInstall) -> Runner {
        let kind = RunnerKind::Yaagl;
        let (wine, card) = by_card(kind, |identity| {
            self.yaagl_identity_status(install, identity)
        });
        let earlier_card = earlier_card(kind, &wine);
        Runner {
            kind: RunnerKind::Yaagl,
            name: install.name(),
            path: install.dir.clone(),
            version: None,
            wine_version: install
                .wine_unix_dir
                .as_deref()
                .and_then(runner::wine_version),
            wine: wine.unwrap_or_else(unsupported),
            card,
            earlier_card,
            gptk: Vec::new(),
            dxmt_present: install.dxmt_dir.is_some(),
            arm_bottles: false,
            d3dmetal_in_arm: false,
            render_backend: install.render_backend(&self.paths),
            wineloader: None,
            launcher_env: None,
            cpu_features: None,
            shader_cache: None,
            ray_tracing: None,
            video_decoder: None,
            frame_generation: None,
            reach: None,
            blockers: self.yaagl_preflight(install, kind.identity(Card::DEFAULT)),
        }
    }

    /// What each layer of the runner at `runner` tells a game about the
    /// GPU, read from its files as they are now, each layer judged against
    /// `card`, the card picked for the runner, with what makes it tell it.
    /// The rules are in the `games_see` module.
    pub fn games_see(&self, runner: &Path, card: Card) -> Result<GamesSee> {
        self.admit([runner])?;
        if let Some(install) = yaagl::inspect(runner) {
            return Ok(games_see::yaagl(&self.paths, &install, card));
        }
        let install = crossover_runner(runner)?;
        Ok(games_see::crossover(&self.paths, &install, card))
    }

    /// What each layer of the bottle at `bottle` tells a game about the GPU
    /// when the CrossOver at `runner` runs it, with the bottle's own
    /// settings, read from the files as they are now. A Yaagl folder runs no
    /// bottle.
    pub fn games_see_bottle(&self, bottle: &Path, runner: &Path, card: Card) -> Result<GamesSee> {
        self.admit([bottle, runner])?;
        let settings = bottle::gpu_settings(bottle)?;
        if yaagl::inspect(runner).is_some() {
            return Err(Error::NotRunner {
                path: runner.to_path_buf(),
                why: YAAGL_RUNS_NO_BOTTLE.into(),
            });
        }
        let install = crossover_runner(runner)?;
        Ok(games_see::bottle(
            &self.paths,
            &install,
            bottle,
            &settings,
            card,
        ))
    }

    /// Applies the identity of the runner's kind to the runner at
    /// `runner`, then to the bottles at `bottles`. The rules are in the
    /// `jobs` module.
    pub fn apply_identity(
        &self,
        runner: &Path,
        bottles: &[PathBuf],
        card: Card,
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let (install, bottles) = match self.prepare_job(runner, bottles)? {
            Prepared::Yaagl(install) => return Ok(self.yaagl_job(&install, Some(card), sink)),
            Prepared::CrossOver(install, bottles) => (install, bottles),
        };
        let identity = RunnerKind::CrossOver.identity(card);
        let runner = self.runner_step(&install, identity, true, sink);
        let gate = jobs::may_set_bottles(&install.name, &runner.wine.summary);
        let bottles = bottles
            .iter()
            .map(|b| self.bottle_step(b, identity, &gate, true, sink))
            .collect();
        Ok(JobReport { runner, bottles })
    }

    /// Restores the runner at `runner`, then takes the identity out of the
    /// bottles at `bottles` unless a CrossOver install still reports it.
    pub fn restore_identity(
        &self,
        runner: &Path,
        bottles: &[PathBuf],
        sink: &dyn JobSink,
    ) -> Result<JobReport> {
        let (install, bottles) = match self.prepare_job(runner, bottles)? {
            Prepared::Yaagl(install) => return Ok(self.yaagl_job(&install, None, sink)),
            Prepared::CrossOver(install, bottles) => (install, bottles),
        };
        // Every card is a form the default card's targets recognise.
        let identity = RunnerKind::CrossOver.identity(Card::DEFAULT);
        let runner = self.runner_step(&install, identity, false, sink);
        let mut family = self.find_crossover();
        if !family.iter().any(|i| i.app == install.app) {
            family.push(install.clone());
        }
        let still: Vec<String> = family
            .iter()
            .filter(|i| {
                self.wine_identity_status(i, identity)
                    .is_ok_and(|r| jobs::reports_identity(&r.summary))
            })
            .map(|i| i.name.clone())
            .collect();
        let gate = jobs::may_unset_bottles(&still);
        let bottles = bottles
            .iter()
            .map(|b| self.bottle_step(b, identity, &gate, false, sink))
            .collect();
        Ok(JobReport { runner, bottles })
    }

    /// Checks everything a job names, then the blockers, before anything is
    /// touched.
    fn prepare_job(&self, runner: &Path, bottles: &[PathBuf]) -> Result<Prepared> {
        self.admit(std::iter::once(runner).chain(bottles.iter().map(PathBuf::as_path)))?;
        if let Some(install) = yaagl::inspect(runner) {
            if let Some(bottle) = bottles.first() {
                return Err(Error::NoBottles {
                    path: bottle.clone(),
                    runner: runner.to_path_buf(),
                });
            }
            let reasons = self.yaagl_preflight(&install, RunnerKind::Yaagl.identity(Card::DEFAULT));
            if !reasons.is_empty() {
                return Err(Error::Blocked { reasons });
            }
            return Ok(Prepared::Yaagl(install));
        }
        let install = crossover::inspect(runner).map_err(|e| match e {
            Error::NotCrossOver { path, why } => Error::NotRunner { path, why },
            e => e,
        })?;
        let bottles = bottles
            .iter()
            .map(|dir| self.inspect_bottle(dir, RunnerKind::CrossOver.identities()))
            .collect::<Result<Vec<_>>>()?;
        let identity = RunnerKind::CrossOver.identity(Card::DEFAULT);
        let mut reasons = self.preflight(&install, identity);
        reasons.extend(self.bottles_in_use(&bottles));
        if reasons.is_empty() {
            reasons =
                self.app_management(&written_dirs(&self.identity_targets(&install, identity)));
        }
        if !reasons.is_empty() {
            return Err(Error::Blocked { reasons });
        }
        Ok(Prepared::CrossOver(install, bottles))
    }

    /// A blocker for each Windows process with files open in one of
    /// `bottles`, which a job then must not write.
    pub(crate) fn bottles_in_use(&self, bottles: &[Bottle]) -> Vec<Blocker> {
        bottles
            .iter()
            .flat_map(|bottle| crossover::wine_in(self.processes.as_ref(), &bottle.dir))
            .collect()
    }

    /// Whether each runner at `paths` runs now: the blockers a check of the
    /// disk gives it for its app, launcher or Wine running, and only those,
    /// with the crash handlers left running on its Wine. It reads none of a
    /// runner's patched files, and lists the processes once for all of
    /// them, so the window can ask often. The open files of every process,
    /// which only a possible handler needs, come from an earlier read while
    /// the runners' own programs and the Windows processes are the same,
    /// for up to [`REUSE_OPEN_FILES`](crate::REUSE_OPEN_FILES).
    pub fn running(&self, paths: &[PathBuf]) -> Vec<RunnerRunning> {
        let watched: Vec<Option<Watched>> = paths.iter().map(|path| self.watched(path)).collect();
        let own = |all: &[PathBuf]| -> Vec<PathBuf> {
            watched
                .iter()
                .flatten()
                .flat_map(|runner| runner.own(&self.paths, all))
                .collect()
        };
        let fresh = crossover::ReadOnce::new(self.processes.as_ref());
        let reusing = crash_handlers::Reusing::new(&fresh, &self.open_files, Instant::now(), &own);
        let processes = crossover::ReadOnce::new(&reusing);
        paths
            .iter()
            .zip(&watched)
            .map(|(path, runner)| {
                let Some(runner) = runner else {
                    return RunnerRunning {
                        path: path.clone(),
                        blockers: None,
                        handlers: Vec::new(),
                        only_handlers: false,
                    };
                };
                let handlers = crash_handlers::left(path, self.paths.caches.as_deref(), &processes);
                let executables = processes
                    .executables()
                    .ok()
                    .map(|all| runner.own(&self.paths, &all));
                let wine: Vec<WineProcess> = processes
                    .wine_processes()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|process| process.uses(path))
                    .collect();
                RunnerRunning {
                    path: path.clone(),
                    blockers: Some(runner.running(&self.paths, &processes)),
                    only_handlers: crash_handlers::only_handlers(
                        &handlers,
                        executables.as_deref(),
                        &wine,
                    ),
                    handlers,
                }
            })
            .collect()
    }

    /// The runner at `path`, read only far enough to tell what runs from
    /// it; `None` where the engine knows none or may not read.
    fn watched(&self, path: &Path) -> Option<Watched> {
        self.admit([path]).ok()?;
        match yaagl::inspect(path) {
            Some(yaagl) => Some(Watched::Yaagl(yaagl)),
            None => crossover::inspect(path).ok().map(Watched::CrossOver),
        }
    }

    /// Windows processes still running on a Wine that has been removed, as
    /// ones a CrossOver left behind that is deleted or in the Trash. None
    /// when the processes cannot be listed; the check before a job reports
    /// that.
    pub fn leftover_wine_processes(&self) -> Vec<WineProcess> {
        leftovers(self.processes.wine_processes().unwrap_or_default())
    }

    /// Bytes the GPTK images and DXMT builds kept for reuse take.
    pub fn kept_downloads_size(&self) -> Result<u64> {
        downloads::size(&self.paths)
    }

    /// Removes every GPTK image and DXMT build kept for reuse, and returns
    /// the bytes they took. The next install of each downloads it again.
    pub fn clear_kept_downloads(&self) -> Result<u64> {
        downloads::clear(&self.paths)
    }

    /// Force Quits each of `pids` that is still a leftover Wine process,
    /// one result per pid in the order given, a repeated pid once.
    ///
    /// The processes are listed again first and only a pid that is a
    /// leftover now is signalled: one reused since by a process of an
    /// installed Wine, or by one that is no Wine's, is never touched. Each one
    /// signalled is then looked for until it is gone.
    pub fn force_quit_leftovers(&self, pids: &[u32]) -> Vec<QuitResult> {
        let mut seen = BTreeSet::new();
        let pids: Vec<u32> = pids
            .iter()
            .copied()
            .filter(|pid| seen.insert(*pid))
            .collect();
        if pids.is_empty() {
            return Vec::new();
        }
        let listed = match self.processes.wine_processes() {
            Ok(listed) => listed,
            Err(why) => {
                return pids
                    .into_iter()
                    .map(|pid| QuitResult {
                        pid,
                        name: None,
                        outcome: QuitOutcome::Failed {
                            why: format!(
                                "pid {pid} was left running: the Wine processes could not be listed ({why})."
                            ),
                        },
                    })
                    .collect();
            }
        };
        let leftovers = leftovers(listed.clone());
        let named = |pid: u32, among: &[WineProcess]| {
            among
                .iter()
                .find(|process| process.pid == pid)
                .map(|process| process.name.clone())
        };
        let sent: Vec<Asked> = pids
            .into_iter()
            .map(|pid| match named(pid, &leftovers) {
                Some(name) => Asked {
                    pid,
                    name: Some(name),
                    sent: Ok(self.processes.force_quit(pid)),
                },
                None => {
                    let name = named(pid, &listed);
                    Asked {
                        pid,
                        sent: Err(if name.is_some() {
                            QuitOutcome::NotLeftover
                        } else {
                            QuitOutcome::Gone
                        }),
                        name,
                    }
                }
            })
            .collect();
        self.ended(sent)
    }

    /// Force Quits each of `handlers` that the runner at `runner` still has
    /// left running, as [`Self::running`] listed them: one result per pid
    /// in the order given, a repeated pid once.
    ///
    /// The processes are listed again first and the same rules applied: a
    /// pid is signalled only while it is still that handler of that game,
    /// on that runner, its game closed and its cache held by no other
    /// program. Each one signalled is then looked for until it is gone.
    pub fn force_quit_handlers(&self, runner: &Path, handlers: &[LeftHandler]) -> Vec<QuitResult> {
        let mut seen = BTreeSet::new();
        let handlers: Vec<&LeftHandler> = handlers.iter().filter(|h| seen.insert(h.pid)).collect();
        if handlers.is_empty() {
            return Vec::new();
        }
        let processes = crossover::ReadOnce::new(self.processes.as_ref());
        let listed = match (self.watched(runner), &self.paths.caches) {
            (None, _) => Err(format!(
                "no runner Cuvee knows is at {} any more",
                runner.display()
            )),
            (Some(_), None) => Err("the folder macOS keeps shaders in is not known".to_owned()),
            (Some(_), Some(caches)) => processes
                .wine_processes()
                .map(|listed| (caches, listed))
                .map_err(|why| format!("the Wine processes could not be listed ({why})")),
        };
        let sent = handlers
            .into_iter()
            .map(|asked| {
                let label = QuitResult::label(asked.pid, Some(&asked.name));
                let left = |why: String| QuitOutcome::LeftRunning {
                    why: format!("{label} was left running: {why}."),
                };
                let (caches, listed) = match &listed {
                    Ok(listing) => listing,
                    Err(why) => {
                        return Asked {
                            pid: asked.pid,
                            name: Some(asked.name.clone()),
                            sent: Err(left(why.clone())),
                        };
                    }
                };
                let Some(process) = listed.iter().find(|p| p.pid == asked.pid) else {
                    return Asked {
                        pid: asked.pid,
                        name: Some(asked.name.clone()),
                        sent: Err(QuitOutcome::Gone),
                    };
                };
                let sent = match crash_handlers::judge(process, runner, caches, listed, &processes)
                {
                    Ok(now) if now == *asked => Ok(self.processes.force_quit(asked.pid)),
                    Ok(_) => Err(left(format!(
                        "it is no longer the crash handler of {} that was listed",
                        asked.game
                    ))),
                    Err(why) => Err(left(why)),
                };
                Asked {
                    pid: asked.pid,
                    name: Some(asked.name.clone()),
                    sent,
                }
            })
            .collect();
        self.ended(sent)
    }

    /// What came of each of `sent`: those signalled are looked for until
    /// they are gone.
    fn ended(&self, sent: Vec<Asked>) -> Vec<QuitResult> {
        let signalled: Vec<u32> = sent
            .iter()
            .filter(|asked| asked.sent.is_ok())
            .map(|asked| asked.pid)
            .collect();
        let still = if signalled.is_empty() {
            Ok(Vec::new())
        } else {
            self.still_running(&signalled)
        };
        sent.into_iter()
            .map(|Asked { pid, name, sent }| {
                let label = QuitResult::label(pid, name.as_deref());
                let outcome = match (sent, &still) {
                    (Err(outcome), _) => outcome,
                    (Ok(_), Err(why)) => QuitOutcome::Failed {
                        why: format!(
                            "{label} was sent Force Quit, but whether it ended could not be checked ({why})."
                        ),
                    },
                    (Ok(kill), Ok(still)) => match (kill, still.contains(&pid)) {
                        (Ok(()), false) => QuitOutcome::Quit,
                        // kill found no such process: it ended on its own.
                        (Err(_), false) => QuitOutcome::Gone,
                        (Ok(()), true) => QuitOutcome::Failed {
                            why: format!("{label} is still running after Force Quit."),
                        },
                        (Err(why), true) => QuitOutcome::Failed {
                            why: format!("{label} could not be force quit: {why}"),
                        },
                    },
                };
                QuitResult { pid, name, outcome }
            })
            .collect()
    }

    /// Those of `pids` the Wine processes still list, looked for up to
    /// [`QUIT_CHECKS`] times while any is.
    fn still_running(&self, pids: &[u32]) -> std::result::Result<Vec<u32>, String> {
        let listed = |listing: Vec<WineProcess>| -> Vec<u32> {
            pids.iter()
                .copied()
                .filter(|pid| listing.iter().any(|process| process.pid == *pid))
                .collect()
        };
        let mut still = listed(self.processes.wine_processes()?);
        for _ in 1..QUIT_CHECKS {
            if still.is_empty() {
                break;
            }
            std::thread::sleep(QUIT_CHECK_WAIT);
            still = listed(self.processes.wine_processes()?);
        }
        Ok(still)
    }

    /// A whole job on a Yaagl folder: its four parts as one runner target,
    /// and no bottles.
    /// `card` applies it; `None` restores.
    fn yaagl_job(
        &self,
        install: &YaaglInstall,
        card: Option<Card>,
        sink: &dyn JobSink,
    ) -> JobReport {
        let apply = card.is_some();
        let identity = RunnerKind::Yaagl.identity(card.unwrap_or(Card::DEFAULT));
        sink.step(if apply {
            "Patching Wine and DXMT's settings"
        } else {
            "Restoring Wine and DXMT's settings"
        });
        let signer = self.signer.as_ref();
        let wine = if apply {
            yaagl::apply(install, &self.paths, identity, signer)
        } else {
            yaagl::restore(install, &self.paths, identity, signer)
        }
        .unwrap_or_else(unsupported);
        log_files(sink, "", &wine.files);
        let outcome = if wine.files.is_empty() {
            jobs::TargetOutcome::Refused {
                reason: describe_unsupported(&wine.summary),
            }
        } else {
            jobs::fold(&wine.files)
        };
        sink.target_finished(&install.dir, &outcome);
        JobReport {
            runner: RunnerResult {
                path: install.dir.clone(),
                name: install.name(),
                outcome,
                wine,
                gptk: Vec::new(),
            },
            bottles: Vec::new(),
        }
    }

    /// Wine's files, then D3DMetal in every supported GPTK folder.
    fn runner_step(
        &self,
        install: &CrossOverInstall,
        identity: &GpuIdentity,
        apply: bool,
        sink: &dyn JobSink,
    ) -> RunnerResult {
        let act = |t: &Target| {
            if apply {
                patch::apply(t, self.signer.as_ref())
            } else {
                patch::restore(t, self.signer.as_ref())
            }
        };
        sink.step(if apply {
            "Patching Wine"
        } else {
            "Restoring Wine"
        });
        let wine = match install.wine_targets(&self.paths, identity) {
            Ok(targets) => Report::new(targets.iter().map(act).collect()),
            Err(e) => Report {
                files: Vec::new(),
                summary: Summary::Unsupported {
                    reason: e.to_string(),
                },
            },
        };
        log_files(sink, "", &wine.files);
        let mut gptk = Vec::new();
        for folder in &install.gptk {
            let Ok(target) = install.d3dmetal_target(&self.paths, folder, identity) else {
                continue;
            };
            let state = patch::status(&target, self.signer.as_ref());
            if let crate::report::FileState::Unrecognised { reason, .. } = &state.before {
                sink.log(&format!("{}: left out, {reason}", folder.dir.display()));
                continue;
            }
            sink.step(&format!(
                "{} D3DMetal in {}",
                if apply { "Patching" } else { "Restoring" },
                folder
                    .dir
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ));
            let report = Report::new(vec![act(&target)]);
            log_files(sink, "", &report.files);
            gptk.push(GptkResult {
                dir: folder.dir.clone(),
                report,
            });
        }
        let all: Vec<FileReport> = wine
            .files
            .iter()
            .chain(gptk.iter().flat_map(|g| &g.report.files))
            .cloned()
            .collect();
        let mut outcome = jobs::fold(&all);
        if all.is_empty() {
            outcome = jobs::TargetOutcome::Refused {
                reason: describe_unsupported(&wine.summary),
            };
        }
        sink.target_finished(&install.app, &outcome);
        RunnerResult {
            path: install.app.clone(),
            name: install.name.clone(),
            outcome,
            wine,
            gptk,
        }
    }

    fn bottle_step(
        &self,
        bottle: &Bottle,
        identity: &GpuIdentity,
        gate: &std::result::Result<(), String>,
        apply: bool,
        sink: &dyn JobSink,
    ) -> BottleResult {
        let result = match gate {
            Err(reason) => {
                sink.log(&format!("{}{reason}", jobs::bottle_prefix(&bottle.name)));
                jobs::left_alone(bottle, reason.clone())
            }
            Ok(()) => {
                let family = RunnerKind::CrossOver.identities();
                let change = if apply {
                    bottle::set(bottle, identity, family)
                } else {
                    bottle::unset(bottle, family)
                };
                for line in jobs::bottle_log(&bottle.name, &change) {
                    sink.log(&line);
                }
                let outcome = jobs::bottle_outcome(&change);
                BottleResult {
                    path: bottle.dir.clone(),
                    name: bottle.name.clone(),
                    outcome,
                    identity: bottle::inspect(&bottle.dir, family)
                        .map(|b| b.identity)
                        .unwrap_or_else(|_| bottle.identity.clone()),
                    change: change.ok(),
                }
            }
        };
        sink.target_finished(&result.path, &result.outcome);
        result
    }

    /// Reasons changing a Yaagl install must not start now.
    pub fn yaagl_preflight(&self, install: &YaaglInstall, identity: &GpuIdentity) -> Vec<Blocker> {
        let targets = install
            .wine_targets(&self.paths, identity)
            .unwrap_or_default();
        install.blockers(&self.paths, self.processes.as_ref(), &targets)
    }

    /// State of Yaagl's identity: winemac.so, win32u.so, dxmt.conf and
    /// DXMT's NVIDIA mode.
    pub fn yaagl_identity_status(
        &self,
        install: &YaaglInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        yaagl::status(install, &self.paths, identity, self.signer.as_ref())
    }

    /// Applies all of Yaagl's identity, or nothing when a part is missing or
    /// unknown.
    pub fn apply_yaagl_identity(
        &self,
        install: &YaaglInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        self.yaagl_guard(install, identity)?;
        yaagl::apply(install, &self.paths, identity, self.signer.as_ref())
    }

    /// Puts back all of Yaagl's original files and settings.
    pub fn restore_yaagl_identity(
        &self,
        install: &YaaglInstall,
        identity: &GpuIdentity,
    ) -> Result<Report> {
        self.yaagl_guard(install, identity)?;
        yaagl::restore(install, &self.paths, identity, self.signer.as_ref())
    }

    fn yaagl_guard(&self, install: &YaaglInstall, identity: &GpuIdentity) -> Result<()> {
        let reasons = self.yaagl_preflight(install, identity);
        if reasons.is_empty() {
            Ok(())
        } else {
            Err(Error::Blocked { reasons })
        }
    }

    fn guarded(
        &self,
        install: &CrossOverInstall,
        targets: &[Target],
        act: impl Fn(&Target) -> crate::report::FileReport,
    ) -> Result<Report> {
        let mut reasons = install.blockers(self.processes.as_ref(), targets);
        if reasons.is_empty() {
            reasons = self.app_management(&written_dirs(targets));
        }
        if !reasons.is_empty() {
            return Err(Error::Blocked { reasons });
        }
        Ok(Report::new(targets.iter().map(act).collect()))
    }
}

mod dxmt_jobs;
mod gptk_jobs;
/// Why DLSS stays off below that macOS, for the jobs' tests.
#[cfg(test)]
pub(crate) use gptk_jobs::DLSS_NEEDS_MACOS;
/// The macOS DLSS needs, for the jobs' tests of multi frame generation and
/// the sample disks, which turn it on whatever macOS builds them.
#[cfg(any(test, feature = "test-support"))]
pub(crate) use gptk_jobs::METALFX_MACOS;
mod signing_chain;

/// The folders `targets` write into: where each binary and its companions
/// are replaced. A folder may come more than once; the probe tries each
/// bundle once.
fn written_dirs(targets: &[Target]) -> Vec<PathBuf> {
    targets
        .iter()
        .flat_map(|target| {
            std::iter::once(&target.installed.binary).chain(&target.installed.companions)
        })
        .filter_map(|file| file.parent().map(Path::to_path_buf))
        .collect()
}

/// The report of a runner patch's job on `install`, told to `sink`.
fn finished(sink: &dyn JobSink, install: &CrossOverInstall, report: Report) -> JobReport {
    log_files(sink, "", &report.files);
    let outcome = jobs::fold(&report.files);
    sink.target_finished(&install.app, &outcome);
    JobReport {
        runner: RunnerResult {
            path: install.app.clone(),
            name: install.name.clone(),
            outcome,
            wine: report,
            gptk: Vec::new(),
        },
        bottles: Vec::new(),
    }
}

/// The report against the card whose identity every file of `kind` holds,
/// with that card, by `report` against one identity; the report against the
/// default card when no card is held. Other cards are forms the default
/// card's targets know, so only a file patched as another card is read
/// again.
fn by_card(
    kind: RunnerKind,
    report: impl Fn(&GpuIdentity) -> Result<Report>,
) -> (Result<Report>, Option<Card>) {
    let first = report(kind.identity(Card::DEFAULT));
    match first.as_ref().map(|r| &r.summary) {
        Ok(Summary::Patched | Summary::PatchedUnsigned) => return (first, Some(Card::DEFAULT)),
        Ok(Summary::PatchedEarlierIdentity) => {}
        _ => return (first, None),
    }
    for card in Card::ALL.into_iter().filter(|card| *card != Card::DEFAULT) {
        let other = report(kind.identity(card));
        if let Ok(Summary::Patched | Summary::PatchedUnsigned) = other.as_ref().map(|r| &r.summary)
        {
            return (other, Some(card));
        }
    }
    (first, None)
}

/// The card an earlier tool's identity in Wine names, when `wine` reads as
/// one: [`by_card`] has already tried every card of Cuvee's, so what is
/// left is a tool's.
fn earlier_card(kind: RunnerKind, wine: &Result<Report>) -> Option<Card> {
    matches!(
        wine.as_ref().map(|r| &r.summary),
        Ok(Summary::PatchedEarlierIdentity)
    )
    .then(|| kind.earlier_card())
    .flatten()
}

#[cfg(test)]
mod tests;
