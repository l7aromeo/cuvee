//! One made-up install with the files the switches that share Cuvee's
//! library write, in a temporary folder, for their tests.

use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::testing::{current, d3dmetal, earlier_d3dmetal};
use super::{D3DMETAL_FILE, Files, Folder};
use crate::frame_generation::{self, FrameGenerationView};
use crate::front::{self, Feature};
use crate::fsx::fs;
use crate::ntdll::testing::shipped_for;
use crate::ntdll::{Ntdll, Part};
use crate::patch::Signer;
use crate::patch::testing::FakeSigner;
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
        front::d3dmetal::testing::opening(&gptk);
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

    /// The folder everything kept is in.
    pub(crate) fn kept(&self) -> PathBuf {
        self.dir.path().join("keep")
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
        shader_cache::view(&self.files, &Limits::new(&self.mac), None, &self.signer)
    }

    pub(crate) fn set_shader(&self, size: Option<ShaderCacheSize>) -> Report {
        shader_cache::set(&self.files, size, &Limits::new(&self.mac), &self.signer)
    }

    /// What the switches with a part in the library in front of D3DMetal
    /// read and write.
    pub(crate) fn front_files(&self) -> front::Files {
        front::Files {
            wine: self.files.clone(),
            gptk: Some(self.gptk.clone()),
            d3dmetal_in_arm: self.d3dmetal_in_arm,
        }
    }

    pub(crate) fn ray_tracing(&self) -> front::View {
        front::view(&self.front_files(), Feature::RayTracing, &self.signer)
    }

    pub(crate) fn set_ray_tracing(&self, on: bool) -> Report {
        front::set(&self.front_files(), Feature::RayTracing, on, &self.signer)
    }

    pub(crate) fn frame_generation(&self) -> FrameGenerationView {
        frame_generation::view(&self.front_files(), None, &self.signer)
    }

    pub(crate) fn set_frame_generation(&self, on: bool) -> Report {
        frame_generation::set(&self.front_files(), on, None, &self.signer)
    }

    pub(crate) fn set_pacing(&self, paced: bool) -> Report {
        frame_generation::set_pacing(&self.front_files(), paced, &self.signer)
    }

    /// Has D3DMetal opened through an earlier Cuvee's file in the folder of
    /// `arch`, with settings that name it, as that Cuvee left them with the
    /// ray tracing switch on.
    pub(crate) fn put_earlier_d3dmetal(&self, arch: Arch) {
        let folder = self.folder(arch);
        let earlier = earlier_d3dmetal();
        put(&folder.d3dmetal, &earlier);
        let named = format!(
            "d3dmetal={}\nray_tracing=on\n",
            crate::digest::sha256_hex(&earlier)
        );
        put(&folder.settings, named.as_bytes());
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
