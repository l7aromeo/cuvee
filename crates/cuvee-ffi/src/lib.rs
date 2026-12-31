//! The Swift-facing surface of `cuvee-core`.
//!
//! Thin on purpose: each export calls one engine function and copies what it
//! returned into a shape Swift can hold. Every decision (which files a job
//! touches, in what order, what a target's outcome is) is the engine's.
//!
//! Every call blocks until the engine is done, and a job calls its listener
//! on the calling thread before it returns.
//!
//! UniFFI's generated scaffolding needs unsafe code, which is why the
//! workspace's `unsafe_code` lint is not inherited here.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod error;
mod handles;
mod types;
mod words;

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cuvee_core as core;

pub use error::{EngineError, KeyStoreError};
pub use handles::{CancelToken, CookieJar, KeyStore};
pub use types::{
    AppleCookie, Arch, Backend, Blocker, BlockerKind, Bottle, BottleChange, BottleIdentity,
    BottleResult, Card, Copier, CrossArchitectureFolder, DllSignature, DxmtArmView,
    DxmtBottleResult, DxmtBottles, DxmtBuild, DxmtBuilds, DxmtCommitBuild, DxmtJobReport,
    DxmtRelease, DxmtReleaseAsset, DxmtRunArtifact, DxmtRunnerResult, DxmtSource, DxmtView,
    FileOutcome, FileReport, FileState, FrameGeneration, FrontCover, FrontLeftOut, GamesSee,
    GptkBottleResult, GptkBottles, GptkFolder, GptkInstallResult, GptkJobReport, GptkKind,
    GptkLicence, GptkRelease, GptkResult, GptkSource, GraphicsLayer, IntelOnlyBuild, JobReport,
    Layer, LayerReport, LeftHandler, ListingDate, MirroredDll, NamedGame, NvapiIdentity,
    PatchReport, PatchSummary, Places, QuitOutcome, QuitResult, RayTracing, Reach, Reaches, Remedy,
    Runner, RunnerCard, RunnerKind, RunnerResult, RunnerRunning, ShaderCache, ShaderCacheCover,
    ShaderCacheLeftOut, SignatureState, TargetOutcome, Unsupported, Verdict, VersionOrder,
    WineProcess, WithheldBuild, WithheldRelease,
};

pub use words::{
    AppleSentences, GptkWords, apple_listing_not_json_sentence, apple_listing_with_file_sentence,
    apple_sentences, backend_title, bottle_left_alone, gptk_bottle_line, gptk_crossover_line,
    gptk_install_into_first, gptk_installing_into, gptk_left_alone,
    gptk_licence_not_agreed_sentence, gptk_putting_back_in, gptk_putting_back_into,
    gptk_putting_into, gptk_reusing_kept, gptk_words, io_failure_sentence,
    needs_app_management_sentence, nvapi_as_shipped_why,
};

use handles::ForeignKeyStore;

uniffi::setup_scaffolding!();

/// Version of the patching engine the app was built with.
#[uniffi::export]
pub fn core_version() -> String {
    core::version().to_owned()
}

/// The terms of the library in front of D3DMetal, the one part of Cuvee that
/// is not open source.
#[uniffi::export]
pub fn library_terms() -> String {
    core::LIBRARY_TERMS.to_owned()
}

/// A driver as read from a layer, written the way the window shows it.
#[uniffi::export]
pub fn shown_driver(read: String) -> String {
    core::shown_driver(&read)
}

/// How the GPTK version `installed` stands to `chosen`, both as Apple's
/// listing writes them; none when they rank alike or one is written another
/// way.
#[uniffi::export]
pub fn gptk_version_order(installed: String, chosen: String) -> Option<VersionOrder> {
    let [installed, chosen] = [installed, chosen].map(|text| core::GptkVersion::parse(&text));
    match installed?.cmp(&chosen?) {
        Ordering::Less => Some(VersionOrder::Older),
        Ordering::Greater => Some(VersionOrder::Newer),
        Ordering::Equal => None,
    }
}

/// The sizes a game's compiled shaders can be kept up to, in MiB, smallest
/// first.
#[uniffi::export]
pub fn shader_cache_sizes_mib() -> Vec<u32> {
    core::ShaderCacheSize::ALL
        .map(core::ShaderCacheSize::mib)
        .to_vec()
}

/// The size picked until the user picks another, in MiB.
#[uniffi::export]
pub fn shader_cache_default_mib() -> u32 {
    core::ShaderCacheSize::DEFAULT.mib()
}

/// Hears what a running job does. Implemented in Swift; called on the
/// thread that started the job, and never after the job has returned.
#[uniffi::export(with_foreign)]
pub trait JobListener: Send + Sync {
    /// The job started a step, such as "Patching Wine".
    fn step(&self, text: String);
    /// A line for the log.
    fn log(&self, line: String);
    /// One target of the job is done. Each target is reported exactly once:
    /// for an identity job the runner first, then each bottle in the order
    /// given; for a GPTK job each CrossOver, then each bottle, in the order
    /// given.
    fn target_finished(&self, path: String, outcome: TargetOutcome);
    /// How far a long step has come, such as a download: `done` of
    /// `total`, when the total is known.
    fn progress(&self, done: u64, total: Option<u64>);
}

/// Hands the engine's progress to a [`JobListener`].
struct Listening(Arc<dyn JobListener>);

impl core::JobSink for Listening {
    fn step(&self, text: &str) {
        self.0.step(text.to_owned());
    }

    fn log(&self, line: &str) {
        self.0.log(line.to_owned());
    }

    fn target_finished(&self, path: &Path, outcome: &core::TargetOutcome) {
        self.0
            .target_finished(types::text(path), outcome.clone().into());
    }

    fn progress(&self, done: u64, total: Option<u64>) {
        self.0.progress(done, total);
    }
}

fn path_bufs(texts: Vec<String>) -> Vec<PathBuf> {
    texts.into_iter().map(PathBuf::from).collect()
}

/// The patching engine for one user's folders.
#[derive(uniffi::Object)]
pub struct CuveeEngine {
    engine: core::Engine,
}

#[uniffi::export]
impl CuveeEngine {
    /// The engine for the user running the app: their applications, their
    /// CrossOver bottle folder, Yaagl's folders, and Cuvee's own folder for
    /// kept originals. The key that signs GPTK's DLLs is kept in
    /// `key_store`.
    #[uniffi::constructor]
    pub fn for_current_user(key_store: Arc<dyn KeyStore>) -> Result<Arc<Self>, EngineError> {
        let paths = core::Paths::for_current_user()?;
        Ok(CuveeEngine::with(paths, key_store))
    }

    /// An engine that takes `home` as the home folder, looks for apps only
    /// in `applications` and runs as if on macOS `macos_major`. For tests,
    /// which must never see what is installed on the machine they run on,
    /// nor which macOS it runs.
    #[uniffi::constructor]
    pub fn in_folders(
        home: String,
        applications: Vec<String>,
        key_store: Arc<dyn KeyStore>,
        macos_major: u32,
    ) -> Arc<Self> {
        let mut paths = core::Paths::under_home(Path::new(&home));
        paths.applications = path_bufs(applications);
        CuveeEngine::with_engine(
            core::Engine::new(paths).with_macos_major(Some(macos_major)),
            key_store,
        )
    }

    /// The engine for the app's sample mode, on a new copy of the made-up
    /// disk that `just sample-disk <scenario>` built for `scenario`, so each
    /// launch starts from the scenario as built. Every folder it
    /// reads and every write of this process stays on the disk, GitHub is
    /// read from the answers the disk holds, its processes are made up, and
    /// its signing key is kept in memory: it takes no key store, so sample
    /// mode never makes or reads a Keychain item. Refused when the disk is
    /// missing or is no sample disk, and when this process already runs on
    /// another.
    #[uniffi::constructor]
    pub fn sample(scenario: String) -> Result<Arc<Self>, EngineError> {
        let root = core::sample_launch(&scenario)?;
        Ok(Arc::new(CuveeEngine {
            engine: core::Engine::sample(&root)?,
        }))
    }

    /// Every runner found in its usual place.
    pub fn runners(&self) -> Vec<Runner> {
        self.engine.runners().into_iter().map(Into::into).collect()
    }

    /// The runner at a path the user picked.
    pub fn inspect_runner(&self, path: String) -> Result<Runner, EngineError> {
        Ok(self.engine.inspect_runner(Path::new(&path))?.into())
    }

    /// Every bottle in the bottle folder.
    pub fn bottles(&self) -> Result<Vec<Bottle>, EngineError> {
        Ok(self.engine.bottles()?.into_iter().map(Into::into).collect())
    }

    /// The bottle at a path the user picked, judged as [`Self::bottles`]
    /// judges the ones it finds.
    pub fn inspect_bottle(&self, path: String) -> Result<Bottle, EngineError> {
        Ok(self.engine.bottle_at(Path::new(&path))?.into())
    }

    /// Makes a runner report `card` and gives the listed bottles the
    /// matching settings. A runner without bottles, such as Yaagl, takes an
    /// empty list: its settings are part of the runner.
    pub fn apply_identity(
        &self,
        runner: String,
        bottles: Vec<String>,
        card: Card,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let bottles: Vec<PathBuf> = bottles.into_iter().map(PathBuf::from).collect();
        let report = self.engine.apply_identity(
            Path::new(&runner),
            &bottles,
            card.into(),
            &Listening(listener),
        )?;
        Ok(report.into())
    }

    /// Puts a runner's original files back and takes the identity out of the
    /// listed bottles, where no other install still needs it there.
    pub fn restore_identity(
        &self,
        runner: String,
        bottles: Vec<String>,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let bottles: Vec<PathBuf> = bottles.into_iter().map(PathBuf::from).collect();
        let report =
            self.engine
                .restore_identity(Path::new(&runner), &bottles, &Listening(listener))?;
        Ok(report.into())
    }

    /// Hides WINELOADER from the games of the CrossOver at `runner`, or
    /// shows it again by putting the kept originals back. Every file
    /// changes, or none does.
    pub fn set_wineloader_hidden(
        &self,
        runner: String,
        hidden: bool,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let report =
            self.engine
                .set_wineloader_hidden(Path::new(&runner), hidden, &Listening(listener))?;
        Ok(report.into())
    }

    /// Has the CrossOver at `runner` start its launcher apps with the
    /// bottle's variables, or start them as it ships again.
    pub fn set_launcher_env(
        &self,
        runner: String,
        on: bool,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let report = self
            .engine
            .set_launcher_env(Path::new(&runner), on, &Listening(listener))?;
        Ok(report.into())
    }

    /// Has Cuvee's D3DMetal library make the frames of multi frame generation
    /// in every D3DMetal bottle of the CrossOver at `runner` where DLSS is on,
    /// or stop.
    pub fn set_frame_generation(
        &self,
        runner: String,
        on: bool,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let report =
            self.engine
                .set_frame_generation(Path::new(&runner), on, &Listening(listener))?;
        Ok(report.into())
    }

    /// Paces multi frame generation's frames to the display in every
    /// D3DMetal bottle of the CrossOver at `runner` (`paced`, the default),
    /// or shows them as made.
    pub fn set_frame_pacing(
        &self,
        runner: String,
        paced: bool,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let report =
            self.engine
                .set_frame_pacing(Path::new(&runner), paced, &Listening(listener))?;
        Ok(report.into())
    }

    /// Fills in the CPU features Rosetta lacks for the Intel bottles of the
    /// CrossOver at `runner`, with the library this app holds, or takes
    /// that out again.
    pub fn set_cpu_features(
        &self,
        runner: String,
        on: bool,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let report = self
            .engine
            .set_cpu_features(Path::new(&runner), on, &Listening(listener))?;
        Ok(report.into())
    }

    /// Has each game of the CrossOver at `runner` keep up to `size_mib` MiB
    /// of compiled shaders, one of [`shader_cache_sizes_mib`], in each kind
    /// of bottle that can be covered; with no size leaves macOS's own limit
    /// again.
    pub fn set_shader_cache(
        &self,
        runner: String,
        size_mib: Option<u32>,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let size = size_mib.map(core::ShaderCacheSize::from_mib).transpose()?;
        let report =
            self.engine
                .set_shader_cache(Path::new(&runner), size, &Listening(listener))?;
        Ok(report.into())
    }

    /// Keeps games with ray tracing running that D3DMetal stops, in each
    /// kind of bottle of the CrossOver at `runner` that can be covered, or
    /// takes that out again.
    pub fn set_ray_tracing(
        &self,
        runner: String,
        on: bool,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let report = self
            .engine
            .set_ray_tracing(Path::new(&runner), on, &Listening(listener))?;
        Ok(report.into())
    }

    /// Fixes in-game videos for the games of the CrossOver at `runner`, by
    /// changing its Wine's video decoder and adding Cuvee's WMV and WMA
    /// decoder, or puts back what it shipped.
    pub fn set_video_decoder(
        &self,
        runner: String,
        on: bool,
        listener: Arc<dyn JobListener>,
    ) -> Result<JobReport, EngineError> {
        let report = self
            .engine
            .set_video_decoder(Path::new(&runner), on, &Listening(listener))?;
        Ok(report.into())
    }

    /// The GPTK releases Apple offers the signed-in Apple ID, newest first.
    /// `jar` is left as Apple left it, whether the call succeeds or not.
    pub fn list_gptk_releases(&self, jar: Arc<CookieJar>) -> Result<Vec<GptkRelease>, EngineError> {
        let releases = self.engine.list_gptk_releases(&mut jar.held())?;
        Ok(releases.into_iter().map(Into::into).collect())
    }

    /// DXMT's releases and the commit builds its mirror holds unchanged,
    /// each newest first. Needs no sign-in.
    pub fn list_dxmt_builds(&self) -> Result<DxmtBuilds, EngineError> {
        Ok(self.engine.list_dxmt_builds()?.into())
    }

    /// Downloads `build`, checks and signs it, and installs it into each
    /// runner at `runners`: a CrossOver app or a Yaagl data folder.
    /// `d3d12` puts Direct3D 12 into CrossOver. Each bottle of `bottles`
    /// gets DXMT's NVIDIA DLLs from the CrossOver they name, after the
    /// runners named are installed; with no runner named, no build is
    /// needed and nothing is downloaded. `cancel` stops the job
    /// between steps.
    pub fn install_dxmt(
        &self,
        build: Option<DxmtBuild>,
        runners: Vec<RunnerCard>,
        bottles: Option<DxmtBottles>,
        d3d12: bool,
        listener: Arc<dyn JobListener>,
        cancel: Arc<CancelToken>,
    ) -> Result<DxmtJobReport, EngineError> {
        let build: Option<core::DxmtBuild> = build.map(Into::into);
        let bottles = bottles.map(|named| (PathBuf::from(named.source), path_bufs(named.bottles)));
        let report = self.engine.install_dxmt(
            build.as_ref(),
            &types::runner_cards(runners),
            bottles
                .as_ref()
                .map(|(source, bottles)| core::DxmtBottles { source, bottles }),
            d3d12,
            &Listening(listener),
            &cancel.0,
        )?;
        Ok(report.into())
    }

    /// Puts back each runner's kept DXMT folder, onto the same runner build
    /// only.
    pub fn restore_dxmt(
        &self,
        runners: Vec<String>,
        bottles: Vec<String>,
        listener: Arc<dyn JobListener>,
    ) -> Result<DxmtJobReport, EngineError> {
        let report = self.engine.restore_dxmt(
            &path_bufs(runners),
            &path_bufs(bottles),
            &Listening(listener),
        )?;
        Ok(report.into())
    }

    /// The folders the engine reads runners and bottles from.
    pub fn places(&self) -> Places {
        (&self.engine).into()
    }

    /// Whether Cuvee's library in front of D3DMetal works on this Mac, which
    /// the switches for ray tracing and frame generation need: only where a
    /// Cuvee its author released is in the Applications folder, or in the one
    /// in the user's home.
    pub fn d3dmetal_library_works(&self) -> bool {
        self.engine.d3dmetal_library_works()
    }

    /// Refuses a folder or bundle the user picked that the engine may not
    /// use: on a sample disk, anything off it. Every call that takes a
    /// path refuses it too; the app asks first to say so as the pick is
    /// made.
    pub fn check_pick(&self, path: String) -> Result<(), EngineError> {
        Ok(self.engine.paths().admits_pick(Path::new(&path))?)
    }

    /// What installing GPTK into the CrossOvers at `apps` and the bottles
    /// at `bottles` would meet, read without changing anything: what a run
    /// refuses to start on, as it refuses, else for each bottle in order
    /// the reason a run would leave it alone, if any. App Management is
    /// not probed; only a run's write finds it. `source` is the CrossOver
    /// the bottles take GPTK from, which decides whether Arm bottles may.
    pub fn check_gptk(
        &self,
        apps: Vec<String>,
        bottles: Vec<String>,
        source: Option<String>,
    ) -> Result<Vec<Option<String>>, EngineError> {
        let source = source.map(PathBuf::from);
        Ok(self
            .engine
            .check_gptk(&path_bufs(apps), &path_bufs(bottles), source.as_deref())?)
    }

    /// Asks CrossOver again where it keeps its bottles, after its
    /// preferences changed. True when the folder moved: [`Self::places`]
    /// and [`Self::bottles`] then read the new one.
    pub fn reread_bottle_dir(&self) -> bool {
        self.engine.reread_bottle_dir().is_some()
    }

    /// Whether each runner at `paths` runs now, read without its files, so
    /// the window can ask often: see [`RunnerRunning`].
    pub fn running(&self, paths: Vec<String>) -> Vec<RunnerRunning> {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        self.engine
            .running(&paths)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Windows processes still running on a Wine that has been removed,
    /// such as ones a deleted CrossOver left behind. Empty when there are
    /// none or the processes cannot be listed.
    pub fn leftover_wine_processes(&self) -> Vec<WineProcess> {
        self.engine
            .leftover_wine_processes()
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Force quits each of `handlers` that the runner at `runner` still has
    /// left running, as [`Self::running`] listed them, one result per pid
    /// in the order given. A pid that is no longer that handler of that
    /// game, or whose game runs again, is left running.
    pub fn force_quit_handlers(
        &self,
        runner: String,
        handlers: Vec<LeftHandler>,
    ) -> Vec<QuitResult> {
        let handlers: Vec<core::LeftHandler> = handlers.into_iter().map(Into::into).collect();
        self.engine
            .force_quit_handlers(Path::new(&runner), &handlers)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Force quits each of `pids` that is still a leftover Wine process,
    /// one result per pid in the order given. A pid that belongs to
    /// an installed Wine is left running.
    pub fn force_quit_leftovers(&self, pids: Vec<u32>) -> Vec<QuitResult> {
        self.engine
            .force_quit_leftovers(&pids)
            .into_iter()
            .map(Into::into)
            .collect()
    }

    /// Opens or quits the sample disk's runner at `runner`, as the user
    /// would. Refused on an engine that is not on a sample disk, and for a
    /// runner off the disk.
    pub fn set_sample_running(&self, runner: String, running: bool) -> Result<(), EngineError> {
        Ok(self
            .engine
            .set_sample_running(Path::new(&runner), running)?)
    }

    /// Bytes the GPTK images and DXMT builds kept for reuse take.
    pub fn kept_downloads_size(&self) -> Result<u64, EngineError> {
        Ok(self.engine.kept_downloads_size()?)
    }

    /// Removes every GPTK image and DXMT build kept for reuse, and returns
    /// the bytes they took.
    pub fn clear_kept_downloads(&self) -> Result<u64, EngineError> {
        Ok(self.engine.clear_kept_downloads()?)
    }

    /// Whether `release`'s image is kept for reuse, so installing it
    /// downloads nothing. Changes nothing on disk.
    pub fn is_gptk_kept(&self, release: GptkRelease) -> Result<bool, EngineError> {
        Ok(self
            .engine
            .is_gptk_kept(&core::GptkRelease::try_from(release)?))
    }

    /// Where `release`'s build stands with the licence its kept image
    /// carries, read without attaching the image. Changes nothing on disk.
    pub fn gptk_licence(&self, release: GptkRelease) -> Result<GptkLicence, EngineError> {
        Ok(self
            .engine
            .gptk_licence(&core::GptkRelease::try_from(release)?)?
            .into())
    }

    /// Records that the user agreed to the licence of `release`'s build
    /// `build`, as [`Self::gptk_licence`] gave it. Called only on the
    /// user's own answer.
    pub fn agree_gptk_licence(
        &self,
        release: GptkRelease,
        build: String,
    ) -> Result<(), EngineError> {
        Ok(self
            .engine
            .agree_gptk_licence(&core::GptkRelease::try_from(release)?, &build)?)
    }

    /// Downloads `release` with `jar`'s cookies and keeps it, without
    /// attaching it, then says where its build stands with its licence, as
    /// [`Self::gptk_licence`] does. A kept image is not downloaded again.
    /// `jar` is left as Apple left it; `cancel` stops the download.
    pub fn fetch_gptk(
        &self,
        release: GptkRelease,
        jar: Arc<CookieJar>,
        listener: Arc<dyn JobListener>,
        cancel: Arc<CancelToken>,
    ) -> Result<GptkLicence, EngineError> {
        let release = core::GptkRelease::try_from(release)?;
        Ok(self
            .engine
            .fetch_gptk(&release, &mut jar.held(), &Listening(listener), &cancel.0)?
            .into())
    }

    /// Whether `build`'s archives are kept for reuse as listed, so
    /// installing it downloads nothing. Changes nothing on disk.
    pub fn is_dxmt_kept(&self, build: DxmtBuild) -> bool {
        self.engine.is_dxmt_kept(&build.into())
    }

    /// What the DXMT folder of the runner at `runner` holds now.
    pub fn dxmt_view(&self, runner: String) -> Result<DxmtView, EngineError> {
        Ok(self.engine.dxmt_view(Path::new(&runner))?.into())
    }

    /// What each layer of the runner at `runner` tells a game about the
    /// GPU, read from its files as they are now, each layer judged against
    /// `card`, the card picked for the runner, with what makes it tell it.
    pub fn games_see(&self, runner: String, card: Card) -> Result<GamesSee, EngineError> {
        Ok(self
            .engine
            .games_see(Path::new(&runner), card.into())?
            .into())
    }

    /// What each layer of the bottle at `bottle` tells a game about the
    /// GPU when the CrossOver at `runner` runs it, with the bottle's own
    /// settings.
    pub fn games_see_bottle(
        &self,
        bottle: String,
        runner: String,
        card: Card,
    ) -> Result<GamesSee, EngineError> {
        Ok(self
            .engine
            .games_see_bottle(Path::new(&bottle), Path::new(&runner), card.into())?
            .into())
    }

    /// Downloads `release` with `jar`'s cookies, installs it into each
    /// CrossOver at `apps` and puts it into each bottle `bottles` names,
    /// from the CrossOver it names. `jar`
    /// is left as Apple left it. With bottles alone nothing is downloaded,
    /// as in [`Self::install_gptk_bottles_alone`]. `cancel` stops the job
    /// between steps.
    pub fn install_gptk(
        &self,
        apps: Vec<RunnerCard>,
        bottles: Option<GptkBottles>,
        release: GptkRelease,
        jar: Arc<CookieJar>,
        listener: Arc<dyn JobListener>,
        cancel: Arc<CancelToken>,
    ) -> Result<GptkJobReport, EngineError> {
        let release = core::GptkRelease::try_from(release)?;
        let bottles = bottles.map(|named| (PathBuf::from(named.source), path_bufs(named.bottles)));
        let report = self.engine.install_gptk(
            &types::runner_cards(apps),
            bottles
                .as_ref()
                .map(|(source, bottles)| core::GptkBottles { source, bottles }),
            &release,
            &mut jar.held(),
            &Listening(listener),
            &cancel.0,
        )?;
        Ok(report.into())
    }

    /// Puts GPTK's DLLs into each bottle `bottles` names from the CrossOver
    /// it names, which must hold Cuvee's GPTK. Nothing is downloaded and
    /// Apple is not asked, so it takes no release or cookies. `cancel`
    /// stops the job between steps.
    pub fn install_gptk_bottles_alone(
        &self,
        bottles: GptkBottles,
        listener: Arc<dyn JobListener>,
        cancel: Arc<CancelToken>,
    ) -> Result<GptkJobReport, EngineError> {
        let source = PathBuf::from(bottles.source);
        let named = path_bufs(bottles.bottles);
        let report = self.engine.install_gptk_bottles_alone(
            core::GptkBottles {
                source: &source,
                bottles: &named,
            },
            &Listening(listener),
            &cancel.0,
        )?;
        Ok(report.into())
    }

    /// Puts CrossOver's own GPTK back into each CrossOver at `apps`, where
    /// it was kept for that version, and puts back what each bottle at
    /// `bottles` had before GPTK.
    pub fn restore_gptk(
        &self,
        apps: Vec<String>,
        bottles: Vec<String>,
        listener: Arc<dyn JobListener>,
    ) -> Result<GptkJobReport, EngineError> {
        let report = self.engine.restore_gptk(
            &path_bufs(apps),
            &path_bufs(bottles),
            &Listening(listener),
        )?;
        Ok(report.into())
    }
}

impl CuveeEngine {
    fn with(paths: core::Paths, key_store: Arc<dyn KeyStore>) -> Arc<Self> {
        CuveeEngine::with_engine(core::Engine::new(paths), key_store)
    }

    /// `engine`, keeping its signing key in `key_store` and installing the
    /// app's own libraries.
    fn with_engine(engine: core::Engine, key_store: Arc<dyn KeyStore>) -> Arc<Self> {
        let engine = engine.with_key_store(Box::new(ForeignKeyStore(key_store)));
        Arc::new(CuveeEngine {
            engine: match std::env::current_exe() {
                Ok(exe) => with_app_files(engine, &exe),
                Err(_) => engine,
            },
        })
    }
}

/// Where the app keeps its library for Intel bottles, in its `Contents`
/// folder, which holds the executable's `MacOS` folder too.
const INTEL_LIBRARY: &str = "Frameworks/cuvee.dylib";
/// Where it keeps the one for Arm bottles.
const ARM_LIBRARY: &str = "Frameworks/cuvee-arm64.dylib";
/// Where it keeps the one D3DMetal is opened through, in both.
const D3DMETAL_LIBRARY: &str = "Frameworks/cuvee-d3dmetal.dylib";
/// Where it keeps the program that looks for the shader limit.
const METAL_CHECK: &str = "Helpers/cuvee-metal-check";
/// Where it keeps the WMV and WMA decoder plugin for Wine's GStreamer.
const GST_PLUGIN: &str = "Frameworks/libgstlibav.dylib";

/// The file at `place` in the `Contents` of the bundle whose executable is
/// at `exe`, when there is one.
fn bundled(exe: &Path, place: &str) -> Option<PathBuf> {
    let file = exe.parent()?.parent()?.join(place);
    file.is_file().then_some(file)
}

/// `engine`, with what the app whose executable is at `exe` holds for the
/// CPU, shader, ray tracing and video switches; the engine refuses what
/// needs a missing part.
fn with_app_files(engine: core::Engine, exe: &Path) -> core::Engine {
    let engine = match bundled(exe, GST_PLUGIN) {
        Some(plugin) => engine.with_gst_plugin(plugin),
        None => engine,
    };
    let engine = match bundled(exe, INTEL_LIBRARY) {
        Some(library) => engine.with_library(core::Arch::Intel, library),
        None => engine,
    };
    let engine = match bundled(exe, ARM_LIBRARY) {
        Some(library) => engine.with_library(core::Arch::Arm, library),
        None => engine,
    };
    let engine = match bundled(exe, D3DMETAL_LIBRARY) {
        Some(library) => engine.with_d3dmetal_library(library),
        None => engine,
    };
    match bundled(exe, METAL_CHECK) {
        Some(program) => engine.with_metal_check(program),
        None => engine,
    }
}

#[cfg(test)]
mod tests;
