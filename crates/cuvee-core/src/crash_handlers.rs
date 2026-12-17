//! Crash handlers a closed game left running. A game starts one to report
//! a crash, and it can outlive the game, keeping its runner in use and the
//! game's compiled shaders open, so that the next launch compiles them
//! again. One is recognised by what it is and whose it is: the program,
//! the runner whose Wine it runs on and the cache it holds, never by a
//! game's or a vendor's name alone.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::crossover::{ProcessProbe, WineProcess};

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
    r"C:\windows\system32\services.exe",
    r"C:\windows\system32\winedevice.exe",
    r"C:\windows\system32\svchost.exe",
    r"C:\windows\system32\rpcss.exe",
    r"C:\windows\system32\plugplay.exe",
];

/// What the file name of every wineserver a runner holds starts with:
/// `wineserver`, `wineserver-x86` and `wineserver-arm64`. It ends once the
/// last process of its bottle does.
const WINESERVER: &str = "wineserver";

/// A crash handler still running after its game closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftHandler {
    pub pid: u32,
    /// Its file name, such as `crashpad_handler.exe`.
    pub name: String,
    /// The game's program, as its cache folder is named, such as
    /// `Game.exe`.
    pub game: String,
}

/// Whether `name` is the program of a crash handler Cuvee knows.
fn is_handler(name: &str) -> bool {
    HANDLERS
        .iter()
        .any(|known| known.eq_ignore_ascii_case(name))
}

/// The games whose shaders `files` holds below `caches`, each by the name
/// of its folder there.
fn games(files: &[PathBuf], caches: &Path) -> BTreeSet<String> {
    let mut games = BTreeSet::new();
    for file in files {
        for (backend, part) in CACHES {
            let Ok(rest) = file.strip_prefix(caches.join(backend)) else {
                continue;
            };
            let mut parts = rest.components();
            if let (Some(game), Some(held)) = (parts.next(), parts.next())
                && held.as_os_str() == part
            {
                games.insert(game.as_os_str().to_string_lossy().into_owned());
            }
        }
    }
    games
}

/// Whether any of `files` lies in the folder of `game` below `caches`, in
/// either backend's, its parts outside the shaders a handler holds too.
fn in_game_cache(files: &[PathBuf], caches: &Path, game: &str) -> bool {
    let folders: Vec<PathBuf> = CACHES
        .iter()
        .map(|(backend, _)| caches.join(backend).join(game))
        .collect();
    files
        .iter()
        .any(|file| folders.iter().any(|folder| file.starts_with(folder)))
}

/// `process` as the handler of a closed game it was left behind by, on the
/// runner at `runner`, or why it is not one, as a clause. `listed` is every
/// Windows process running; `processes` lists the files every process of
/// the user has open, asked only once the rest holds.
pub(crate) fn judge(
    process: &WineProcess,
    runner: &Path,
    caches: &Path,
    listed: &[WineProcess],
    processes: &dyn ProcessProbe,
) -> Result<LeftHandler, String> {
    if !is_handler(&process.name) {
        return Err("it is not a crash handler Cuvee knows".into());
    }
    let mut games = games(&process.files, caches).into_iter();
    let game = match (games.next(), games.next()) {
        (Some(game), None) => game,
        (None, _) => return Err("it no longer has a game's shader cache open".into()),
        (Some(_), Some(_)) => {
            return Err("it has the shader caches of several games open".into());
        }
    };
    if !process.uses(runner) {
        return Err("it no longer runs on this runner's Wine".into());
    }
    if listed.iter().any(|p| p.name.eq_ignore_ascii_case(&game)) {
        return Err(format!("{game} is running"));
    }
    // Every process of the user, not only Windows ones: a game started
    // from its CrossOver app runs inside that app, which ps lists by its
    // macOS path.
    let open = processes
        .open_files()
        .map_err(|why| format!("what has the shader cache open could not be listed ({why})"))?;
    let handlers: BTreeSet<u32> = listed
        .iter()
        .filter(|p| is_handler(&p.name))
        .map(|p| p.pid)
        .collect();
    if let Some(pid) = open
        .iter()
        .filter(|(pid, _)| !handlers.contains(pid))
        .find_map(|(pid, files)| in_game_cache(files, caches, &game).then_some(pid))
    {
        return Err(format!(
            "another program (pid {pid}) has {game}'s shader cache open"
        ));
    }
    Ok(LeftHandler {
        pid: process.pid,
        name: process.name.clone(),
        game,
    })
}

/// The crash handlers closed games left running on the runner at `runner`.
/// None when the processes cannot all be listed or the cache folder is not
/// known.
pub(crate) fn left(
    runner: &Path,
    caches: Option<&Path>,
    processes: &dyn ProcessProbe,
) -> Vec<LeftHandler> {
    let (Some(caches), Ok(listed)) = (caches, processes.wine_processes()) else {
        return Vec::new();
    };
    listed
        .iter()
        .filter_map(|process| judge(process, runner, caches, &listed, processes).ok())
        .collect()
}

/// Whether `handlers` are all that keeps a runner in use: there is one, the
/// runner's own programs running, `executables`, are wineservers only, and
/// its Windows processes, `wine`, are the handlers or Wine's services.
/// Once the handlers end, all of these end with them. Programs that could
/// not be listed, `None`, count as more.
pub(crate) fn only_handlers(
    handlers: &[LeftHandler],
    executables: Option<&[PathBuf]>,
    wine: &[WineProcess],
) -> bool {
    let Some(executables) = executables else {
        return false;
    };
    !handlers.is_empty()
        && executables.iter().all(|exe| {
            exe.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(WINESERVER))
        })
        && wine.iter().all(|process| {
            handlers.iter().any(|h| h.pid == process.pid)
                || WINE_SERVICES
                    .iter()
                    .any(|service| service.eq_ignore_ascii_case(&process.path))
        })
}

#[cfg(test)]
mod tests;
