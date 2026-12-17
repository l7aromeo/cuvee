//! The processes of a sample disk: made up, declared by the disk, and the
//! only ones a sample engine sees. None of them is a process of the Mac,
//! and no program that lists or ends processes runs for them.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Map, Value};

use super::{ProcessProbe, WineProcess};
use crate::error::{Error, Result};
use crate::fsx::fs;

/// The pids a made-up process may have: above 99999, macOS's PID_MAX, so
/// a made-up pid never names a process of the Mac.
pub(crate) const SAMPLE_PIDS: RangeInclusive<u32> = 100_000..=u32::MAX;
/// The file at a sample disk's root that declares its processes. A disk
/// without it runs none.
pub(crate) const PROCESSES_FILE: &str = "processes.json";
/// What ending a made-up process that will not end answers: what `kill`
/// says for a process it may not signal.
pub(crate) const CANNOT_END: &str = "Operation not permitted";

/// A sample disk's made-up processes.
#[derive(Debug)]
pub(crate) struct SampleProcesses {
    /// The disk's canonical folder.
    root: PathBuf,
    state: Mutex<Running>,
}

/// What runs on the disk now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Running {
    /// Runners open now, each by its folder or bundle.
    pub(crate) runners: BTreeSet<PathBuf>,
    /// Windows processes left by runners no longer installed.
    pub(crate) leftovers: Vec<WineProcess>,
    /// Pids of those that a Force Quit cannot end.
    pub(crate) stuck: BTreeSet<u32>,
}

impl SampleProcesses {
    /// The processes the sample disk at `root` declares. Refused unless
    /// this process runs confined to that disk, or when the declaration
    /// names a pid outside [`SAMPLE_PIDS`] or a path off the disk.
    pub(crate) fn of_sample_disk(root: &Path) -> Result<Arc<SampleProcesses>> {
        let disk = root.canonicalize().map_err(crate::error::io_at(root))?;
        let refused = |why: String| Error::NotSampleDisk {
            path: disk.clone(),
            why,
        };
        if crate::fsx::confined_to() != Some(disk.as_path()) {
            return Err(refused(
                "made-up processes run only for Cuvee running on their sample disk".into(),
            ));
        }
        let file = disk.join(PROCESSES_FILE);
        let state = match fs::read(&file) {
            Ok(json) => {
                read(&json, &disk).map_err(|why| refused(format!("{PROCESSES_FILE}: {why}")))?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Running::default(),
            Err(error) => return Err(crate::error::io_at(&file)(error)),
        };
        Ok(Arc::new(SampleProcesses {
            root: disk,
            state: Mutex::new(state),
        }))
    }

    /// Opens or quits the runner at `runner`, as the user would: while
    /// open, it runs as macOS would list it.
    pub(crate) fn set_running(&self, runner: &Path, running: bool) -> Result<()> {
        if !runner.starts_with(&self.root) {
            return Err(Error::NotSampleDisk {
                path: runner.to_path_buf(),
                why: format!("it is not on the sample disk {}", self.root.display()),
            });
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if running {
            state.runners.insert(runner.to_path_buf());
        } else {
            state.runners.remove(runner);
        }
        Ok(())
    }
}

impl ProcessProbe for Arc<SampleProcesses> {
    /// Each open runner's own folder, which every executable of it is in.
    fn executables(&self) -> std::result::Result<Vec<PathBuf>, String> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(state.runners.iter().cloned().collect())
    }

    fn wine_processes(&self) -> std::result::Result<Vec<WineProcess>, String> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(state.leftovers.clone())
    }

    /// Ends a made-up leftover by forgetting it; no program runs and no
    /// signal is sent. A pid that is no made-up leftover is refused.
    fn force_quit(&self, pid: u32) -> std::result::Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.leftovers.iter().any(|p| p.pid == pid) {
            return Err(format!("pid {pid} is no process of the sample disk"));
        }
        if state.stuck.contains(&pid) {
            return Err(CANNOT_END.into());
        }
        state.leftovers.retain(|p| p.pid != pid);
        Ok(())
    }
}

/// The processes `json` declares, its paths read below `disk`:
/// `{"running": [path], "leftovers": [{"pid", "name", "files": [path],
/// "ends": bool}]}`, each path relative to the disk.
pub(crate) fn read(json: &[u8], disk: &Path) -> std::result::Result<Running, String> {
    let value: Value =
        serde_json::from_slice(json).map_err(|_| "the declaration is not JSON".to_owned())?;
    let object = value
        .as_object()
        .ok_or("the declaration is not an object")?;
    let mut running = Running::default();
    for path in list(object, "running")? {
        running.runners.insert(on_disk(path, disk)?);
    }
    for entry in list(object, "leftovers")? {
        let entry = entry.as_object().ok_or("a leftover is not an object")?;
        let pid = entry
            .get("pid")
            .and_then(Value::as_u64)
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or("a leftover's pid is missing or not a pid")?;
        if !SAMPLE_PIDS.contains(&pid) {
            return Err(format!(
                "pid {pid} could name a process of the Mac; a made-up pid is above {}",
                SAMPLE_PIDS.start() - 1
            ));
        }
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .ok_or("a leftover's name is missing")?;
        let files = list(entry, "files")?
            .iter()
            .map(|file| on_disk(file, disk))
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if !entry
            .get("ends")
            .and_then(Value::as_bool)
            .ok_or("a leftover does not say whether it ends")?
        {
            running.stuck.insert(pid);
        }
        // A declaration names the program only, which is all ps would
        // tell of it from its Windows path's last part.
        running.leftovers.push(WineProcess {
            pid,
            name: name.to_owned(),
            path: name.to_owned(),
            files,
        });
    }
    Ok(running)
}

fn list<'a>(object: &'a Map<String, Value>, key: &str) -> std::result::Result<&'a [Value], String> {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("{key:?} is missing or not a list"))
}

/// `path`, a JSON text of a path relative to the disk, as a path on it.
fn on_disk(path: &Value, disk: &Path) -> std::result::Result<PathBuf, String> {
    let text = path.as_str().ok_or("a path is not text")?;
    let relative = Path::new(text);
    if text.is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(format!("{text:?} is not a path on the disk"));
    }
    Ok(disk.join(relative))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod testing {
    use std::path::Path;

    use serde_json::json;

    use super::Running;

    /// The declaration of `running` on the disk at `disk`, as
    /// [`super::read`] reads it.
    pub(crate) fn declaration(running: &Running, disk: &Path) -> Vec<u8> {
        let relative = |path: &Path| {
            path.strip_prefix(disk)
                .unwrap_or_else(|_| panic!("{} is not on the disk", path.display()))
                .to_string_lossy()
                .into_owned()
        };
        json!({
            "running": running.runners.iter().map(|p| relative(p)).collect::<Vec<_>>(),
            "leftovers": running.leftovers.iter().map(|process| json!({
                "pid": process.pid,
                "name": process.name,
                "files": process.files.iter().map(|p| relative(p)).collect::<Vec<_>>(),
                "ends": !running.stuck.contains(&process.pid),
            })).collect::<Vec<_>>(),
        })
        .to_string()
        .into_bytes()
    }
}

#[cfg(test)]
mod tests;
