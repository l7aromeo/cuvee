//! Archives made in the test with the same tools, including hostile ones.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use super::*;
use crate::fsx::{DITTO, TAR};
use crate::testing::tempdir;

pub(super) mod zips;
use zips::Zip;

struct Place {
    dir: tempfile::TempDir,
}

impl Place {
    fn new() -> Place {
        Place { dir: tempdir() }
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

    fn zip(&self, root: &Path) -> PathBuf {
        let archive = self.path("build.zip");
        let status = Command::new(DITTO)
            .arg("-c")
            .arg("-k")
            .arg(root)
            .arg(&archive)
            .status()
            .unwrap();
        assert!(status.success());
        archive
    }

    /// `zip` written as `build.zip`.
    fn written(&self, zip: &Zip) -> PathBuf {
        let archive = self.path("build.zip");
        fs::write(&archive, zip.bytes()).unwrap();
        archive
    }

    /// A folder beside the one unpacked into, which must stay empty.
    fn outside(&self) -> PathBuf {
        let outside = self.path("outside");
        fs::create_dir(&outside).unwrap();
        outside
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
    unpack(&archive, Archive::TarGz, &into).unwrap();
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
        unpack(&archive, Archive::TarGz, &into).unwrap_err(),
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
        unpack(&place.tar(&tree, &[]), Archive::TarGz, &into).unwrap_err(),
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
    let error = unpack(&place.tar(&tree, &[]), Archive::TarGz, &into).unwrap_err();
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
    let error = unpack(&archive, Archive::TarGz, &into).unwrap_err();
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
    let error = unpack(&archive, Archive::TarGz, &into).unwrap_err();
    assert!(
        matches!(&error, DxmtError::Unpack { archive: named, why } if named == &archive.display().to_string() && !why.is_empty()),
        "{error:?}"
    );
    assert!(!into.exists());
}

#[test]
fn a_zip_archive_unpacks() {
    let place = Place::new();
    let archive = place.zip(&place.tree());
    let into = place.path("unpacked");
    unpack(&archive, Archive::Zip, &into).unwrap();
    assert_eq!(
        fs::read(into.join("v0.80/x86_64-windows/d3d11.dll")).unwrap(),
        b"dll"
    );
}

#[test]
fn a_link_in_a_zip_refuses_it_and_leaves_nothing() {
    let place = Place::new();
    let tree = place.tree();
    std::os::unix::fs::symlink("/etc", tree.join("v0.80/out")).unwrap();
    let into = place.path("unpacked");
    assert_eq!(
        unpack(&place.zip(&tree), Archive::Zip, &into).unwrap_err(),
        DxmtError::UnsafeEntry {
            path: "v0.80/out".into()
        }
    );
    assert!(!into.exists());
}

#[test]
fn a_file_that_is_not_a_zip_is_refused() {
    let place = Place::new();
    let archive = place.path("build.zip");
    fs::write(&archive, b"not an archive").unwrap();
    let into = place.path("unpacked");
    let error = unpack(&archive, Archive::Zip, &into).unwrap_err();
    assert!(matches!(&error, DxmtError::Unpack { .. }), "{error:?}");
    assert!(!into.exists());
}

#[test]
fn a_written_zip_unpacks_so_the_hostile_ones_below_are_real_zips() {
    let place = Place::new();
    let archive = place.written(
        &Zip::new()
            .folder("v0.80/")
            .file("v0.80/d3d11.dll", b"dll")
            .plain("v0.80/readme", b"text"),
    );
    let into = place.path("unpacked");
    unpack(&archive, Archive::Zip, &into).unwrap();
    assert_eq!(fs::read(into.join("v0.80/d3d11.dll")).unwrap(), b"dll");
    assert_eq!(fs::read(into.join("v0.80/readme")).unwrap(), b"text");
}

#[test]
fn a_zip_name_climbing_out_is_refused_and_nothing_lands_outside() {
    let place = Place::new();
    let outside = place.outside();
    let archive = place.written(
        &Zip::new()
            .file("ok.txt", b"ok")
            .file("../outside/escape.txt", b"x"),
    );
    let into = place.path("unpacked");
    assert_eq!(
        unpack(&archive, Archive::Zip, &into).unwrap_err(),
        DxmtError::UnsafeEntry {
            path: "../outside/escape.txt".into()
        }
    );
    assert!(!into.exists());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn an_absolute_zip_name_is_refused_and_nothing_lands_there() {
    let place = Place::new();
    let outside = place.outside();
    let name = outside.join("abs.txt").display().to_string();
    let archive = place.written(&Zip::new().file(&name, b"x"));
    let into = place.path("unpacked");
    assert_eq!(
        unpack(&archive, Archive::Zip, &into).unwrap_err(),
        DxmtError::UnsafeEntry { path: name }
    );
    assert!(!into.exists());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn a_zip_link_and_a_file_through_it_are_refused_and_nothing_lands_outside() {
    let place = Place::new();
    let outside = place.outside();
    let archive = place.written(
        &Zip::new()
            .link("d", &outside.display().to_string())
            .file("d/x", b"x"),
    );
    let into = place.path("unpacked");
    assert_eq!(
        unpack(&archive, Archive::Zip, &into).unwrap_err(),
        DxmtError::UnsafeEntry { path: "d".into() }
    );
    assert!(!into.exists());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}
