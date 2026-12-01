//! Archives made in the test with the same tools, including hostile ones.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::*;

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Place {
        Place {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// A tree to pack: `v0.80/x86_64-windows/d3d11.dll`.
    fn tree(&self) -> PathBuf {
        let root = self.path("tree");
        fs::create_dir_all(root.join("v0.80/x86_64-windows")).unwrap();
        fs::write(root.join("v0.80/x86_64-windows/d3d11.dll"), b"dll").unwrap();
        root
    }

    fn tar(&self, root: &Path, extra: &[&str]) -> PathBuf {
        let archive = self.path("build.tar.gz");
        let status = Command::new(TAR)
            .args(extra)
            .arg("-c")
            .arg("-z")
            .arg("-f")
            .arg(&archive)
            .arg("-C")
            .arg(root)
            .arg(".")
            .status()
            .unwrap();
        assert!(status.success());
        archive
    }
}

#[test]
fn a_tar_archive_unpacks_into_a_private_folder() {
    let place = Place::new();
    let archive = place.tar(&place.tree(), &[]);
    let into = place.path("unpacked");
    unpack(&archive, &into).unwrap();
    assert_eq!(
        fs::read(into.join("v0.80/x86_64-windows/d3d11.dll")).unwrap(),
        b"dll"
    );
    let mode = fs::metadata(&into).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, PRIVATE);
}

#[test]
fn a_folder_that_exists_is_not_unpacked_into() {
    let place = Place::new();
    let archive = place.tar(&place.tree(), &[]);
    let into = place.path("unpacked");
    fs::create_dir(&into).unwrap();
    fs::write(into.join("kept"), b"mine").unwrap();
    assert!(matches!(
        unpack(&archive, &into).unwrap_err(),
        DxmtError::Io { path, .. } if path == into.display().to_string()
    ));
    assert_eq!(fs::read(into.join("kept")).unwrap(), b"mine");
}

#[test]
fn a_link_in_an_archive_refuses_it_and_leaves_nothing() {
    let place = Place::new();
    let tree = place.tree();
    std::os::unix::fs::symlink("/etc", tree.join("v0.80/out")).unwrap();
    let into = place.path("unpacked");
    assert_eq!(
        unpack(&place.tar(&tree, &[]), &into).unwrap_err(),
        DxmtError::UnsafeEntry {
            path: "v0.80/out".into()
        }
    );
    assert!(!into.exists());
}

#[test]
fn a_hard_link_in_an_archive_refuses_it() {
    let place = Place::new();
    let tree = place.tree();
    fs::hard_link(
        tree.join("v0.80/x86_64-windows/d3d11.dll"),
        tree.join("v0.80/x86_64-windows/dxgi.dll"),
    )
    .unwrap();
    let into = place.path("unpacked");
    let error = unpack(&place.tar(&tree, &[]), &into).unwrap_err();
    assert!(
        matches!(&error, DxmtError::UnsafeEntry { path } if path.starts_with("v0.80/x86_64-windows/")),
        "{error:?}"
    );
    assert!(!into.exists());
}

#[test]
fn a_name_climbing_out_is_refused_and_nothing_lands_outside() {
    let place = Place::new();
    let tree = place.tree();
    let archive = place.tar(&tree, &["-s", ",^\\./v0\\.80,../escaped,"]);
    let into = place.path("unpacked");
    let error = unpack(&archive, &into).unwrap_err();
    assert!(matches!(&error, DxmtError::Unpack { .. }), "{error:?}");
    assert!(!into.exists());
    assert!(!place.path("escaped").exists());
}

#[test]
fn a_file_that_is_not_an_archive_is_refused() {
    let place = Place::new();
    let archive = place.path("build.tar.gz");
    fs::write(&archive, b"not an archive").unwrap();
    let into = place.path("unpacked");
    let error = unpack(&archive, &into).unwrap_err();
    assert!(
        matches!(&error, DxmtError::Unpack { archive: named, why } if named == &archive.display().to_string() && !why.is_empty()),
        "{error:?}"
    );
    assert!(!into.exists());
}
