//! The licence Apple's GPTK image carries, and the builds whose licence the
//! user agreed to. Cuvee shows the licence before the first install of a
//! build and installs only once the user agrees; it never agrees for them.
//!
//! A build is the image's SHA-256: the same version served again with
//! other bytes is another build and asks again, while the same bytes
//! downloaded again do not. The agreements are kept in Cuvee's own folder,
//! listing each build with its version so the file reads plainly.

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::error::{Result, io_at};
use crate::fsx::{self, fs};
use crate::paths::Paths;
use crate::udif::Licence;

/// The record of agreements in Cuvee's licences folder.
const RECORD: &str = "gptk.json";
/// The record's keys: its list of builds, and each build's checksum and
/// version.
const AGREED: &str = "agreed";
const SHA256: &str = "sha256";
const VERSION: &str = "version";

/// Where a GPTK build stands with its licence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GptkLicence {
    /// The image is not kept, so its licence is unknown until it is
    /// downloaded.
    NotKept,
    /// The image carries no licence.
    Unlicensed,
    /// The user agreed to this build's licence.
    Agreed,
    /// The image carries a licence the user has not agreed to: the build's
    /// SHA-256, which an agreement names, and the licence to show.
    Asks { build: String, licence: Licence },
}

/// The builds whose licence the user agreed to.
pub(crate) struct Agreements {
    path: PathBuf,
}

impl Agreements {
    pub(crate) fn new(paths: &Paths) -> Agreements {
        Agreements {
            path: paths.licences().join(RECORD),
        }
    }

    /// Whether the user agreed to the licence of the build `sha256`. A
    /// record that cannot be read holds no agreement, so the licence is
    /// asked for again rather than taken as agreed.
    pub(crate) fn has(&self, sha256: &str) -> bool {
        self.builds()
            .iter()
            .any(|build| build.get(SHA256).and_then(Value::as_str) == Some(sha256))
    }

    /// Records that the user agreed to the licence of the build `sha256`,
    /// of `version`. A record that cannot be read is replaced.
    pub(crate) fn agree(&self, sha256: &str, version: &str) -> Result<()> {
        if self.has(sha256) {
            return Ok(());
        }
        let mut builds = self.builds();
        builds.push(json!({ SHA256: sha256, VERSION: version }));
        let mut record = Map::new();
        record.insert(AGREED.into(), Value::Array(builds));
        let text = serde_json::to_vec_pretty(&Value::Object(record))
            .map_err(|e| io_at(&self.path)(std::io::Error::other(e)))?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(io_at(dir))?;
        }
        fsx::write_atomically(&self.path, &text, None)
    }

    /// The builds the record lists; none when it is missing or cannot be
    /// read.
    fn builds(&self) -> Vec<Value> {
        fs::read(&self.path)
            .ok()
            .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
            .and_then(|mut record| record.get_mut(AGREED).map(Value::take))
            .and_then(|builds| match builds {
                Value::Array(builds) => Some(builds),
                _ => None,
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::tempdir;

    /// Two made-up builds' checksums.
    const BUILD: &str = "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f";
    const OTHER: &str = "1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e1e";

    fn agreements() -> (tempfile::TempDir, Paths) {
        let dir = tempdir();
        let paths = Paths::under_home(dir.path());
        (dir, paths)
    }

    fn record(paths: &Paths) -> Value {
        serde_json::from_slice(&fs::read(paths.licences().join(RECORD)).unwrap()).unwrap()
    }

    #[test]
    fn an_agreement_holds_for_its_build_only_and_is_kept() {
        let (_dir, paths) = agreements();
        let agreements = Agreements::new(&paths);
        assert!(!agreements.has(BUILD));
        agreements.agree(BUILD, "4.0 beta 4").unwrap();
        assert!(agreements.has(BUILD));
        assert!(!agreements.has(OTHER));
        // Read again, as the next launch does.
        assert!(Agreements::new(&paths).has(BUILD));
        assert_eq!(
            record(&paths),
            json!({ "agreed": [{ "sha256": BUILD, "version": "4.0 beta 4" }] })
        );
    }

    #[test]
    fn each_build_is_listed_once() {
        let (_dir, paths) = agreements();
        let agreements = Agreements::new(&paths);
        agreements.agree(BUILD, "4.0 beta 3").unwrap();
        agreements.agree(OTHER, "4.0 beta 4").unwrap();
        agreements.agree(BUILD, "4.0 beta 3").unwrap();
        assert_eq!(
            record(&paths),
            json!({ "agreed": [
                { "sha256": BUILD, "version": "4.0 beta 3" },
                { "sha256": OTHER, "version": "4.0 beta 4" },
            ] })
        );
    }

    #[test]
    fn a_record_that_cannot_be_read_holds_no_agreement_and_is_replaced() {
        for text in [
            "not json".as_bytes(),
            br#"{"agreed": "everything"}"#,
            br#"{"agreed": [{"sha256": 1}]}"#,
        ] {
            let (_dir, paths) = agreements();
            fs::create_dir_all(paths.licences()).unwrap();
            fs::write(paths.licences().join(RECORD), text).unwrap();
            let agreements = Agreements::new(&paths);
            assert!(!agreements.has(BUILD));
            agreements.agree(BUILD, "4.0 beta 4").unwrap();
            assert!(agreements.has(BUILD));
        }
    }
}
