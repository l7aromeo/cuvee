//! What a sample disk says about its shader cache, so sample mode never
//! looks at this Mac's Metal or its free space.

use std::path::Path;

use serde_json::Value;

use super::{Limit, Probe};
use crate::error::{Error, Result};
use crate::fsx::fs;
use crate::runner::Arch;

/// The file at a sample disk's root that says it. A disk without it has
/// the limit found for both kinds, and plenty of free space.
pub(crate) const SHADER_CACHE_FILE: &str = "shader-cache.json";
/// Free bytes of a disk that declares none: 500 GB, more than any size
/// needs.
const PLENTY: u64 = 500_000_000_000;

/// A sample disk's answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declared {
    pub(crate) intel: Limit,
    pub(crate) arm: Limit,
    pub(crate) free_bytes: u64,
}

impl Default for Declared {
    fn default() -> Declared {
        Declared {
            intel: Limit::Found,
            arm: Limit::Found,
            free_bytes: PLENTY,
        }
    }
}

impl Probe for Declared {
    fn limit(&self, arch: Arch) -> Limit {
        match arch {
            Arch::Intel => &self.intel,
            Arch::Arm => &self.arm,
        }
        .clone()
    }

    fn free_bytes(&self) -> Option<u64> {
        Some(self.free_bytes)
    }
}

impl Declared {
    /// What the sample disk at `root` declares.
    pub(crate) fn of_sample_disk(root: &Path) -> Result<Declared> {
        let file = root.join(SHADER_CACHE_FILE);
        match fs::read(&file) {
            Ok(json) => read(&json).map_err(|why| Error::NotSampleDisk {
                path: root.to_path_buf(),
                why: format!("{SHADER_CACHE_FILE}: {why}"),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Declared::default()),
            Err(e) => Err(crate::error::io_at(&file)(e)),
        }
    }
}

/// The answers `json` declares: `{"intel": limit, "arm": limit,
/// "freeBytes": bytes}`, each optional, where a limit is
/// `{"notFound": reason}` or `{"notChecked": reason}`.
fn read(json: &[u8]) -> std::result::Result<Declared, String> {
    let value: Value =
        serde_json::from_slice(json).map_err(|_| "the declaration is not JSON".to_owned())?;
    let object = value
        .as_object()
        .ok_or("the declaration is not an object")?;
    let mut declared = Declared::default();
    for (key, value) in object {
        match key.as_str() {
            "intel" => declared.intel = limit(value)?,
            "arm" => declared.arm = limit(value)?,
            "freeBytes" => {
                declared.free_bytes = value.as_u64().ok_or("freeBytes is not a number")?;
            }
            other => return Err(format!("{other} is no key of it")),
        }
    }
    Ok(declared)
}

fn limit(value: &Value) -> std::result::Result<Limit, String> {
    let said = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    said("notFound")
        .map(Limit::NotFound)
        .or_else(|| said("notChecked").map(Limit::NotChecked))
        .ok_or_else(|| "a limit is neither notFound nor notChecked".into())
}

/// Writing a disk's declaration, for the sample disks.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    reason = "test support: a panic is the test's failure"
)]
pub(crate) mod testing {
    use std::path::Path;

    use serde_json::{Map, Value, json};

    use super::{Declared, Limit, SHADER_CACHE_FILE};

    /// Declares `declared` on the disk at `root`.
    pub(crate) fn declare(root: &Path, declared: &Declared) {
        let mut object = Map::new();
        for (key, limit) in [("intel", &declared.intel), ("arm", &declared.arm)] {
            let value = match limit {
                Limit::Found => continue,
                Limit::NotFound(reason) => json!({ "notFound": reason }),
                Limit::NotChecked(reason) => json!({ "notChecked": reason }),
            };
            object.insert(key.into(), value);
        }
        object.insert("freeBytes".into(), declared.free_bytes.into());
        std::fs::write(
            root.join(SHADER_CACHE_FILE),
            Value::Object(object).to_string(),
        )
        .unwrap();
    }
}

#[cfg(test)]
mod tests;
