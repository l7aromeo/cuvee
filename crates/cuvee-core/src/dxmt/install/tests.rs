//! DXMT put into made-up CrossOver and Yaagl folders in a temporary
//! folder, and taken out again.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::*;
use crate::authenticode::testing::AMD64;
use crate::dxmt::nvapi::testing::Dll;
use crate::dxmt::payload::AARCH64_WINDOWS;
use crate::dxmt::payload::testing::{builtin_dll, unix_lib, write_32, write_64, write_arm64};
use crate::gptk::install::testing::signed_dll;
use crate::patch::testing::FakeSigner;
use crate::signing::testing::{earlier_tool_identity, foreign_identity, identity};
use crate::testing::tempdir;

const BUILD: &str = "v0.80";
const CROSSOVER: &str = "CrossOver";
const CROSSOVER_VERSION: &str = "27.0.0.1";
const YAAGL: &str = "Yaagl OS";
const YAAGL_VERSION: &str = "654f547";

struct Fixture {
    tmp: tempfile::TempDir,
    paths: Paths,
    lines: RefCell<Vec<String>>,
}

impl Fixture {
    fn new() -> Fixture {
        let tmp = tempdir();
        let paths = Paths::under_home(&tmp.path().join("home"));
        Fixture {
            tmp,
            paths,
            lines: RefCell::new(Vec::new()),
        }
    }

    /// A signed build named `build`, gathered from DXMT's files with
    /// DXMT's NVAPI, with `d3d12.dll` when `d3d12`.
    fn payload(&self, build: &str, d3d12: bool) -> DxmtPayload {
        let source = self.tmp.path().join(format!("source-{build}"));
        write_64(&source, d3d12);
        write_32(&source);
        fs::write(
            source.join(X86_64_WINDOWS).join(NVAPI),
            Dll::shipped().bytes(),
        )
        .unwrap();
        let payload = DxmtPayload::gather(&[&source], &self.tmp.path().join(build), build).unwrap();
        crate::dxmt::sign(&payload, identity(), &FakeSigner::default()).unwrap();
        payload
    }

    /// The same build with an arm64 half, whose NVAPI is DXMT's, and with
    /// an arm64 `d3d12.dll` when `arm64_d3d12`.
    fn arm64_payload(&self, build: &str, arm64_d3d12: bool) -> DxmtPayload {
        let source = self.tmp.path().join(format!("source-{build}"));
        write_64(&source, false);
        write_32(&source);
        write_arm64(&source);
        fs::write(
            source.join(X86_64_WINDOWS).join(NVAPI),
            Dll::shipped().bytes(),
        )
        .unwrap();
        fs::write(
            source.join(AARCH64_WINDOWS).join(NVAPI),
            Dll::arm64x().bytes(),
        )
        .unwrap();
        if arm64_d3d12 {
            fs::write(
                source.join(AARCH64_WINDOWS).join(D3D12),
                builtin_dll(crate::pe::testing::ARM64),
            )
            .unwrap();
        }
        let payload = DxmtPayload::gather(&[&source], &self.tmp.path().join(build), build).unwrap();
        crate::dxmt::sign(&payload, identity(), &FakeSigner::default()).unwrap();
        payload
    }

    /// A CrossOver running Intel bottles only, as 26.3 does.
    fn crossover(&self) -> Place {
        self.crossover_with(None)
    }

    /// A CrossOver running Arm bottles too, as 27 does.
    fn crossover_arm(&self) -> Place {
        let app = self.tmp.path().join("CrossOver.app");
        self.crossover_with(Some(
            app.join("Contents/SharedSupport/CrossOver/lib/wine/aarch64-unix"),
        ))
    }

    fn crossover_with(&self, wine_arm64_unix_dir: Option<PathBuf>) -> Place {
        let app = self.tmp.path().join("CrossOver.app");
        let install = CrossOverInstall {
            dxmt_dir: Some(app.join("Contents/SharedSupport/CrossOver/lib/dxmt")),
            app,
            name: CROSSOVER.into(),
            version: CROSSOVER_VERSION.into(),
            wine_unix_dir: None,
            wine_arm64_unix_dir,
            gptk: Vec::new(),
        };
        Place::crossover(&self.paths, &install).unwrap()
    }

    fn yaagl(&self) -> Place {
        Place::yaagl(&self.paths, &self.yaagl_install(Some(YAAGL_VERSION)))
    }

    fn yaagl_install(&self, version: Option<&str>) -> YaaglInstall {
        let dir = self.tmp.path().join(YAAGL);
        YaaglInstall {
            wine_dir: dir.join("wine"),
            wine_tag: None,
            wine_unix_dir: None,
            prefix: None,
            dxmt_dir: None,
            dxmt_version: version.map(str::to_owned),
            dir,
        }
    }

    fn log(&self) -> impl Fn(&str) + '_ {
        |line: &str| self.lines.borrow_mut().push(line.to_owned())
    }

    /// Installs `payload` with the card each kind reported before cards
    /// could be picked.
    fn install(&self, place: &Place, payload: &DxmtPayload, d3d12: bool) -> Result<Done, Stop> {
        let card = card_of(place.kind);
        install(
            place,
            payload,
            card,
            d3d12,
            Some(identity().root()),
            &self.log(),
        )
    }

    fn restore(&self, place: &Place) -> Result<Done, Stop> {
        restore(place, &self.log())
    }

    fn view(&self, place: &Place) -> DxmtView {
        view(place, Some(identity().root()))
    }

    fn logged(&self, part: &str) -> bool {
        self.lines.borrow().iter().any(|line| line.contains(part))
    }
}

fn write(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// CrossOver's own `lib/dxmt`: its DLLs signed by the vendor, an NVAPI
/// as DXMT ships it, and Arm builds Cuvee leaves in place.
fn vendor_crossover(dir: &Path) {
    for (folder, variant) in [
        (X86_64_WINDOWS, 1),
        (I386_WINDOWS, 2),
        ("aarch64-windows", 3),
    ] {
        write(
            &dir.join(folder).join("d3d11.dll"),
            &signed_dll(Some(foreign_identity()), variant),
        );
    }
    write(
        &dir.join(X86_64_WINDOWS).join(NVAPI),
        &Dll::shipped().bytes(),
    );
    write(&dir.join(X86_64_UNIX).join(UNIX_LIB), b"vendor winemetal");
    write(
        &dir.join("aarch64-unix").join(UNIX_LIB),
        b"vendor arm winemetal",
    );
}

/// Yaagl's own `<data>/dxmt`, as its launcher downloads it: unsigned DLLs
/// side by side.
fn vendor_yaagl(dir: &Path) {
    write(&dir.join("d3d11.dll"), &builtin_dll(AMD64));
    write(&dir.join(NVAPI), &Dll::shipped().bytes());
    write(&dir.join(UNIX_LIB), b"launcher's winemetal");
}

fn files(dir: &Path) -> BTreeMap<String, String> {
    Manifest::of_tree(dir, None).unwrap().files
}

fn names(dir: &Path) -> Vec<String> {
    files(dir).into_keys().collect()
}

fn refused(result: Result<Done, Stop>) -> String {
    match result {
        Err(Stop::Refused(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn crossover_s_own_dxmt_is_kept_then_replaced_by_the_build_with_its_arm_builds_left() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let original = files(&place.dir);
    assert_eq!(fixture.view(&place).source, DxmtSource::Vendor);
    let payload = fixture.payload(BUILD, false);

    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));

    assert_eq!(files(&place.kept), original);
    assert_eq!(
        Manifest::read(&place.kept_manifest).unwrap().unwrap().files,
        original
    );
    let mut expected: Vec<String> = [
        "d3d10core.dll",
        "d3d11.dll",
        "dxgi.dll",
        "nvapi64.dll",
        "nvngx.dll",
        "winemetal.dll",
    ]
    .iter()
    .map(|name| format!("{X86_64_WINDOWS}/{name}"))
    .chain(
        ["d3d10core.dll", "d3d11.dll", "dxgi.dll", "winemetal.dll"]
            .iter()
            .map(|name| format!("{I386_WINDOWS}/{name}")),
    )
    .chain([
        format!("{X86_64_UNIX}/{UNIX_LIB}"),
        "aarch64-windows/d3d11.dll".into(),
        format!("aarch64-unix/{UNIX_LIB}"),
    ])
    .collect();
    expected.sort();
    assert_eq!(names(&place.dir), expected);
    assert_eq!(
        fs::read(place.dir.join(X86_64_WINDOWS).join(NVAPI)).unwrap(),
        fs::read(payload.nvapi_dll(Arch::Intel, RunnerKind::CrossOver, Card::Rtx5090)).unwrap()
    );
    assert_eq!(
        files(&place.dir.join("aarch64-windows")),
        files(&place.kept.join("aarch64-windows"))
    );
    let view = fixture.view(&place);
    assert_eq!(
        view.source,
        DxmtSource::Cuvee {
            build: BUILD.into()
        }
    );
    assert_eq!(
        view.nvapi,
        NvapiIdentity::Patched {
            card: Card::Rtx5090
        }
    );
    assert!(!view.d3d12);
    assert!(view.original_kept);
    assert!(
        view.dlls
            .iter()
            .filter(|dll| !dll.label.starts_with("aarch64"))
            .all(|dll| dll.state == SignatureState::Ours)
    );
    assert!(!tree::incoming(&place.dir).exists());
}

#[test]
fn d3d12_goes_into_crossover_only_when_asked_and_the_same_build_goes_in_again() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let payload = fixture.payload(BUILD, true);
    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));
    assert!(!fixture.view(&place).d3d12);
    assert_eq!(fixture.install(&place, &payload, true), Ok(Done::Changed));
    assert!(place.dir.join(X86_64_WINDOWS).join(D3D12).is_file());
    assert!(fixture.view(&place).d3d12);
    // The same build again is put in again, here without Direct3D 12.
    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));
    assert!(!fixture.view(&place).d3d12);
}

#[test]
fn yaagl_gets_the_build_side_by_side_with_its_own_nvapi_and_no_d3d12() {
    let fixture = Fixture::new();
    let place = fixture.yaagl();
    vendor_yaagl(&place.dir);
    let original = files(&place.dir);
    assert_eq!(fixture.view(&place).source, DxmtSource::Vendor);
    let payload = fixture.payload(BUILD, true);

    assert_eq!(fixture.install(&place, &payload, true), Ok(Done::Changed));

    assert_eq!(
        place.kept,
        fixture.paths.originals(YAAGL, YAAGL_VERSION).join("dxmt")
    );
    assert_eq!(files(&place.kept), original);
    assert_eq!(
        names(&place.dir),
        [
            "d3d10core.dll",
            "d3d11.dll",
            "dxgi.dll",
            "nvapi64.dll",
            "nvngx.dll",
            "winemetal.dll",
            "winemetal.so"
        ]
    );
    assert_eq!(
        fs::read(place.dir.join(NVAPI)).unwrap(),
        fs::read(payload.nvapi_dll(Arch::Intel, RunnerKind::Yaagl, Card::Rtx4090)).unwrap()
    );
    assert_eq!(fs::read(place.dir.join(UNIX_LIB)).unwrap(), unix_lib());
    let view = fixture.view(&place);
    assert_eq!(
        view.nvapi,
        NvapiIdentity::Patched {
            card: Card::Rtx4090
        }
    );
    assert!(!view.d3d12);
    assert_eq!(
        view.source,
        DxmtSource::Cuvee {
            build: BUILD.into()
        }
    );
}

#[test]
fn a_yaagl_without_a_stored_version_is_kept_as_unversioned() {
    let fixture = Fixture::new();
    let place = Place::yaagl(&fixture.paths, &fixture.yaagl_install(None));
    assert_eq!(
        place.kept,
        fixture.paths.originals(YAAGL, "unversioned").join("dxmt")
    );
}

#[test]
fn a_kept_original_is_never_overwritten_by_a_later_install() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let original = files(&place.dir);
    fixture
        .install(&place, &fixture.payload(BUILD, false), false)
        .unwrap();
    assert_eq!(
        fixture.install(&place, &fixture.payload("v0.81", false), false),
        Ok(Done::Changed)
    );
    assert_eq!(files(&place.kept), original);
    assert_eq!(
        fixture.view(&place).source,
        DxmtSource::Cuvee {
            build: "v0.81".into()
        }
    );
}

#[test]
fn restore_puts_the_kept_folder_back_and_forgets_the_install() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let original = files(&place.dir);
    fixture
        .install(&place, &fixture.payload(BUILD, false), false)
        .unwrap();

    assert_eq!(fixture.restore(&place), Ok(Done::Changed));
    assert_eq!(files(&place.dir), original);
    assert!(!place.record.exists());
    assert_eq!(fixture.view(&place).source, DxmtSource::Vendor);
    assert_eq!(
        fixture.restore(&place),
        Ok(Done::Unchanged(
            "it already holds CrossOver's own DXMT".into()
        ))
    );
}

#[test]
fn a_kept_folder_changed_since_is_not_put_back() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    fixture
        .install(&place, &fixture.payload(BUILD, false), false)
        .unwrap();
    let installed = files(&place.dir);
    fs::write(place.kept.join(X86_64_UNIX).join(UNIX_LIB), b"changed").unwrap();
    assert!(refused(fixture.restore(&place)).contains("has changed since it was kept"));
    assert_eq!(files(&place.dir), installed);
}

#[test]
fn an_earlier_tool_s_folder_is_replaced_but_never_kept() {
    let crossover: fn(&Fixture) -> Place = Fixture::crossover;
    let yaagl: fn(&Fixture) -> Place = Fixture::yaagl;
    for (place, way_back) in [
        (crossover, "Reinstalling CrossOver"),
        (yaagl, "Yaagl's launcher downloads its own DXMT again"),
    ] {
        let fixture = Fixture::new();
        let place = place(&fixture);
        let built = signed_dll(Some(earlier_tool_identity()), 4);
        if place.flat() {
            write(&place.dir.join("d3d11.dll"), &built);
        } else {
            write(&place.dir.join(X86_64_WINDOWS).join("d3d11.dll"), &built);
        }
        assert_eq!(fixture.view(&place).source, DxmtSource::EarlierTool);

        assert_eq!(
            fixture.install(&place, &fixture.payload(BUILD, false), false),
            Ok(Done::Changed)
        );
        assert!(!place.kept.exists());
        assert!(!place.kept_manifest.exists());
        assert!(fixture.logged("built and signed by an earlier tool"));
        assert!(!fixture.view(&place).original_kept);
        let why = refused(fixture.restore(&place));
        assert!(why.contains("was never kept"), "{why}");
        assert!(why.contains(way_back), "{why}");
    }
}

/// Makes a runner's DXMT folder in the folder it is given.
type Make = Box<dyn Fn(&Path)>;

#[test]
fn a_folder_cuvee_cannot_tell_is_left_as_it_was() {
    let cases: [(&str, Make); 4] = [
        (
            "signed by Cuvee, but Cuvee has no record",
            Box::new(|dir: &Path| {
                write(
                    &dir.join(X86_64_WINDOWS).join("d3d11.dll"),
                    &signed_dll(Some(identity()), 5),
                )
            }),
        ),
        (
            "signature is broken",
            Box::new(|dir: &Path| {
                let mut data = signed_dll(Some(identity()), 6);
                data[0x200] ^= 1;
                write(&dir.join(X86_64_WINDOWS).join("d3d11.dll"), &data)
            }),
        ),
        (
            "carries a GPU identity",
            Box::new(|dir: &Path| {
                write(
                    &dir.join(X86_64_WINDOWS).join("d3d11.dll"),
                    &builtin_dll(AMD64),
                );
                let patched =
                    nvapi::patch(&Dll::shipped().bytes(), &crate::GpuIdentity::CROSSOVER).unwrap();
                write(&dir.join(X86_64_WINDOWS).join(NVAPI), &patched)
            }),
        ),
        (
            "holds no Windows DLLs",
            Box::new(|dir: &Path| write(&dir.join(X86_64_UNIX).join(UNIX_LIB), b"lib")),
        ),
    ];
    for (why, make) in cases {
        let fixture = Fixture::new();
        let place = fixture.crossover();
        make(&place.dir);
        let before = files(&place.dir);
        let refusal = refused(fixture.install(&place, &fixture.payload(BUILD, false), false));
        assert!(refusal.contains(why), "{refusal}");
        assert_eq!(files(&place.dir), before);
        assert!(!place.kept.exists());
        assert!(!tree::incoming(&place.dir).exists());
    }
}

#[test]
fn a_cuvee_folder_changed_since_its_install_is_not_cuvee_s_any_more() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    fixture
        .install(&place, &fixture.payload(BUILD, false), false)
        .unwrap();
    fs::write(place.dir.join(X86_64_UNIX).join(UNIX_LIB), b"edited").unwrap();
    assert!(matches!(
        fixture.view(&place).source,
        DxmtSource::Unrecognised { why } if why.contains("no record")
    ));
}

#[test]
fn a_runner_without_dxmt_gets_it_with_nothing_kept() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    assert_eq!(fixture.view(&place).source, DxmtSource::Missing);
    assert_eq!(
        fixture.view(&place).nvapi,
        NvapiIdentity::AsShipped {
            why: "there is no nvapi64.dll".into()
        }
    );
    assert_eq!(
        fixture.install(&place, &fixture.payload(BUILD, false), false),
        Ok(Done::Changed)
    );
    assert!(!place.kept.exists());
    assert_eq!(
        fixture.view(&place).source,
        DxmtSource::Cuvee {
            build: BUILD.into()
        }
    );
    assert!(refused(fixture.restore(&place)).contains("was never kept"));
}

#[test]
fn a_build_that_cannot_be_staged_leaves_the_folder_as_it_was() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let payload = fixture.payload(BUILD, false);
    // The vendor's folder is kept first; that stays.
    fs::remove_file(payload.nvapi_dll(Arch::Intel, RunnerKind::CrossOver, Card::Rtx5090)).unwrap();
    let before = files(&place.dir);
    assert!(matches!(
        fixture.install(&place, &payload, false),
        Err(Stop::Failed(why)) if why.contains("could not be built")
    ));
    assert_eq!(files(&place.dir), before);
    assert!(!tree::incoming(&place.dir).exists());
    assert!(!place.record.exists());
}

#[test]
fn what_an_interrupted_run_left_is_repaired_first() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    write(&tree::incoming(&place.dir).join("half"), b"half built");
    fixture
        .install(&place, &fixture.payload(BUILD, false), false)
        .unwrap();
    assert!(fixture.logged("deleted the tree an interrupted install was building"));
    assert!(!place.dir.join("half").exists());
}

#[test]
fn the_dlls_are_listed_by_folder_with_their_signatures() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    write(
        &place.dir.join(X86_64_WINDOWS).join("notes.txt"),
        b"not a DLL",
    );
    let labels: Vec<(String, SignatureState)> = fixture
        .view(&place)
        .dlls
        .into_iter()
        .map(|dll| (dll.label, dll.state))
        .collect();
    assert_eq!(
        labels,
        [
            ("aarch64-windows/d3d11.dll".into(), SignatureState::Others),
            ("i386-windows/d3d11.dll".into(), SignatureState::Others),
            ("x86_64-windows/d3d11.dll".into(), SignatureState::Others),
            (
                "x86_64-windows/nvapi64.dll".into(),
                SignatureState::Unsigned
            ),
        ]
    );
}

#[test]
fn a_vendor_folder_put_back_goes_out_again_with_its_kept_copy_left_alone() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let original = files(&place.dir);
    let payload = fixture.payload(BUILD, false);
    fixture.install(&place, &payload, false).unwrap();
    fixture.restore(&place).unwrap();
    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));
    assert_eq!(files(&place.kept), original);
    let kept = fixture
        .lines
        .borrow()
        .iter()
        .filter(|line| line.contains("kept CrossOver's own DXMT in"))
        .count();
    assert_eq!(kept, 1);
}

/// Another folder of the vendor's under a version number whose folder is
/// kept already: Restore would put the kept one, of another build, back.
#[test]
fn another_vendor_folder_under_the_kept_version_is_refused_and_left_as_it_is() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let kept = files(&place.dir);
    fixture
        .install(&place, &fixture.payload(BUILD, false), false)
        .unwrap();
    fixture.restore(&place).unwrap();
    fs::write(place.dir.join("of-the-new-build"), "made up").unwrap();
    assert_eq!(fixture.view(&place).source, DxmtSource::Vendor);
    let newer = files(&place.dir);

    let payload = fixture.payload("v0.81", false);
    let reason = refused(fixture.install(&place, &payload, false));
    assert_eq!(
        reason,
        format!(
            "CrossOver's own DXMT is not the one Cuvee kept for the same version number, so nothing was changed: \
             Restore would put that other one back. Move {} elsewhere to have this one kept.",
            place.kept.display()
        )
    );
    assert_eq!(files(&place.dir), newer);
    assert_eq!(files(&place.kept), kept);

    // Out of the way, it leaves room for the new one, which Restore finds.
    fs::remove_dir_all(&place.kept).unwrap();
    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));
    fixture.restore(&place).unwrap();
    assert_eq!(files(&place.dir), newer);
}

#[test]
fn a_record_of_a_kept_folder_that_is_gone_puts_nothing_back() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    fixture
        .install(&place, &fixture.payload(BUILD, false), false)
        .unwrap();
    fs::remove_dir_all(&place.kept).unwrap();
    assert!(refused(fixture.restore(&place)).contains("was never kept"));
}

/// The card each kind reported before a card could be picked.
fn card_of(kind: RunnerKind) -> Card {
    match kind {
        RunnerKind::CrossOver => Card::Rtx5090,
        RunnerKind::Yaagl => Card::Rtx4090,
    }
}

#[test]
fn a_crossover_with_arm_bottles_takes_the_build_s_arm64_half_and_gives_it_back() {
    let fixture = Fixture::new();
    let place = fixture.crossover_arm();
    vendor_crossover(&place.dir);
    write(
        &place.dir.join(AARCH64_WINDOWS).join(NVAPI),
        &Dll::arm64x().bytes(),
    );
    let original = files(&place.dir);
    assert_eq!(fixture.view(&place).source, DxmtSource::Vendor);
    let payload = fixture.arm64_payload(BUILD, false);

    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));

    assert_eq!(files(&place.kept), original);
    let arm64: Vec<String> = names(&place.dir)
        .into_iter()
        .filter(|name| name.starts_with("aarch64"))
        .collect();
    let mut expected: Vec<String> = [
        "d3d10core.dll",
        "d3d11.dll",
        "dxgi.dll",
        "nvapi64.dll",
        "nvngx.dll",
        "winemetal.dll",
    ]
    .iter()
    .map(|name| format!("{AARCH64_WINDOWS}/{name}"))
    .chain([format!("aarch64-unix/{UNIX_LIB}")])
    .collect();
    expected.sort();
    assert_eq!(arm64, expected);
    assert_eq!(
        fs::read(place.dir.join(AARCH64_WINDOWS).join(NVAPI)).unwrap(),
        fs::read(payload.nvapi_dll(Arch::Arm, RunnerKind::CrossOver, Card::Rtx5090)).unwrap()
    );
    assert_eq!(
        fs::read(place.dir.join("aarch64-unix").join(UNIX_LIB)).unwrap(),
        fs::read(&payload.unix_libs()[1]).unwrap()
    );
    let view = fixture.view(&place);
    assert_eq!(
        view.source,
        DxmtSource::Cuvee {
            build: BUILD.into()
        }
    );
    assert_eq!(
        view.arm64,
        Some(DxmtArmView {
            nvapi: NvapiIdentity::Patched {
                card: Card::Rtx5090
            },
            d3d12: false,
            crossover_s_own: false,
        })
    );
    assert!(
        view.dlls
            .iter()
            .filter(|dll| dll.label.starts_with(AARCH64_WINDOWS))
            .all(|dll| dll.state == SignatureState::Ours)
    );

    assert_eq!(fixture.restore(&place), Ok(Done::Changed));
    assert_eq!(files(&place.dir), original);
}

#[test]
fn a_build_without_arm_files_leaves_arm_bottles_the_dxmt_they_had() {
    let fixture = Fixture::new();
    let place = fixture.crossover_arm();
    vendor_crossover(&place.dir);
    write(
        &place.dir.join(AARCH64_WINDOWS).join(NVAPI),
        &Dll::arm64x().bytes(),
    );
    let vendor_arm64 = files(&place.dir.join(AARCH64_WINDOWS));
    let payload = fixture.payload(BUILD, false);
    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));
    assert_eq!(files(&place.dir.join(AARCH64_WINDOWS)), vendor_arm64);
    assert_eq!(
        fixture.view(&place).arm64.map(|arm| arm.crossover_s_own),
        Some(true)
    );
    assert_eq!(
        fs::read(place.dir.join("aarch64-unix").join(UNIX_LIB)).unwrap(),
        b"vendor arm winemetal"
    );
}

#[test]
fn a_crossover_without_arm_bottles_takes_no_arm64_half() {
    let fixture = Fixture::new();
    let place = fixture.crossover();
    vendor_crossover(&place.dir);
    let vendor_arm64 = files(&place.dir.join(AARCH64_WINDOWS));
    let payload = fixture.arm64_payload(BUILD, false);
    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));
    assert_eq!(files(&place.dir.join(AARCH64_WINDOWS)), vendor_arm64);
}

#[test]
fn an_arm64_d3d12_goes_in_only_when_asked() {
    let fixture = Fixture::new();
    let place = fixture.crossover_arm();
    vendor_crossover(&place.dir);
    let payload = fixture.arm64_payload(BUILD, true);
    let arm64_d3d12 = |fixture: &Fixture| fixture.view(&place).arm64.map(|arm| arm.d3d12);
    assert_eq!(fixture.install(&place, &payload, false), Ok(Done::Changed));
    assert!(!place.dir.join(AARCH64_WINDOWS).join(D3D12).exists());
    assert_eq!(arm64_d3d12(&fixture), Some(false));
    assert_eq!(fixture.install(&place, &payload, true), Ok(Done::Changed));
    assert!(place.dir.join(AARCH64_WINDOWS).join(D3D12).is_file());
    assert_eq!(arm64_d3d12(&fixture), Some(true));
    // This build has no x86_64 one.
    assert!(!fixture.view(&place).d3d12);
}

#[test]
fn a_folder_without_an_arm64_side_shows_none() {
    let fixture = Fixture::new();
    let place = fixture.crossover_arm();
    vendor_crossover(&place.dir);
    fs::remove_dir_all(place.dir.join(AARCH64_WINDOWS)).unwrap();
    assert_eq!(fixture.view(&place).arm64, None);
    // Yaagl's flat folder has none either.
    let yaagl = fixture.yaagl();
    vendor_yaagl(&yaagl.dir);
    fs::create_dir_all(yaagl.dir.join(AARCH64_WINDOWS)).unwrap();
    assert_eq!(fixture.view(&yaagl).arm64, None);
}

/// Where a bottle's DLLs come from: a CrossOver's folder per processor,
/// Yaagl's flat folder at its top for Intel and nowhere for Arm.
#[test]
fn a_folder_names_where_it_holds_each_processor_s_dlls() {
    let fixture = Fixture::new();
    let crossover = fixture.crossover_arm();
    vendor_crossover(&crossover.dir);
    assert_eq!(
        crossover.dll_for(Arch::Intel, NVAPI),
        Some(crossover.dir.join(X86_64_WINDOWS).join(NVAPI))
    );
    assert_eq!(
        crossover.dll_for(Arch::Arm, NVAPI),
        Some(crossover.dir.join(AARCH64_WINDOWS).join(NVAPI))
    );
    let yaagl = fixture.yaagl();
    vendor_yaagl(&yaagl.dir);
    fs::create_dir_all(yaagl.dir.join(AARCH64_WINDOWS)).unwrap();
    assert_eq!(
        yaagl.dll_for(Arch::Intel, NVAPI),
        Some(yaagl.dir.join(NVAPI))
    );
    assert_eq!(yaagl.dll_for(Arch::Arm, NVAPI), None);
}

#[test]
fn an_arm64_nvapi_carrying_an_identity_is_not_the_vendor_s() {
    let fixture = Fixture::new();
    let place = fixture.crossover_arm();
    vendor_crossover(&place.dir);
    let patched = nvapi::patch(&Dll::arm64x().bytes(), &crate::GpuIdentity::CROSSOVER).unwrap();
    write(&place.dir.join(AARCH64_WINDOWS).join(NVAPI), &patched);
    assert_eq!(
        fixture.view(&place).source,
        DxmtSource::Unrecognised {
            why: "its nvapi64.dll carries a GPU identity, so it is not the vendor's".into()
        }
    );
}
