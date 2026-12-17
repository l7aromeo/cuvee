//! The scenario where closed games left their crash handlers running, as
//! the runner pages show them: one alone in CrossOver Preview, whose game
//! starts again when Preview opens, and two beside a running CrossOver, one
//! of them a handler a Force Quit cannot end.

use super::*;

/// The handler left alone in CrossOver Preview.
pub(crate) const HANDLER_ALONE: u32 = 104_001;
/// The handlers left beside a running CrossOver, the second stuck.
pub(crate) const HANDLERS_BESIDE: [u32; 2] = [104_011, 104_012];
/// The game whose handler is left in CrossOver Preview, which starts again
/// when Preview opens.
const GAME_STARTING: u32 = 104_021;
/// The made-up games, by the program their cache folders are named after.
pub(crate) const GAMES: [&str; 3] = ["Sample Game.exe", "Second Sample.exe", "Third Sample.exe"];
/// D3DMetal's shader cache folder and the part of a game's folder in it a
/// handler holds open.
pub(super) const D3DMETAL_SHADERS: [&str; 2] = ["d3dm", "shaders.cache"];
/// DXMT's, the same.
const DXMT_SHADERS: [&str; 2] = ["dxmt", "com.apple.metal"];

/// CrossOver Preview with a closed game's crashpad_handler.exe alone, and
/// CrossOver running with the handlers of two more
/// closed games, the second of which no Force Quit ends. Opening Preview
/// starts its handler's game again.
pub(super) fn crash_handlers(disk: &Disk) {
    let crossover = shipped_crossover(disk, CROSSOVER);
    let preview = shipped_crossover(disk, CROSSOVER_PREVIEW);
    disk.crossover_bottle("D3DMetal", D3DMETAL_ENV);
    disk.crossover_bottle("DXMT", &format!("{DXMT_ENV}{NVEXT_ENV}"));
    disk.sign_vendor_files();
    let alone = disk.windows_process(
        HANDLER_ALONE,
        "crashpad_handler.exe",
        &preview,
        "D3DMetal",
        (D3DMETAL_SHADERS, GAMES[0]),
    );
    let beside = [
        disk.windows_process(
            HANDLERS_BESIDE[0],
            "UnityCrashHandler64.exe",
            &crossover,
            "DXMT",
            (DXMT_SHADERS, GAMES[1]),
        ),
        disk.windows_process(
            HANDLERS_BESIDE[1],
            "crashpad_handler.exe",
            &crossover,
            "D3DMetal",
            (D3DMETAL_SHADERS, GAMES[2]),
        ),
    ];
    let game = disk.windows_process(
        GAME_STARTING,
        GAMES[0],
        &preview,
        "D3DMetal",
        (D3DMETAL_SHADERS, GAMES[0]),
    );
    disk.processes(&Running {
        runners: [crossover].into(),
        windows: [alone].into_iter().chain(beside).collect(),
        stuck: [HANDLERS_BESIDE[1]].into(),
        starts: vec![(preview, game)],
    });
}

impl Disk {
    /// A Windows process named `name` on the CrossOver at `app`, in the
    /// bottle `bottle`, with the shaders of the game `cache` names open in its
    /// backend's cache folder. Its path is its name, as ps gives a
    /// program's.
    pub(super) fn windows_process(
        &self,
        pid: u32,
        name: &str,
        app: &Path,
        bottle: &str,
        ([backend, held], game): ([&str; 2], &str),
    ) -> WineProcess {
        let caches = self.paths.caches.as_ref().unwrap();
        let files = vec![
            CrossOverAt(app).unix("ntdll.so"),
            self.bottle(bottle).join("drive_c/windows"),
            caches
                .join(backend)
                .join(game)
                .join(held)
                .join("functions.data"),
        ];
        WineProcess {
            pid,
            name: name.into(),
            path: name.into(),
            files,
        }
    }
}

#[cfg(test)]
mod tests;
