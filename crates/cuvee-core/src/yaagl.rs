//! Yaagl installs, found read only. Nothing here writes into Yaagl's folder.

use std::fs;
use std::path::{Path, PathBuf};

/// Yaagl's data folders under Application Support start with this, one per
/// game edition ("Yaagl OS", "Yaagl ZZZ OS", ...).
const FOLDER_PREFIX: &str = "Yaagl";
/// Settings Yaagl's launcher stores as one plain-text file each.
const WINE_TAG_FILE: &str = ".storage/wine_tag.neustorage";
const DXMT_VERSION_FILE: &str = ".storage/installed_dxmt_version.neustorage";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YaaglInstall {
    pub dir: PathBuf,
    pub wine_dir: PathBuf,
    /// The launcher's name for its Wine build, such as
    /// `11.8-dxmt-signed-experimental`.
    pub wine_tag: Option<String>,
    pub wine_unix_dir: Option<PathBuf>,
    pub prefix: Option<PathBuf>,
    pub dxmt_dir: Option<PathBuf>,
    /// Commit of the DXMT build the launcher installed.
    pub dxmt_version: Option<String>,
}

pub(crate) fn find(application_support: &Path) -> Vec<YaaglInstall> {
    let Ok(entries) = fs::read_dir(application_support) else {
        return Vec::new();
    };
    let mut found: Vec<YaaglInstall> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(FOLDER_PREFIX))
        })
        .filter_map(|dir| inspect(&dir))
        .collect();
    found.sort_by(|a, b| a.dir.cmp(&b.dir));
    found
}

pub(crate) fn inspect(dir: &Path) -> Option<YaaglInstall> {
    let wine_dir = dir.join("wine");
    if !wine_dir.is_dir() {
        return None;
    }
    let existing = |p: PathBuf| p.is_dir().then_some(p);
    Some(YaaglInstall {
        wine_tag: read_setting(&dir.join(WINE_TAG_FILE)),
        wine_unix_dir: existing(wine_dir.join("lib/wine/x86_64-unix")),
        prefix: existing(dir.join("wineprefix")),
        dxmt_dir: existing(dir.join("dxmt")),
        dxmt_version: read_setting(&dir.join(DXMT_VERSION_FILE)),
        dir: dir.to_path_buf(),
        wine_dir,
    })
}

fn read_setting(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_yaagl_folders_with_a_wine_and_reads_their_settings() {
        let root = tempfile::tempdir().unwrap();
        let yaagl = root.path().join("Yaagl OS");
        fs::create_dir_all(yaagl.join("wine/lib/wine/x86_64-unix")).unwrap();
        fs::create_dir_all(yaagl.join("wineprefix")).unwrap();
        fs::create_dir_all(yaagl.join(".storage")).unwrap();
        fs::write(yaagl.join(WINE_TAG_FILE), "11.8-dxmt-signed-experimental").unwrap();
        fs::create_dir_all(root.path().join("Yaagl ZZZ OS")).unwrap(); // no wine
        fs::create_dir_all(root.path().join("Other/wine")).unwrap();
        let found = find(root.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].dir, yaagl);
        assert_eq!(
            found[0].wine_tag.as_deref(),
            Some("11.8-dxmt-signed-experimental")
        );
        assert_eq!(found[0].prefix, Some(yaagl.join("wineprefix")));
        assert_eq!(found[0].dxmt_dir, None);
        assert_eq!(found[0].dxmt_version, None);
    }
}
