//! One made-up install with the files the switches that share Cuvee's
//! library write, in a temporary folder, for their tests.

use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::testing::{current, d3dmetal};
use super::{D3DMETAL_FILE, Files, Folder};
use crate::crossover::GptkDir;
use crate::fsx::fs;
use crate::ntdll::testing::shipped_for;
use crate::ntdll::{Ntdll, Part};
use crate::patch::Signer;
use crate::patch::testing::FakeSigner;
use crate::ray_tracing::{self, RayTracingView};
use crate::runner::Arch;
use crate::shader_cache::probe::{Declared, Limits};
use crate::shader_cache::{self, ShaderCacheSize, ShaderCacheView};
use crate::testing::tempdir;
use crate::{Report, rosetta_cpu};

/// Signs as [`FakeSigner`] does, but refuses to sign under `refuse`.
pub(crate) struct RefusesOne<'a> {
    pub inner: &'a FakeSigner,
    pub refuse: &'static str,
}

impl Signer for RefusesOne<'_> {
    fn sign(&self, path: &Path, identifier: Option<&str>) -> Result<(), String> {
        if identifier == Some(self.refuse) {
            return Err("signing refused".into());
        }
        self.inner.sign(path, identifier)
    }

    fn verify(&self, path: &Path) -> Result<(), String> {
        self.inner.verify(path)
    }
}

pub(crate) fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

pub(crate) struct Install {
    pub dir: TempDir,
    pub files: Files,
    /// The GPTK folder, whose D3DMetal takes Cuvee's file.
    pub gptk: PathBuf,
    /// Whether its Wine for Arm bottles loads D3DMetal.
    pub d3dmetal_in_arm: bool,
    /// One signer throughout, which knows what it signed.
    pub signer: FakeSigner,
    /// What this install's Mac says of Metal.
    pub mac: Declared,
}

impl Install {
    /// An install as shipped with Wine for Intel and Arm bottles, and an
    /// app that holds every library.
    pub(crate) fn new() -> Install {
        let install = Install::without_arm();
        put(&install.files.arm.ntdll.installed, &shipped_for(Arch::Arm));
        install
    }

    /// The same with no Wine for Arm bottles.
    pub(crate) fn without_arm() -> Install {
        let dir = tempdir();
        let gptk = dir.path().join("app/apple_gptk");
        ray_tracing::d3dmetal::testing::opening(&gptk);
        let bundled_d3dmetal = dir.path().join("Cuvee.app").join(D3DMETAL_FILE);
        put(&bundled_d3dmetal, &d3dmetal());
        let folder = |arch: Arch| {
            let (unix, bundled) = match arch {
                Arch::Intel => ("x86_64-unix", "cuvee.dylib"),
                Arch::Arm => ("aarch64-unix", "cuvee-arm64.dylib"),
            };
            let bundled = dir.path().join("Cuvee.app").join(bundled);
            put(&bundled, &current(arch));
            let ntdll = Ntdll {
                arch,
                label: format!(
                    "ntdll.so ({})",
                    crate::macho::cpu_name(crate::ntdll::cpu_type(arch))
                ),
                installed: dir.path().join("app").join(unix).join("ntdll.so"),
                keep: dir.path().join("keep").join(unix).join("ntdll.so"),
            };
            Folder::of(ntdll, Some(bundled), Some(bundled_d3dmetal.clone()))
        };
        let files = Files {
            intel: folder(Arch::Intel),
            arm: folder(Arch::Arm),
        };
        put(&files.intel.ntdll.installed, &shipped_for(Arch::Intel));
        Install {
            dir,
            files,
            gptk,
            d3dmetal_in_arm: true,
            signer: FakeSigner::default(),
            mac: Declared::default(),
        }
    }

    pub(crate) fn folder(&self, arch: Arch) -> &Folder {
        match arch {
            Arch::Intel => &self.files.intel,
            Arch::Arm => &self.files.arm,
        }
    }

    pub(crate) fn cpu(&self) -> Report {
        rosetta_cpu::status(&self.files.intel, &self.signer)
    }

    pub(crate) fn set_cpu(&self, on: bool) -> Report {
        rosetta_cpu::set(&self.files.intel, on, &self.signer)
    }

    pub(crate) fn shader(&self) -> ShaderCacheView {
        let folder = self.shader_folder();
        shader_cache::view(
            &self.files,
            folder.as_deref(),
            &Limits::new(&self.mac),
            None,
            &self.signer,
        )
    }

    pub(crate) fn set_shader(&self, size: Option<ShaderCacheSize>) -> Report {
        let folder = self.shader_folder();
        shader_cache::set(
            &self.files,
            size,
            folder.as_deref(),
            &Limits::new(&self.mac),
            &self.signer,
        )
    }

    /// D3DMetal's folder for Metal's cache, as the engine reads it from the
    /// GPTK folder.
    fn shader_folder(&self) -> Option<String> {
        shader_cache::folder::of(&[GptkDir {
            dir: self.gptk.clone(),
            d3dmetal_version: None,
        }])
    }

    /// Has the GPTK folder's D3DMetal give `folder` for Metal's cache, or
    /// none, keeping it one Cuvee's library can stand in front of.
    pub(crate) fn give_shader_folder(&self, folder: Option<&str>) {
        let (asks, getenv) = ray_tracing::d3dmetal::testing::D3DMETAL_ASKS;
        let strings: Vec<&str> = [Some(asks), folder].into_iter().flatten().collect();
        put(
            &self.gptk.join(ray_tracing::d3dmetal::D3DMETAL),
            &ray_tracing::d3dmetal::testing::both(&strings, &["_free", getenv]),
        );
    }

    /// What the ray tracing switch reads and writes.
    pub(crate) fn ray_tracing_files(&self) -> ray_tracing::Files {
        ray_tracing::Files {
            wine: self.files.clone(),
            gptk: Some(self.gptk.clone()),
            d3dmetal_in_arm: self.d3dmetal_in_arm,
        }
    }

    pub(crate) fn ray_tracing(&self) -> RayTracingView {
        ray_tracing::view(&self.ray_tracing_files(), &self.signer)
    }

    pub(crate) fn set_ray_tracing(&self, on: bool) -> Report {
        ray_tracing::set(&self.ray_tracing_files(), on, &self.signer)
    }

    /// Hides WINELOADER in the folder of `arch`, or shows it again.
    pub(crate) fn set_hidden(&self, arch: Arch, hidden: bool) {
        self.folder(arch).ntdll.set(
            Part::Wineloader,
            &[(Part::Wineloader, hidden)],
            &self.signer,
        );
    }

    /// Takes the bytes at `path` as signed.
    pub(crate) fn sign(&self, path: &Path) {
        let data = fs::read(path).unwrap();
        self.signer.contents.lock().unwrap().push(data);
    }

    /// `ntdll.so`, the library and the settings in the folder of `arch`.
    pub(crate) fn held(&self, arch: Arch) -> [Option<Vec<u8>>; 3] {
        let folder = self.folder(arch);
        [&folder.ntdll.installed, &folder.library, &folder.settings].map(|p| fs::read(p).ok())
    }

    /// The file D3DMetal is opened through, in the folder of `arch`.
    pub(crate) fn held_d3dmetal(&self, arch: Arch) -> Option<Vec<u8>> {
        fs::read(&self.folder(arch).d3dmetal).ok()
    }

    /// The settings in the folder of `arch`, as text.
    pub(crate) fn settings(&self, arch: Arch) -> Option<String> {
        fs::read_to_string(&self.folder(arch).settings).ok()
    }

    /// Every file written and every kept original, to see nothing changed.
    pub(crate) fn snapshot(&self) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        [&self.files.intel, &self.files.arm]
            .into_iter()
            .flat_map(|f| {
                let (existing, created) = f.paths();
                existing.into_iter().chain(created)
            })
            .map(|p| {
                let data = fs::read(&p).ok();
                (p, data)
            })
            .collect()
    }
}
