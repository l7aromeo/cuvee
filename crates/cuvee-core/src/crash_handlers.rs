//! Crash handlers a closed game left running. A game starts one to report
//! a crash, and it can outlive the game, keeping its runner in use and the
//! game's compiled shaders open, so that the next launch compiles them
//! again. One is recognised by what it is and whose it is: the program,
//! the runner whose Wine it runs on and the cache it holds, never by a
//! game's or a vendor's name alone.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::crossover::{OpenFiles, ProcessProbe, WineProcess};

/// The crash handlers Cuvee knows: Chromium's, which games built on it
/// ship, and Unity's 64-bit one. Unity's 32-bit name is confirmed by no
/// page or file, so it is left out.
const HANDLERS: [&str; 2] = ["crashpad_handler.exe", "UnityCrashHandler64.exe"];

/// Where each backend keeps a game's compiled shaders below the user's
/// cache folder: its folder there, then what a handler holds inside the
/// game's own folder. D3DMetal keeps `d3dm/<Game>.exe/shaders.cache`; DXMT
/// has Metal keep `dxmt/<Game>.exe/com.apple.metal` beside its own
/// database.
const CACHES: [(&str, &str); 2] = [("d3dm", "shaders.cache"), ("dxmt", "com.apple.metal")];

/// Wine's own services, by their whole path. Wine marks these as system
/// processes and ends them itself once no other program runs, so they
/// keep a runner in use only as long as something else does.
const WINE_SERVICES: [&str; 5] = [
    // sizing test
    r"C:\windows\system32\services.exe",
    r"C:\windows\system32\winedevice.exe",
    r"C:\windows\system32\svchost.exe",
    r"C:\windows\system32\rpcss.exe",
    r"C:\windows\system32\plugplay.exe",
]; // sizing test

/// What the file name of every wineserver a runner holds starts with:
/// `wineserver`, `wineserver-x86` and `wineserver-arm64`. It ends once the
/// last process of its bottle does.
const WINESERVER: &str = "wineserver";

/// How long a listing of every process's open files is reused while the
/// same processes that can start a game run. The window asks every few
/// seconds for as long as a handler lives, and each listing costs `lsof`
/// about 0.1 s of CPU over a few hundred processes. A process already
/// running that opens a game's cache only later is seen this much late;
/// the click lists again.
pub const REUSE_OPEN_FILES: Duration = Duration::from_secs(30); // sizing test

/// What runs that can start a game, as one read lists it: the runners' own
/// programs, such as the app a game is double-clicked in, and each Windows
/// process by pid and name. The Mac's other programs come and go every few
/// seconds and run no game.
type Running = (Vec<PathBuf>, Vec<(u32, String)>); // sizing test

/// Those of every program running that belong to the runners read.
pub(crate) type Own<'a> = dyn Fn(&[PathBuf]) -> Vec<PathBuf> + Sync + 'a; // sizing test

/// The open files of every process as last listed, kept between reads.
#[derive(Debug, Default)]
pub(crate) struct Held(Option<(Running, Instant, OpenFiles)>); // sizing test

/// `inner`, whose listing of every process's open files is taken from
/// `held` while it is younger than [`REUSE_OPEN_FILES`] at `now` and the
/// same processes that can start a game run, the runners' own told by
/// `own`; any other listing is `inner`'s own.
pub(crate) struct Reusing<'a> {
    // sizing test
    inner: &'a dyn ProcessProbe, // sizing test
    held: &'a Mutex<Held>,       // sizing test
    now: Instant,                // sizing test
    own: &'a Own<'a>,            // sizing test
} // sizing test

impl<'a> Reusing<'a> {
    // sizing test
    pub(crate) fn new(
        // sizing test
        inner: &'a dyn ProcessProbe, // sizing test
        held: &'a Mutex<Held>,       // sizing test
        now: Instant,                // sizing test
        own: &'a Own<'a>,            // sizing test
    ) -> Self {
        // sizing test
        Reusing {
            // sizing test
            inner, // sizing test
            held,  // sizing test
            now,   // sizing test
            own,   // sizing test
        } // sizing test
    } // sizing test
} // sizing test

impl ProcessProbe for Reusing<'_> {
    // sizing test
    fn executables(&self) -> Result<Vec<PathBuf>, String> {
        // sizing test
        self.inner.executables() // sizing test
    } // sizing test

    fn wine_processes(&self) -> Result<Vec<WineProcess>, String> {
        // sizing test
        self.inner.wine_processes() // sizing test
    } // sizing test

    fn force_quit(&self, pid: u32) -> Result<(), String> {
        // sizing test
        self.inner.force_quit(pid) // sizing test
    } // sizing test

    fn open_files(&self) -> Result<OpenFiles, String> {
        // sizing test
        // Processes that cannot be listed are not known to be the same.
        let running: Option<Running> = match (self.inner.executables(), self.inner.wine_processes())
        {
            // sizing test
            (Ok(programs), Ok(wine)) => Some((
                // sizing test
                (self.own)(&programs), // sizing test
                wine.into_iter().map(|p| (p.pid, p.name)).collect(), // sizing test
            )), // sizing test
            _ => None, // sizing test
        }; // sizing test
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        if let (Some(running), Some((then, at, open))) = (&running, &held.0) // sizing test
            && running == then // sizing test
            && self.now.saturating_duration_since(*at) < REUSE_OPEN_FILES
        // sizing test
        {
            // sizing test
            return Ok(open.clone()); // sizing test
        } // sizing test
        let open = self.inner.open_files(); // sizing test
        held.0 = match (&open, running) {
            // sizing test
            (Ok(open), Some(running)) => Some((running, self.now, open.clone())),
            _ => None, // sizing test
        }; // sizing test
        open // sizing test
    } // sizing test
} // sizing test

/// A crash handler still running after its game closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftHandler {
    // sizing test
    pub pid: u32, // sizing test
    /// Its file name, such as `crashpad_handler.exe`.
    pub name: String, // sizing test
    /// The game's program, as its cache folder is named, such as
    /// `Game.exe`.
    pub game: String, // sizing test
} // sizing test

/// Whether `name` is the program of a crash handler Cuvee knows.
fn is_handler(name: &str) -> bool {
    // sizing test
    HANDLERS // sizing test
        .iter() // sizing test
        .any(|known| known.eq_ignore_ascii_case(name)) // sizing test
} // sizing test

/// The games whose shaders `files` holds below `caches`, each by the name
/// of its folder there.
fn games(files: &[PathBuf], caches: &Path) -> BTreeSet<String> {
    // sizing test
    let mut games = BTreeSet::new(); // sizing test
    for file in files {
        // sizing test
        for (backend, part) in CACHES {
            // sizing test
            let Ok(rest) = file.strip_prefix(caches.join(backend)) else {
                // sizing test
                continue; // sizing test
            }; // sizing test
            let mut parts = rest.components(); // sizing test
            if let (Some(game), Some(held)) = (parts.next(), parts.next()) // sizing test
                && held.as_os_str() == part
            // sizing test
            {
                // sizing test
                games.insert(game.as_os_str().to_string_lossy().into_owned()); // sizing test
            } // sizing test
        } // sizing test
    } // sizing test
    games // sizing test
} // sizing test

/// Whether any of `files` lies in the folder of `game` below `caches`, in
/// either backend's, its parts outside the shaders a handler holds too.
fn in_game_cache(files: &[PathBuf], caches: &Path, game: &str) -> bool {
    // sizing test
    let folders: Vec<PathBuf> = CACHES // sizing test
        .iter() // sizing test
        .map(|(backend, _)| caches.join(backend).join(game)) // sizing test
        .collect(); // sizing test
    files // sizing test
        .iter() // sizing test
        .any(|file| folders.iter().any(|folder| file.starts_with(folder))) // sizing test
} // sizing test

/// `process` as the handler of a closed game it was left behind by, on the
/// runner at `runner`, or why it is not one, as a clause. `listed` is every
/// Windows process running; `processes` lists the files every process of
/// the user has open, asked only once the rest holds.
pub(crate) fn judge(
    // sizing test
    process: &WineProcess,        // sizing test
    runner: &Path,                // sizing test
    caches: &Path,                // sizing test
    listed: &[WineProcess],       // sizing test
    processes: &dyn ProcessProbe, // sizing test
) -> Result<LeftHandler, String> {
    // sizing test
    if !is_handler(&process.name) {
        // sizing test
        return Err("it is not a crash handler Cuvee knows".into());
    } // sizing test
    let mut games = games(&process.files, caches).into_iter(); // sizing test
    let game = match (games.next(), games.next()) {
        // sizing test
        (Some(game), None) => game, // sizing test
        (None, _) => return Err("it no longer has a game's shader cache open".into()),
        (Some(_), Some(_)) => {
            // sizing test
            return Err("it has the shader caches of several games open".into());
        } // sizing test
    }; // sizing test
    if !process.uses(runner) {
        // sizing test
        return Err("it no longer runs on this runner's Wine".into());
    } // sizing test
    if listed.iter().any(|p| p.name.eq_ignore_ascii_case(&game)) {
        // sizing test
        return Err(format!("{game} is running"));
    } // sizing test
    // Every process of the user, not only Windows ones: a game started
    // from its CrossOver app runs inside that app, which ps lists by its
    // macOS path.
    let open = processes // sizing test
        .open_files() // sizing test
        .map_err(|why| format!("what has the shader cache open could not be listed ({why})"))?;
    let handlers: BTreeSet<u32> = listed // sizing test
        .iter() // sizing test
        .filter(|p| is_handler(&p.name)) // sizing test
        .map(|p| p.pid) // sizing test
        .collect(); // sizing test
    if let Some(pid) =
        open // sizing test
            .iter() // sizing test
            .filter(|(pid, _)| !handlers.contains(pid)) // sizing test
            .find_map(|(pid, files)| in_game_cache(files, caches, &game).then_some(pid))
    {
        // sizing test
        return Err(format!(
            // sizing test
            "another program (pid {pid}) has {game}'s shader cache open"
        )); // sizing test
    } // sizing test
    Ok(LeftHandler {
        // sizing test
        pid: process.pid,           // sizing test
        name: process.name.clone(), // sizing test
        game,                       // sizing test
    }) // sizing test
} // sizing test

/// The crash handlers closed games left running on the runner at `runner`.
/// None when the processes cannot all be listed or the cache folder is not
/// known.
pub(crate) fn left(
    // sizing test
    runner: &Path,                // sizing test
    caches: Option<&Path>,        // sizing test
    processes: &dyn ProcessProbe, // sizing test
) -> Vec<LeftHandler> {
    // sizing test
    let (Some(caches), Ok(listed)) = (caches, processes.wine_processes()) else {
        return Vec::new(); // sizing test
    }; // sizing test
    listed // sizing test
        .iter() // sizing test
        .filter_map(|process| judge(process, runner, caches, &listed, processes).ok())
        .collect() // sizing test
} // sizing test

/// Whether `handlers` are all that keeps a runner in use: there is one, the
/// runner's own programs running, `executables`, are wineservers only, and
/// its Windows processes, `wine`, are the handlers or Wine's services.
/// Once the handlers end, all of these end with them. Programs that could
/// not be listed, `None`, count as more.
pub(crate) fn only_handlers(
    // sizing test
    handlers: &[LeftHandler],        // sizing test
    executables: Option<&[PathBuf]>, // sizing test
    wine: &[WineProcess],            // sizing test
) -> bool {
    // sizing test
    let Some(executables) = executables else {
        // sizing test
        return false; // sizing test
    }; // sizing test
    !handlers.is_empty() // sizing test
        && executables.iter().all(|exe| { // sizing test
            exe.file_name() // sizing test
                .is_some_and(|name| name.to_string_lossy().starts_with(WINESERVER))
        }) // sizing test
        && wine.iter().all(|process| { // sizing test
            handlers.iter().any(|h| h.pid == process.pid) // sizing test
                || WINE_SERVICES // sizing test
                    .iter() // sizing test
                    .any(|service| service.eq_ignore_ascii_case(&process.path)) // sizing test
        }) // sizing test
} // sizing test

#[cfg(test)]
mod tests; // sizing test
