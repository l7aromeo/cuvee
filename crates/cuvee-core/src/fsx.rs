//! File writes that never leave a half-written file behind.

use std::fs::{self, File, Permissions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::error::{Result, io_at};

/// Suffix of the temporary file a write goes through before it is renamed
/// over the target, so a crash leaves either the old or the new file.
const TEMP_SUFFIX: &str = ".cuvee-tmp";

pub(crate) fn read(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(io_at(path))
}

/// Replaces `path` with `data` in one rename. The new file takes the
/// permissions of the file it replaces, or `permissions` for a new file.
pub(crate) fn write_atomically(
    path: &Path,
    data: &[u8],
    permissions: Option<Permissions>,
) -> Result<()> {
    let tmp = temp_path(path);
    let permissions = match fs::metadata(path) {
        Ok(meta) => Some(meta.permissions()),
        Err(_) => permissions,
    };
    let written = write_new(&tmp, data, permissions).and_then(|()| rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Writes `data` to `path`, flushed to disk, replacing any file there.
pub(crate) fn write_new(path: &Path, data: &[u8], permissions: Option<Permissions>) -> Result<()> {
    let mut file = File::create(path).map_err(io_at(path))?;
    file.write_all(data).map_err(io_at(path))?;
    file.sync_all().map_err(io_at(path))?;
    if let Some(permissions) = permissions {
        fs::set_permissions(path, permissions).map_err(io_at(path))?;
    }
    Ok(())
}

pub(crate) fn rename(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(io_at(to))
}

/// Copies `from` to `to` through [`write_atomically`], creating the folders
/// on the way and keeping the source's permissions.
pub(crate) fn copy_atomically(from: &Path, to: &Path) -> Result<()> {
    let data = read(from)?;
    let permissions = fs::metadata(from).map_err(io_at(from))?.permissions();
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(io_at(dir))?;
    }
    write_atomically(to, &data, Some(permissions))
}

/// Writes a note the engine keeps (a record or a marker) to `path` in one
/// rename, making its folder first.
pub(crate) fn write_note(path: &Path, data: &[u8]) -> std::result::Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| format!("{} could not be created: {e}", dir.display()))?;
    }
    write_atomically(path, data, None).map_err(|e| e.to_string())
}

/// Removes the file at `path`; one that is already gone is not an error.
pub(crate) fn remove_if_present(path: &Path) -> std::result::Result<(), String> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("{} could not be removed: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

/// The temporary name a file is written under before it replaces `path`.
pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(TEMP_SUFFIX);
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn replacement_keeps_the_mode_of_the_replaced_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lib.so");
        fs::write(&path, b"old").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o751)).unwrap();
        write_atomically(&path, b"new", None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o751
        );
        assert!(!temp_path(&path).exists());
    }

    #[test]
    fn a_note_is_written_whole_into_a_folder_made_for_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keep/notes/record");
        write_note(&path, b"one\n").unwrap();
        write_note(&path, b"two\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two\n");
        fs::write(dir.path().join("file"), b"").unwrap();
        let error = write_note(&dir.path().join("file/record"), b"").unwrap_err();
        assert!(error.contains("could not be created"), "{error}");
    }

    #[test]
    fn removing_a_file_that_is_gone_is_not_an_error_but_any_other_failure_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("marker");
        fs::write(&path, b"").unwrap();
        remove_if_present(&path).unwrap();
        assert!(!path.exists());
        remove_if_present(&path).unwrap();
        let error = remove_if_present(dir.path()).unwrap_err();
        assert!(error.contains("could not be removed"), "{error}");
        assert!(dir.path().exists());
    }

    #[test]
    fn copy_creates_folders_and_keeps_the_source_mode() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("a");
        fs::write(&from, b"bytes").unwrap();
        fs::set_permissions(&from, Permissions::from_mode(0o755)).unwrap();
        let to = dir.path().join("x/y/a");
        copy_atomically(&from, &to).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"bytes");
        assert_eq!(
            fs::metadata(&to).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }
}
