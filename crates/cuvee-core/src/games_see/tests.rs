//! What games see, on made-up CrossOver bundles and Yaagl folders whose
//! binaries hold each known form at their sites.

use super::testing::{
    CrossOverAt, Form, NVEXT, YAAGL_USER_REG as USER_REG, YaaglAt, crossover_sites, current,
    first_other, last_other, put, put_some, unknown_build,
};
use super::*;
use crate::Engine;
use crate::crossover::testing::crossover_bundle;
use crate::dxmt::nvapi::testing::Dll;
use crate::error::Error;
use crate::macho::testing::image;
use crate::patch::testing::VENDOR;
use crate::sites::testing::{D3dmetalBuild, NAMED_EXES, NAMED_NVIDIA_DEVICE, d3dmetal_image};
use crate::testing::tempdir;
use tempfile::TempDir;

const CROSSOVER: GpuIdentity = GpuIdentity::CROSSOVER;
/// The card CrossOver's rows are judged toward, whose identity is
/// `CROSSOVER`.
const CARD: Card = Card::Rtx5090;
const YAAGL: GpuIdentity = GpuIdentity::YAAGL;

/// The games the synthetic D3DMetal of `build` names, as Games see reads
/// them: 3.0 keeps a device per game, 4.0b3 none.
fn named(build: D3dmetalBuild) -> Vec<NamedGame> {
    let v3 = build == D3dmetalBuild::V3;
    vec![
        NamedGame {
            exe: NAMED_EXES[0].into(),
            vendor: NVIDIA_VENDOR_ID,
            device: v3.then_some(NAMED_NVIDIA_DEVICE),
        },
        NamedGame {
            exe: NAMED_EXES[1].into(),
            vendor: APPLE_VENDOR_ID,
            device: v3.then_some(0),
        },
    ]
}

/// D3DMetal 4.0b3 as Apple ships it.
fn d3dmetal_original() -> Vec<u8> {
    d3dmetal_image(D3dmetalBuild::V4b3, 0, 0)
}

struct CrossOver {
    dir: TempDir,
    app: PathBuf,
    engine: Engine,
}

impl CrossOver {
    /// A bundle whose Wine is original, with `gptk` GPTK folders holding an
    /// original D3DMetal, and DXMT as shipped when `dxmt`.
    fn new(gptk: usize, dxmt: bool) -> CrossOver {
        let dir = tempdir();
        let app = dir.path().join("CrossOver.app");
        super::testing::crossover(&app, gptk, dxmt);
        CrossOver {
            engine: Engine::new(Paths::under_home(&dir.path().join("home"))),
            dir,
            app,
        }
    }

    fn lib(&self) -> PathBuf {
        CrossOverAt(&self.app).lib()
    }

    fn unix(&self, name: &str) -> PathBuf {
        CrossOverAt(&self.app).unix(name)
    }

    fn d3dmetal(&self, folder: &str) -> PathBuf {
        CrossOverAt(&self.app).d3dmetal(folder)
    }

    fn nvapi(&self) -> PathBuf {
        CrossOverAt(&self.app).nvapi()
    }

    fn see(&self) -> Vec<LayerReport> {
        self.engine.games_see(&self.app, CARD).unwrap().layers
    }

    /// Wine and the first D3DMetal holding `form` at every site.
    fn put_all(&self, form: Form) {
        put(&self.unix(WINEMAC), &crossover_sites(sites::winemac), form);
        put(&self.unix(WIN32U), &crossover_sites(sites::win32u), form);
        put(
            &self.d3dmetal("apple_gptk"),
            &crossover_sites(sites::d3dmetal),
            form,
        );
    }
}

/// The rows' layers and backends, in order.
fn shape(layers: &[LayerReport]) -> Vec<(Layer, Option<Backend>)> {
    layers
        .iter()
        .map(|r| (r.layer, r.backend.clone()))
        .collect()
}

/// `r`'s values, without how it is judged against the pick.
fn values(r: LayerReport) -> LayerReport {
    LayerReport {
        verdict: Verdict::Unread,
        short_of_card: None,
        remedies: Vec::new(),
        old_driver: false,
        ..r
    }
}

fn row(layers: &[LayerReport], layer: Layer, backend: Option<Backend>) -> LayerReport {
    layers
        .iter()
        .find(|r| r.layer == layer && r.backend == backend)
        .unwrap()
        .clone()
}

const D3DMETAL: Option<Backend> = Some(Backend::D3DMetal);
const DXMT: Option<Backend> = Some(Backend::Dxmt);

#[test]
fn an_original_crossover_tells_what_each_layer_ships_with() {
    let c = CrossOver::new(1, true);
    let layers = c.see();
    assert_eq!(
        shape(&layers),
        vec![
            (Layer::WineDevices, None),
            (Layer::Dxgi, D3DMETAL),
            (Layer::Dxgi, DXMT),
            (Layer::Nvapi, D3DMETAL),
            (Layer::Nvapi, DXMT),
        ]
    );
    // Wine names the Apple GPU, which the GPU identity replaces.
    assert_eq!(
        layers[0],
        LayerReport {
            mac_gpu: true,
            tells: Some(MAC_GPU.into()),
            verdict: Verdict::Other,
            short_of_card: Some("Wine reports the Apple GPU, not the RTX 5090.".into()),
            remedies: vec![Remedy::GpuIdentity],
            ..LayerReport::unknown(
                Layer::WineDevices,
                None,
                Some(c.unix(WINEMAC)),
                WINE_NAMES_MAC
            )
        }
    );
    let d3dmetal = Some(c.d3dmetal("apple_gptk"));
    // 4.0b3's DXGI reports a vendor each bottle picks, so the runner tells
    // only the games D3DMetal names.
    assert_eq!(
        layers[1],
        LayerReport {
            named_games: Some(named(D3dmetalBuild::V4b3)),
            arch: None,
            verdict: Verdict::PerBottle,
            folders: vec!["apple_gptk".into()],
            ..LayerReport::unknown(Layer::Dxgi, D3DMETAL, d3dmetal.clone(), D3DMETAL_PER_BOTTLE)
        }
    );
    assert_eq!(
        layers[2],
        LayerReport {
            verdict: Verdict::PerBottle,
            ..LayerReport::unknown(Layer::Dxgi, DXMT, None, DXMT_PER_BOTTLE)
        }
    );
    assert_eq!(
        layers[3],
        LayerReport {
            layer: Layer::Nvapi,
            backend: D3DMETAL,
            source: d3dmetal,
            card: Some("RTX 4090".into()),
            vendor_id: None,
            device_id: None,
            driver: Some("576.02 (r616_41)".into()),
            why_unknown: None,
            verdict: Verdict::Other,
            short_of_card: Some("D3DMetal's NVAPI reports RTX 4090, not the RTX 5090.".into()),
            runner_wide: false,
            folders: vec!["apple_gptk".into()],
            remedies: vec![Remedy::GpuIdentity],
            left_as_is: None,
            mac_gpu: false,
            no_card: false,
            old_driver: false,
            tells: Some("RTX 4090".into()),
            unsupported: None,
            named_games: None,
            arch: None,
        }
    );
    assert_eq!(
        layers[4],
        LayerReport {
            layer: Layer::Nvapi,
            backend: DXMT,
            source: Some(c.nvapi()),
            card: Some("RTX 4090".into()),
            vendor_id: None,
            device_id: None,
            driver: Some("999.99 (r57218_000)".into()),
            why_unknown: None,
            verdict: Verdict::Other,
            short_of_card: Some("DXMT's NVAPI reports RTX 4090, not the RTX 5090.".into()),
            runner_wide: false,
            folders: Vec::new(),
            remedies: vec![Remedy::Dxmt],
            left_as_is: None,
            mac_gpu: false,
            no_card: false,
            old_driver: false,
            tells: Some("RTX 4090".into()),
            unsupported: None,
            named_games: None,
            arch: None,
        }
    );
}

#[test]
fn a_patched_crossover_tells_its_rtx_5090_in_every_layer() {
    let b = Bottle::dlss("");
    let c = &b.c;
    fs::create_dir_all(c.nvapi().parent().unwrap()).unwrap();
    fs::write(c.nvapi(), Dll::shipped().bytes()).unwrap();
    c.put_all(current);
    let patched = nvapi::patch(&fs::read(c.nvapi()).unwrap(), &CROSSOVER).unwrap();
    fs::write(c.nvapi(), patched).unwrap();
    let layers = c.see();
    let wine = row(&layers, Layer::WineDevices, None);
    assert_eq!(wine.card.as_deref(), Some("NVIDIA GeForce RTX 5090"));
    assert_eq!(wine.vendor_id, Some(NVIDIA_VENDOR_ID));
    assert_eq!(wine.device_id, Some(0x2B85));
    assert_eq!(wine.driver.as_deref(), Some("32.0.19.9999"));
    assert_eq!(wine.why_unknown, None);
    // The runner leaves DXGI to each bottle; one with DLSS gets NVIDIA's.
    let runner_dxgi = row(&layers, Layer::Dxgi, D3DMETAL);
    assert_eq!(
        runner_dxgi.why_unknown.as_deref(),
        Some(D3DMETAL_PER_BOTTLE)
    );
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.device_id, Some(0x2B85));
    assert_eq!(dxgi.driver.as_deref(), Some("32.0.19.9999"));
    for backend in [D3DMETAL, DXMT] {
        let nvapi = row(&layers, Layer::Nvapi, backend);
        assert_eq!(nvapi.card.as_deref(), Some("RTX 5090"));
        assert_eq!(nvapi.driver.as_deref(), Some("999.99 (r999_99)"));
    }
}

#[test]
fn an_earlier_identity_is_told_with_the_vendor_s_values_where_it_left_them() {
    let b = Bottle::dlss("");
    let c = &b.c;
    c.put_all(last_other);
    let layers = c.see();
    let wine = row(&layers, Layer::WineDevices, None);
    assert_eq!(wine.card.as_deref(), Some("NVIDIA GeForce RTX 5090"));
    assert_eq!(wine.driver.as_deref(), Some("32.0.16.2124"));
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.device_id, Some(0x2684), "the table's id was left");
    assert_eq!(dxgi.driver.as_deref(), Some("32.0.16.2124"));
    let nvapi = row(&layers, Layer::Nvapi, D3DMETAL);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 5090"));
    assert_eq!(
        nvapi.driver.as_deref(),
        Some("621.24 (r616_41)"),
        "the branch was left"
    );
}

#[test]
fn wine_of_the_other_runner_kind_tells_that_kind_s_card() {
    let c = CrossOver::new(0, false);
    put(
        &c.unix(WINEMAC),
        &crossover_sites(sites::winemac),
        first_other,
    );
    let wine = row(&c.see(), Layer::WineDevices, None);
    assert_eq!(wine.card.as_deref(), Some("NVIDIA GeForce RTX 4090"));
    assert_eq!(wine.device_id, Some(0x2684));
}

#[test]
fn a_partly_patched_binary_tells_no_card() {
    let c = CrossOver::new(1, false);
    put_some(
        &c.d3dmetal("apple_gptk"),
        &crossover_sites(sites::d3dmetal),
        current,
        1,
    );
    let layers = c.see();
    for layer in [Layer::Dxgi, Layer::Nvapi] {
        assert_eq!(
            row(&layers, layer, D3DMETAL),
            LayerReport {
                folders: vec!["apple_gptk".into()],
                ..LayerReport::unknown(
                    layer,
                    D3DMETAL,
                    Some(c.d3dmetal("apple_gptk")),
                    "D3DMetal is partly patched."
                )
            }
        );
    }
}

#[test]
fn sites_of_two_identities_are_partly_patched_not_the_closer_one() {
    let c = CrossOver::new(1, false);
    c.put_all(current);
    // The driver number alone takes the earlier identity's bytes.
    let sites = crossover_sites(sites::d3dmetal);
    let at = sites
        .iter()
        .position(|s| s.label == "NVAPI driver version")
        .unwrap();
    let mut data = fs::read(c.d3dmetal("apple_gptk")).unwrap();
    let range = Inspection::of(data.clone(), &sites).site_ranges()[at].clone();
    data[range].copy_from_slice(sites[at].earlier.last().unwrap().as_ref().unwrap());
    fs::write(c.d3dmetal("apple_gptk"), data).unwrap();
    let nvapi = row(&c.see(), Layer::Nvapi, D3DMETAL);
    assert_eq!(nvapi.card, None);
    assert_eq!(
        nvapi.why_unknown.as_deref(),
        Some("D3DMetal is partly patched.")
    );
}

#[test]
fn wine_names_no_driver_while_win32u_cannot_be_told() {
    let c = CrossOver::new(0, false);
    put(&c.unix(WINEMAC), &crossover_sites(sites::winemac), current);
    fs::write(c.unix(WIN32U), image(&[0x90; 64], VENDOR)).unwrap();
    let wine = row(&c.see(), Layer::WineDevices, None);
    assert_eq!(wine.card.as_deref(), Some("NVIDIA GeForce RTX 5090"));
    assert_eq!(wine.driver, None);
}

#[test]
fn win32u_as_shipped_names_its_own_driver_for_an_nvidia_card() {
    let c = CrossOver::new(0, false);
    put(&c.unix(WINEMAC), &crossover_sites(sites::winemac), current);
    let wine = row(&c.see(), Layer::WineDevices, None);
    assert_eq!(wine.driver.as_deref(), Some("35.0.15.6094"));
}

#[test]
fn a_binary_no_form_explains_is_unknown_with_its_reason() {
    let c = CrossOver::new(0, false);
    fs::write(c.unix(WINEMAC), image(&[0x90; 128], VENDOR)).unwrap();
    let wine = row(&c.see(), Layer::WineDevices, None);
    assert_eq!(wine.card, None);
    let why = wine.why_unknown.unwrap();
    assert!(why.starts_with("winemac.so: GPU identity: "), "{why}");
}

#[test]
fn a_missing_binary_is_named() {
    let c = CrossOver::new(1, false);
    fs::remove_file(c.d3dmetal("apple_gptk")).unwrap();
    let dxgi = row(&c.see(), Layer::Dxgi, D3DMETAL);
    assert_eq!(dxgi.why_unknown.as_deref(), Some("D3DMetal is missing."));
    assert_eq!(dxgi.device_id, None);
}

#[test]
fn a_binary_that_cannot_be_read_says_so() {
    let c = CrossOver::new(1, false);
    fs::remove_file(c.d3dmetal("apple_gptk")).unwrap();
    fs::create_dir(c.d3dmetal("apple_gptk")).unwrap();
    let why = row(&c.see(), Layer::Dxgi, D3DMETAL).why_unknown.unwrap();
    assert!(why.starts_with("D3DMetal could not be read: "), "{why}");
}

#[test]
fn gptk_folders_reading_alike_share_a_row_and_apart_each_have_their_own() {
    let c = CrossOver::new(2, true);
    put(
        &c.d3dmetal("apple_gptk3"),
        &crossover_sites(sites::d3dmetal),
        current,
    );
    let layers = c.see();
    let d3dmetal: Vec<_> = layers
        .iter()
        .filter(|r| r.backend == D3DMETAL)
        .map(|r| {
            (
                r.layer,
                r.folders.clone(),
                r.source.clone(),
                r.driver.clone(),
            )
        })
        .collect();
    let (first, second) = (c.d3dmetal("apple_gptk"), c.d3dmetal("apple_gptk3"));
    let folders = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
    let driver = |text: &str| Some(text.to_owned());
    assert_eq!(
        d3dmetal,
        vec![
            // Each bottle picks the vendor, so both read the same.
            (
                Layer::Dxgi,
                folders(&["apple_gptk", "apple_gptk3"]),
                Some(first.clone()),
                None
            ),
            // GPTK's update reached apple_gptk3 only.
            (
                Layer::Nvapi,
                folders(&["apple_gptk"]),
                Some(first),
                driver("576.02 (r616_41)")
            ),
            (
                Layer::Nvapi,
                folders(&["apple_gptk3"]),
                Some(second),
                driver("999.99 (r999_99)")
            ),
        ]
    );
    assert_eq!(layers.len(), 6);
    // Apart, each row names its folder.
    assert_eq!(
        layers
            .iter()
            .filter(|r| r.layer == Layer::Nvapi && r.backend == D3DMETAL)
            .map(|r| r.short_of_card.clone())
            .collect::<Vec<_>>(),
        vec![
            Some("D3DMetal's NVAPI in apple_gptk reports RTX 4090, not the RTX 5090.".to_owned()),
            None
        ]
    );
}

#[test]
fn gptk_folders_telling_the_same_card_give_one_sentence() {
    // Neither folder patched: both D3DMetal NVAPIs tell the RTX 4090.
    let c = CrossOver::new(2, true);
    let layers = c.see();
    let nvapi: Vec<&LayerReport> = layers
        .iter()
        .filter(|r| r.layer == Layer::Nvapi && r.backend == D3DMETAL)
        .collect();
    assert_eq!(nvapi.len(), 1, "{nvapi:?}");
    assert_eq!(nvapi[0].folders, ["apple_gptk", "apple_gptk3"]);
    assert_eq!(
        nvapi[0].short_of_card.as_deref(),
        Some("D3DMetal's NVAPI reports RTX 4090, not the RTX 5090.")
    );
    assert_eq!(nvapi[0].remedies, [Remedy::GpuIdentity]);
}

#[test]
fn a_crossover_without_d3dmetal_or_dxmt_says_so() {
    let c = CrossOver::new(0, false);
    let layers = c.see();
    assert_eq!(layers.len(), 5);
    for (layer, backend, why) in [
        (Layer::Dxgi, D3DMETAL, NO_D3DMETAL),
        (Layer::Nvapi, D3DMETAL, NO_D3DMETAL),
        (Layer::Dxgi, DXMT, NO_DXMT),
        (Layer::Nvapi, DXMT, NO_DXMT),
    ] {
        assert_eq!(
            row(&layers, layer, backend.clone()),
            LayerReport::unknown(layer, backend, None, why)
        );
    }
}

#[test]
fn a_partly_patched_nvapi_tells_the_name_it_holds() {
    let c = CrossOver::new(0, true);
    let shipped = fs::read(c.nvapi()).unwrap();
    let patched = nvapi::patch(&shipped, &CROSSOVER).unwrap();
    // Only the first place that differs takes the identity's bytes.
    let start = (0..shipped.len())
        .find(|&i| shipped[i] != patched[i])
        .unwrap();
    let end = (start..shipped.len())
        .find(|&i| shipped[i] == patched[i])
        .unwrap();
    let mut mixed = shipped;
    mixed[start..end].copy_from_slice(&patched[start..end]);
    fs::write(c.nvapi(), mixed).unwrap();
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    assert_eq!(nvapi.why_unknown, None);
    assert_eq!(
        nvapi.left_as_is.as_deref(),
        Some("Cuvee leaves this nvapi64.dll as it is, because it is partly patched.")
    );
}

#[test]
fn a_missing_nvapi_is_named() {
    let c = CrossOver::new(0, true);
    fs::remove_file(c.nvapi()).unwrap();
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(
        nvapi.why_unknown.as_deref(),
        Some("nvapi64.dll is missing.")
    );
}

#[test]
fn a_folder_that_is_no_runner_is_an_error() {
    let c = CrossOver::new(0, false);
    let err = c.engine.games_see(c.dir.path(), CARD).unwrap_err();
    assert!(matches!(err, Error::NotRunner { .. }), "{err:?}");
}

struct Yaagl {
    _dir: TempDir,
    data: PathBuf,
    engine: Engine,
}

impl Yaagl {
    /// A Yaagl folder with original Wine, DXMT as shipped, and a prefix
    /// whose NVIDIA switch is off.
    fn new() -> Yaagl {
        let dir = tempdir();
        let data = dir.path().join("support/Yaagl OS");
        super::testing::yaagl(&data);
        Yaagl {
            engine: Engine::new(Paths::under_home(&dir.path().join("home"))),
            data,
            _dir: dir,
        }
    }

    fn unix(&self, name: &str) -> PathBuf {
        YaaglAt(&self.data).unix(name)
    }

    fn nvapi(&self) -> PathBuf {
        YaaglAt(&self.data).nvapi()
    }

    fn conf(&self) -> PathBuf {
        YaaglAt(&self.data).conf()
    }

    fn user_reg(&self, nvext: bool) {
        let text = if nvext {
            format!("{USER_REG}{NVEXT}")
        } else {
            USER_REG.to_owned()
        };
        fs::write(YaaglAt(&self.data).user_reg(), text).unwrap();
    }

    fn see(&self) -> Vec<LayerReport> {
        self.engine
            .games_see(&self.data, Card::Rtx4090)
            .unwrap()
            .layers
    }
}

#[test]
fn an_original_yaagl_tells_the_mac_s_own_gpu() {
    let y = Yaagl::new();
    assert_eq!(
        y.see(),
        vec![
            LayerReport {
                mac_gpu: true,
                tells: Some(MAC_GPU.into()),
                verdict: Verdict::Other,
                short_of_card: Some("Wine reports the Apple GPU, not the RTX 4090.".into()),
                remedies: vec![Remedy::GpuIdentity],
                ..LayerReport::unknown(
                    Layer::WineDevices,
                    None,
                    Some(y.unix(WINEMAC)),
                    WINE_NAMES_MAC
                )
            },
            // Yaagl's GPU identity writes DXMT's config too.
            LayerReport {
                vendor_id: Some(APPLE_VENDOR_ID),
                device_id: Some(DXMT_DEFAULT_DEVICE_ID),
                mac_gpu: true,
                tells: Some(MAC_GPU.into()),
                verdict: Verdict::Other,
                short_of_card: Some("DXMT's DXGI reports the Apple GPU, not the RTX 4090.".into()),
                remedies: vec![Remedy::GpuIdentity],
                ..LayerReport::unknown(Layer::Dxgi, DXMT, None, DXMT_NAMES_MAC)
            },
            LayerReport::unknown(Layer::Nvapi, DXMT, Some(y.nvapi()), NVAPI_OFF),
        ]
    );
}

#[test]
fn a_patched_yaagl_tells_its_rtx_4090_in_every_layer() {
    let y = Yaagl::new();
    put(
        &y.unix(WINEMAC),
        &sites::yaagl_winemac(&YAAGL, &[]).unwrap(),
        current,
    );
    put(
        &y.unix(WIN32U),
        &sites::win32u(&YAAGL, &[]).unwrap(),
        current,
    );
    fs::write(
        y.conf(),
        "dxgi.customVendorId = 10DE\ndxgi.customDeviceId = 2684\ndxgi.customDeviceDesc = \"NVIDIA GeForce RTX 4090\"\n",
    )
    .unwrap();
    y.user_reg(true);
    let layers = y.see();
    let wine = &layers[0];
    assert_eq!(wine.card.as_deref(), Some("NVIDIA GeForce RTX 4090"));
    assert_eq!(wine.device_id, Some(0x2684));
    assert_eq!(wine.driver.as_deref(), Some("32.0.19.9999"));
    assert_eq!(
        layers[1],
        LayerReport {
            layer: Layer::Dxgi,
            backend: DXMT,
            source: Some(y.conf()),
            card: Some("NVIDIA GeForce RTX 4090".into()),
            vendor_id: Some(NVIDIA_VENDOR_ID),
            device_id: Some(0x2684),
            driver: None,
            why_unknown: None,
            verdict: Verdict::Tells,
            short_of_card: None,
            runner_wide: false,
            folders: Vec::new(),
            remedies: Vec::new(),
            left_as_is: None,
            mac_gpu: false,
            no_card: false,
            old_driver: false,
            tells: Some("RTX 4090".into()),
            unsupported: None,
            named_games: None,
            arch: None,
        }
    );
    assert_eq!(layers[2].card.as_deref(), Some("RTX 4090"));
    assert_eq!(layers[2].driver.as_deref(), Some("999.99 (r57218_000)"));
}

#[test]
fn the_nvidia_switch_alone_makes_dxmt_s_dxgi_nvidia() {
    let y = Yaagl::new();
    y.user_reg(true);
    let dxgi = y.see()[1].clone();
    assert_eq!(dxgi.vendor_id, Some(NVIDIA_VENDOR_ID));
    assert_eq!(dxgi.device_id, Some(DXMT_DEFAULT_DEVICE_ID));
    assert_eq!(dxgi.source, None);
}

#[test]
fn an_id_dxmt_cannot_read_is_ignored_as_dxmt_ignores_it() {
    let y = Yaagl::new();
    fs::write(
        y.conf(),
        "dxgi.customVendorId = +10D\ndxgi.customDeviceId = 2b85\ndxgi.customDeviceDesc = \"\"\n",
    )
    .unwrap();
    let dxgi = y.see()[1].clone();
    assert_eq!(dxgi.vendor_id, Some(APPLE_VENDOR_ID), "not four hex digits");
    assert_eq!(dxgi.device_id, Some(0x2B85), "lower case is read");
    assert_eq!(dxgi.card, None, "an empty name is no name");
    assert_eq!(dxgi.source, Some(y.conf()), "the file sets options");
}

#[test]
fn any_one_option_set_makes_dxmt_conf_the_source() {
    for option in [
        "dxgi.customVendorId = 10DE",
        "dxgi.customDeviceId = 2684",
        "dxgi.customDeviceDesc = Card",
    ] {
        let y = Yaagl::new();
        fs::write(y.conf(), format!("{option}\n")).unwrap();
        assert_eq!(y.see()[1].source, Some(y.conf()), "{option}");
    }
}

#[test]
fn dxmt_conf_s_vendor_wins_over_the_nvidia_switch_being_off() {
    let y = Yaagl::new();
    fs::write(y.conf(), "dxgi.customVendorId = 10DE\n").unwrap();
    assert_eq!(y.see()[1].vendor_id, Some(NVIDIA_VENDOR_ID));
}

#[test]
fn an_unreadable_dxmt_conf_is_unknown_with_its_reason() {
    let y = Yaagl::new();
    fs::write(y.conf(), [0xFF, 0xFE]).unwrap();
    let dxgi = y.see()[1].clone();
    assert_eq!(dxgi.card, None);
    assert_eq!(dxgi.vendor_id, None);
    let why = dxgi.why_unknown.unwrap();
    assert!(why.ends_with("is not UTF-8 text"), "{why}");
}

#[test]
fn a_yaagl_without_dxmt_says_so() {
    let y = Yaagl::new();
    fs::remove_dir_all(y.nvapi().parent().unwrap()).unwrap();
    assert_eq!(y.see()[1..], no_dxmt());
}

#[test]
fn d3dmetal_s_device_id_is_read_as_strtoull_reads_it() {
    for (text, id) in [
        ("0x2B85", Some(0x2B85)),
        ("0X2b85", Some(0x2B85)),
        ("11141", Some(11141)),
        ("0255", Some(0o255)),
        ("  +0x10zz", Some(0x10)),
        ("0x", Some(0)),
        ("12ab", Some(12)),
        ("NVIDIA", None),
        ("", None),
        ("70000", None),
    ] {
        assert_eq!(d3dmetal_device_id(text), id, "{text:?}");
    }
}

/// GPTK's nvapi64.dll in a made-up GPTK folder: any bytes do, since what it
/// answers is read from D3DMetal.
const GPTK_NVAPI: &[u8] = b"GPTK nvapi64 forwarder";

struct Bottle {
    c: CrossOver,
    dir: PathBuf,
}

impl Bottle {
    /// A bottle with `env` in its environment and CrossOver's placeholder
    /// in system32, beside a CrossOver whose apple_gptk holds an original
    /// D3DMetal and GPTK's NVAPI, and whose DXMT is as shipped when `dxmt`.
    fn new(env: &str, dxmt: bool) -> Bottle {
        let c = CrossOver::new(1, dxmt);
        let gptk_nvapi = c.lib().join("apple_gptk/wine/x86_64-windows/nvapi64.dll");
        fs::create_dir_all(gptk_nvapi.parent().unwrap()).unwrap();
        fs::write(gptk_nvapi, GPTK_NVAPI).unwrap();
        let dir = c.dir.path().join("Bottles/Games");
        super::testing::bottle(&dir, env);
        Bottle { c, dir }
    }

    fn conf(&self) -> PathBuf {
        self.dir.join("cxbottle.conf")
    }

    fn system32_nvapi(&self) -> PathBuf {
        super::testing::system32(&self.dir).join("nvapi64.dll")
    }

    /// system32's nvapi64.dll holding `data`, or none.
    fn nvapi(&self, data: Option<&[u8]>) {
        match data {
            Some(data) => fs::write(self.system32_nvapi(), data).unwrap(),
            None => fs::remove_file(self.system32_nvapi()).unwrap(),
        }
    }

    /// What the bottle shows run by its own CrossOver.
    fn see(&self) -> Vec<LayerReport> {
        self.see_under(&self.c.app)
    }

    /// What the bottle shows run by the CrossOver at `app`.
    fn see_under(&self, app: &Path) -> Vec<LayerReport> {
        self.engine()
            .games_see_bottle(&self.dir, app, crate::Card::Rtx5090)
            .unwrap()
            .layers
    }

    fn engine(&self) -> Engine {
        let mut paths = Paths::under_home(&self.c.dir.path().join("home"));
        paths.applications = vec![self.c.dir.path().to_path_buf()];
        Engine::new(paths)
    }
}

const D3DMETAL_ENV: &str = "\"CX_GRAPHICS_BACKEND\" = \"d3dmetal\"\n";
const DXMT_ENV: &str = "\"CX_GRAPHICS_BACKEND\" = \"dxmt\"\n";
const NVEXT_ENV: &str = "\"DXMT_ENABLE_NVEXT\" = \"1\"\n";

#[test]
fn a_d3dmetal_bottle_tells_its_crossover_s_wine_and_current_d3dmetal() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    let layers = b.see();
    assert_eq!(
        shape(&layers),
        vec![
            (Layer::WineDevices, None),
            (Layer::Dxgi, D3DMETAL),
            (Layer::Nvapi, D3DMETAL),
        ]
    );
    let runner = b.c.see();
    // Wine is the CrossOver's, whose card says it and fixes it.
    assert_eq!(
        layers[0],
        LayerReport {
            runner_wide: true,
            short_of_card: None,
            remedies: Vec::new(),
            ..runner[0].clone()
        }
    );
    assert_eq!(layers[1].source, runner[1].source, "DXGI is D3DMetal's own");
    // The placeholder loads GPTK's NVAPI, the bottle's one folder.
    assert_eq!(
        layers[2],
        LayerReport {
            folders: Vec::new(),
            ..runner[3].clone()
        }
    );
}

const METALFX_ENV: &str = "\"D3DM_ENABLE_METALFX\" = \"1\"\n";
/// The name D3DMetal gives every vendor's entry but Apple's.
const COMPATIBILITY_MODE: &str = "AMD Compatibility Mode";

impl Bottle {
    /// A D3DMetal bottle with DLSS on and nvngx.dll found, which D3DMetal
    /// gives NVIDIA's vendor, and `env` too.
    fn dlss(env: &str) -> Bottle {
        let b = Bottle::new(&format!("{D3DMETAL_ENV}{METALFX_ENV}{env}"), false);
        b.nvngx();
        b
    }

    /// nvngx.dll in the bottle's system32, where D3DMetal looks for it.
    fn nvngx(&self) {
        fs::write(
            self.dir.join("drive_c/windows/system32/nvngx.dll"),
            b"nvngx",
        )
        .unwrap();
    }

    /// The runner's D3DMetal made `build`'s original.
    fn d3dmetal_build(&self, build: D3dmetalBuild) {
        fs::write(self.c.d3dmetal("apple_gptk"), d3dmetal_image(build, 0, 0)).unwrap();
    }

    fn d3dmetal_dxgi(&self) -> LayerReport {
        row(&self.see(), Layer::Dxgi, D3DMETAL)
    }
}

/// What 4.0b3's DXGI reports under AMD's vendor, from `source`.
fn amd_entry(source: PathBuf) -> LayerReport {
    LayerReport {
        card: Some(COMPATIBILITY_MODE.into()),
        vendor_id: Some(d3dmetal::UNKNOWN_APP_VENDOR),
        device_id: Some(0x66AF),
        driver: Some("31.0.14051.5006".into()),
        why_unknown: None,
        tells: Some(COMPATIBILITY_MODE.into()),
        named_games: Some(named(D3dmetalBuild::V4b3)),
        arch: None,
        ..LayerReport::unknown(Layer::Dxgi, D3DMETAL, Some(source), "")
    }
}

/// What 4.0b3's DXGI reports under NVIDIA's vendor, from `source`.
fn nvidia_entry(source: PathBuf) -> LayerReport {
    LayerReport {
        vendor_id: Some(NVIDIA_VENDOR_ID),
        device_id: Some(0x2684),
        driver: Some("32.0.16.1656".into()),
        ..amd_entry(source)
    }
}

#[test]
fn a_d3dmetal_bottle_without_dlss_gets_amd_s_entry() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    b.nvngx();
    assert_eq!(
        values(b.d3dmetal_dxgi()),
        amd_entry(b.c.d3dmetal("apple_gptk"))
    );
}

#[test]
fn a_d3dmetal_bottle_with_dlss_but_no_nvngx_gets_amd_s_entry() {
    let b = Bottle::new(&format!("{D3DMETAL_ENV}{METALFX_ENV}"), false);
    assert_eq!(values(b.d3dmetal_dxgi()), amd_entry(b.conf()));
}

#[test]
fn any_one_d3dmetal_key_a_bottle_sets_makes_its_dxgi_read_from_its_config() {
    for key in [
        "\"D3DM_VENDOR_ID\" = \"0x1002\"",
        "\"D3DM_DEVICE_ID\" = \"0x66AF\"",
        "\"D3DM_DEVICE_DESCRIPTION\" = \"Card\"",
        "\"D3DM_ENABLE_METALFX\" = \"1\"",
        "\"D3DM_NVNGX_PATH\" = \"C:\\\\nvngx\"",
    ] {
        let b = Bottle::new(&format!("{D3DMETAL_ENV}{key}\n"), false);
        assert_eq!(b.d3dmetal_dxgi().source, Some(b.conf()), "{key}");
    }
    let b = Bottle::new(D3DMETAL_ENV, false);
    assert_eq!(b.d3dmetal_dxgi().source, Some(b.c.d3dmetal("apple_gptk")));
}

#[test]
fn a_d3dmetal_bottle_with_dlss_and_nvngx_in_system32_gets_nvidia_s_entry() {
    let b = Bottle::new(&format!("{D3DMETAL_ENV}{METALFX_ENV}"), false);
    b.nvngx();
    assert_eq!(values(b.d3dmetal_dxgi()), nvidia_entry(b.conf()));
}

#[test]
fn a_d3dmetal_bottle_with_dlss_and_an_nvngx_path_gets_nvidia_s_entry() {
    let b = Bottle::new(
        &format!("{D3DMETAL_ENV}{METALFX_ENV}\"D3DM_NVNGX_PATH\" = \"C:\\\\nvngx\"\n"),
        false,
    );
    assert_eq!(values(b.d3dmetal_dxgi()), nvidia_entry(b.conf()));
}

#[test]
fn a_d3dmetal_bottle_s_dlss_switch_reads_as_atoi_reads_it() {
    for (text, nvidia) in [
        ("0", false),
        ("00", false),
        ("x1", false),
        ("2", true),
        (" +1z", true),
    ] {
        let b = Bottle::new(
            &format!("{D3DMETAL_ENV}\"D3DM_ENABLE_METALFX\" = \"{text}\"\n"),
            false,
        );
        b.nvngx();
        let vendor = if nvidia {
            NVIDIA_VENDOR_ID
        } else {
            d3dmetal::UNKNOWN_APP_VENDOR
        };
        assert_eq!(b.d3dmetal_dxgi().vendor_id, Some(vendor), "{text:?}");
    }
}

#[test]
fn a_d3dmetal_bottle_s_vendor_id_picks_the_entry() {
    for (text, vendor, device) in [
        ("0x10DE", NVIDIA_VENDOR_ID, 0x2684),
        ("0x106B", APPLE_VENDOR_ID, 0),
        // A vendor D3DMetal has no entry for takes AMD's.
        ("0x8086", 0x8086, 0x66AF),
    ] {
        let b = Bottle::new(
            &format!("{D3DMETAL_ENV}\"D3DM_VENDOR_ID\" = \"{text}\"\n"),
            false,
        );
        let dxgi = b.d3dmetal_dxgi();
        assert_eq!(dxgi.vendor_id, Some(vendor), "{text}");
        assert_eq!(dxgi.device_id, Some(device), "{text}");
    }
}

#[test]
fn a_d3dmetal_bottle_s_settings_override_d3dmetal_s_dxgi() {
    let b = Bottle::new(
        &format!(
            "{D3DMETAL_ENV}\"D3DM_VENDOR_ID\" = \"0x10DE\"\n\"D3DM_DEVICE_ID\" = \"0x2B85\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 5090\"\n"
        ),
        false,
    );
    assert_eq!(
        values(b.d3dmetal_dxgi()),
        LayerReport {
            card: Some("NVIDIA GeForce RTX 5090".into()),
            device_id: Some(0x2B85),
            tells: Some("RTX 5090".into()),
            ..nvidia_entry(b.conf())
        }
    );
}

#[test]
fn a_d3dmetal_device_id_alone_keeps_d3dmetal_s_name() {
    let b = Bottle::new(
        &format!("{D3DMETAL_ENV}{METALFX_ENV}\"D3DM_DEVICE_ID\" = \"0x2B85\"\n"),
        false,
    );
    b.nvngx();
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.device_id, Some(0x2B85));
    assert_eq!(dxgi.card.as_deref(), Some(COMPATIBILITY_MODE));
    assert!(
        dxgi.remedies.contains(&Remedy::BottleIdentity {
            bottle: b.dir.clone()
        }),
        "{dxgi:?}"
    );
}

#[test]
fn a_bottle_on_d3dmetal_3_reads_its_shared_entry_and_its_own_name() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    b.d3dmetal_build(D3dmetalBuild::V3);
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.vendor_id, Some(d3dmetal::UNKNOWN_APP_VENDOR));
    assert_eq!(dxgi.device_id, Some(0x66AF));
    assert_eq!(dxgi.driver.as_deref(), Some("30.0.15.1233"));
    assert_eq!(dxgi.card.as_deref(), Some(COMPATIBILITY_MODE));
    assert_eq!(dxgi.named_games, Some(named(D3dmetalBuild::V3)));
    // With the keys, 3.0 reports the card the bottle names.
    let b = Bottle::new(
        &format!(
            "{D3DMETAL_ENV}{METALFX_ENV}\"D3DM_DEVICE_ID\" = \"0x2684\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 4090\"\n"
        ),
        false,
    );
    b.d3dmetal_build(D3dmetalBuild::V3);
    b.nvngx();
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.vendor_id, Some(NVIDIA_VENDOR_ID));
    assert_eq!(dxgi.device_id, Some(0x2684));
    assert_eq!(dxgi.card.as_deref(), Some("NVIDIA GeForce RTX 4090"));
    assert_eq!(dxgi.driver.as_deref(), Some("30.0.15.1233"));
}

#[test]
fn a_runner_on_d3dmetal_3_tells_the_device_and_driver_every_bottle_gets() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    b.d3dmetal_build(D3dmetalBuild::V3);
    let dxgi = row(&b.c.see(), Layer::Dxgi, D3DMETAL);
    assert_eq!(dxgi.vendor_id, None);
    assert_eq!(dxgi.card, None);
    assert_eq!(dxgi.device_id, Some(0x66AF));
    assert_eq!(dxgi.driver.as_deref(), Some("30.0.15.1233"));
    assert_eq!(dxgi.why_unknown.as_deref(), Some(D3DMETAL_PER_BOTTLE));
    assert_eq!(dxgi.named_games, Some(named(D3dmetalBuild::V3)));
    // 3.0's NVAPI as shipped answers its own driver and branch, not 4.0b3's.
    let nvapi = row(&b.c.see(), Layer::Nvapi, D3DMETAL);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    assert_eq!(nvapi.driver.as_deref(), Some("561.09 (r560_88--11)"));
}

#[test]
fn a_bottle_that_turns_dlss_off_itself_is_pointed_at_its_own_setting() {
    let b = Bottle::new(
        &format!("{D3DMETAL_ENV}\"D3DM_ENABLE_METALFX\" = \"0\"\n"),
        false,
    );
    b.nvngx();
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.vendor_id, Some(d3dmetal::UNKNOWN_APP_VENDOR));
    assert!(
        dxgi.remedies.contains(&Remedy::Setting {
            setting: METALFX_KEY.into(),
            file: b.conf(),
        }),
        "{dxgi:?}"
    );
}

#[test]
fn a_bottle_without_dlss_is_pointed_at_gptk_for_it() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    let dxgi = b.d3dmetal_dxgi();
    assert!(
        dxgi.remedies.contains(&Remedy::BottleGptk {
            bottle: b.dir.clone()
        }),
        "{dxgi:?}"
    );
}

#[test]
fn a_patched_runner_s_bottle_without_dlss_needs_only_gptk_for_its_device() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    b.c.put_all(current);
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.device_id, Some(0x66AF));
    // 4.0b3's device and driver follow the vendor, so the step that gives
    // the bottle NVIDIA's fixes them; patching the runner again would not.
    assert!(
        dxgi.remedies.contains(&Remedy::BottleGptk {
            bottle: b.dir.clone()
        }),
        "{dxgi:?}"
    );
    assert!(!dxgi.remedies.contains(&Remedy::GpuIdentity), "{dxgi:?}");
}

#[test]
fn a_bottle_s_vendor_id_is_pointed_at_itself() {
    let b = Bottle::new(
        &format!("{D3DMETAL_ENV}\"D3DM_VENDOR_ID\" = \"0x1002\"\n"),
        false,
    );
    let dxgi = b.d3dmetal_dxgi();
    assert!(
        dxgi.remedies.contains(&Remedy::Setting {
            setting: D3DMETAL_VENDOR_KEY.into(),
            file: b.conf(),
        }),
        "{dxgi:?}"
    );
}

#[test]
fn a_d3dmetal_bottle_s_own_nvapi_is_not_the_one_games_load() {
    let b = Bottle::new(D3DMETAL_ENV, true);
    // Another GPTK folder, whose D3DMetal tells the picked card.
    let other = b.c.d3dmetal("apple_gptk3");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, d3dmetal_original()).unwrap();
    put(&other, &crossover_sites(sites::d3dmetal), current);
    let other_nvapi =
        b.c.lib()
            .join("apple_gptk3/wine/x86_64-windows/nvapi64.dll");
    fs::create_dir_all(other_nvapi.parent().unwrap()).unwrap();
    fs::write(other_nvapi, b"the other folder's nvapi64").unwrap();
    let placeholder = row(&b.see(), Layer::Nvapi, D3DMETAL);
    assert_eq!(placeholder.source, Some(b.c.d3dmetal("apple_gptk")));
    let dxmt = fs::read(b.c.nvapi()).unwrap();
    for own in [
        GPTK_NVAPI,
        b"the other folder's nvapi64",
        &nvapi::patch(&dxmt, &CROSSOVER).unwrap(),
        b"no DLL of any runner",
    ] {
        b.nvapi(Some(own));
        assert_eq!(row(&b.see(), Layer::Nvapi, D3DMETAL), placeholder);
    }
}

#[test]
fn a_bottle_without_nvapi64_has_no_nvapi() {
    for env in [D3DMETAL_ENV, DXMT_ENV] {
        let b = Bottle::new(env, true);
        b.nvapi(None);
        let nvapi = b.see().pop().unwrap();
        assert_eq!(nvapi.layer, Layer::Nvapi);
        assert_eq!(
            nvapi.why_unknown.as_deref(),
            Some(NO_NVAPI_IN_BOTTLE),
            "{env}"
        );
    }
}

#[test]
fn a_dxmt_bottle_s_placeholder_loads_dxmt_s_nvapi_behind_its_switch() {
    let on = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    let nvapi = row(&on.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.source, Some(on.c.nvapi()));
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    let off = Bottle::new(DXMT_ENV, true);
    assert_eq!(
        row(&off.see(), Layer::Nvapi, DXMT),
        LayerReport::unknown(Layer::Nvapi, DXMT, Some(off.c.nvapi()), NVAPI_OFF)
    );
}

/// After Cuvee's DXMT leaves the CrossOver, by a restore or an update of
/// it, the bottle can still hold the copy that tells the picked card.
#[test]
fn a_dxmt_bottle_s_own_nvapi_is_not_the_one_games_load() {
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    let patched = nvapi::patch(&fs::read(b.c.nvapi()).unwrap(), &CROSSOVER).unwrap();
    fs::write(b.c.nvapi(), no_card_nvapi()).unwrap();
    b.nvapi(Some(&patched));
    let nvapi = row(&b.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.source, Some(b.c.nvapi()));
    assert_eq!(nvapi.card, None);
    assert_eq!(nvapi.tells.as_deref(), Some("no card"));
    assert_eq!(nvapi.verdict, Verdict::Other);
    assert_eq!(nvapi.remedies, [Remedy::Dxmt]);
}

#[test]
fn where_dxmt_has_no_nvapi_a_bottle_s_own_is_the_one_games_load() {
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    let shipped = fs::read(b.c.nvapi()).unwrap();
    fs::remove_file(b.c.nvapi()).unwrap();
    // CrossOver's placeholder is none.
    let nvapi = row(&b.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.source, Some(b.c.nvapi()));
    assert_eq!(nvapi.verdict, Verdict::Unread);
    b.nvapi(Some(&shipped));
    let nvapi = row(&b.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.source, Some(b.system32_nvapi()));
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("DXMT's NVAPI reports RTX 4090, not the RTX 5090.")
    );
    // The bottle's DXMT step would copy the CrossOver's, which has none.
    assert_eq!(nvapi.remedies, [Remedy::Dxmt]);
}

#[test]
fn a_dxmt_bottle_s_config_and_switch_make_its_dxgi() {
    let b = Bottle::new(
        &format!(
            "{DXMT_ENV}{NVEXT_ENV}\"DXMT_CONFIG\" = \"dxgi.customDeviceId=2B85;dxgi.customDeviceDesc=\\\"NVIDIA GeForce RTX 5090\\\"\"\n"
        ),
        true,
    );
    assert_eq!(
        values(row(&b.see(), Layer::Dxgi, DXMT)),
        LayerReport {
            layer: Layer::Dxgi,
            backend: DXMT,
            source: Some(b.conf()),
            card: Some("NVIDIA GeForce RTX 5090".into()),
            vendor_id: Some(NVIDIA_VENDOR_ID),
            device_id: Some(0x2B85),
            driver: None,
            why_unknown: None,
            verdict: Verdict::Unread,
            short_of_card: None,
            runner_wide: false,
            folders: Vec::new(),
            remedies: Vec::new(),
            left_as_is: None,
            mac_gpu: false,
            no_card: false,
            old_driver: false,
            tells: Some("RTX 5090".into()),
            unsupported: None,
            named_games: None,
            arch: None,
        }
    );
}

#[test]
fn a_dxmt_bottle_without_settings_tells_the_mac_s_own_gpu() {
    let b = Bottle::new(DXMT_ENV, true);
    assert_eq!(
        values(row(&b.see(), Layer::Dxgi, DXMT)),
        LayerReport {
            vendor_id: Some(APPLE_VENDOR_ID),
            device_id: Some(DXMT_DEFAULT_DEVICE_ID),
            mac_gpu: true,
            tells: Some(MAC_GPU.into()),
            ..LayerReport::unknown(Layer::Dxgi, DXMT, None, DXMT_NAMES_MAC)
        }
    );
}

#[test]
fn a_bottle_whose_backend_no_crossover_has_says_so() {
    for (env, why) in [(DXMT_ENV, NO_DXMT), (D3DMETAL_ENV, NO_D3DMETAL)] {
        let b = Bottle::new(env, false);
        fs::remove_dir_all(b.c.lib().join("apple_gptk")).unwrap();
        for layer in [Layer::Dxgi, Layer::Nvapi] {
            let r = b.see().into_iter().find(|r| r.layer == layer).unwrap();
            assert_eq!(r.why_unknown.as_deref(), Some(why), "{env} {layer:?}");
            assert_eq!(r.source, None);
        }
    }
}

#[test]
fn a_bottle_of_another_backend_or_none_says_so() {
    let other = Bottle::new("\"CX_GRAPHICS_BACKEND\" = \"dxvk\"\n", false);
    let dxvk = Some(Backend::Other("dxvk".into()));
    let layers = other.see();
    assert_eq!(
        row(&layers, Layer::Dxgi, dxvk.clone())
            .why_unknown
            .as_deref(),
        Some("This bottle runs games with DXVK, whose DXGI Cuvee does not read.")
    );
    assert_eq!(
        row(&layers, Layer::Nvapi, dxvk).why_unknown.as_deref(),
        Some("This bottle runs games with DXVK, whose NVAPI Cuvee does not read.")
    );
    let unset = Bottle::new("", false);
    let layers = unset.see();
    for layer in [Layer::Dxgi, Layer::Nvapi] {
        assert_eq!(
            row(&layers, layer, Some(Backend::Unset))
                .why_unknown
                .as_deref(),
            Some(NO_BACKEND)
        );
    }
}

#[test]
fn each_crossover_shows_the_bottle_with_its_own_wine_only() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    let preview = b.c.dir.path().join("CrossOver Preview.app");
    crossover_bundle(&preview, true);
    let winemac = preview.join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/winemac.so");
    put(&winemac, &crossover_sites(sites::winemac), current);
    let wine = |layers: Vec<LayerReport>| -> Vec<Option<String>> {
        layers
            .into_iter()
            .filter(|r| r.layer == Layer::WineDevices)
            .map(|r| r.card)
            .collect()
    };
    assert_eq!(wine(b.see()), vec![None], "the unpatched CrossOver");
    assert_eq!(
        wine(b.see_under(&preview)),
        vec![Some("NVIDIA GeForce RTX 5090".into())],
        "the patched one"
    );
}

#[test]
fn a_bottle_under_what_is_no_crossover_is_an_error() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    let gone = b.c.app.clone();
    fs::remove_dir_all(&gone).unwrap();
    let err = b
        .engine()
        .games_see_bottle(&b.dir, &gone, crate::Card::Rtx5090)
        .unwrap_err();
    assert!(matches!(err, Error::NotRunner { .. }), "{err:?}");
}

#[test]
fn a_bottle_under_a_yaagl_folder_is_an_error_saying_yaagl_runs_none() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    let y = Yaagl::new();
    let err = b
        .engine()
        .games_see_bottle(&b.dir, &y.data, crate::Card::Rtx5090)
        .unwrap_err();
    assert!(
        matches!(&err, Error::NotRunner { why, .. } if why.contains("Yaagl runs no CrossOver bottle")),
        "{err:?}"
    );
}

#[test]
fn a_folder_that_is_no_bottle_is_an_error() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    let err = Engine::new(Paths::under_home(b.c.dir.path()))
        .games_see_bottle(b.c.dir.path(), &b.c.app, crate::Card::Rtx5090)
        .unwrap_err();
    assert!(matches!(err, Error::NotBottle { .. }), "{err:?}");
}

#[test]
fn a_bottle_s_nvapi64_that_cannot_be_read_says_so() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    b.nvapi(None);
    fs::create_dir(b.system32_nvapi()).unwrap();
    let why = row(&b.see(), Layer::Nvapi, D3DMETAL).why_unknown.unwrap();
    assert!(why.starts_with("nvapi64.dll could not be read: "), "{why}");
}

// Rule 6: what disagrees with Wine.

/// A bundle beside `b`'s CrossOver whose Wine and DXMT NVAPI are as given.
fn second_crossover(b: &Bottle, wine: Form) -> PathBuf {
    let preview = b.c.dir.path().join("CrossOver Preview.app");
    crossover_bundle(&preview, true);
    let unix = preview.join("Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix");
    put(&unix.join(WINEMAC), &crossover_sites(sites::winemac), wine);
    put(&unix.join(WIN32U), &crossover_sites(sites::win32u), wine);
    let nvapi =
        preview.join("Contents/SharedSupport/CrossOver/lib/dxmt/x86_64-windows/nvapi64.dll");
    fs::create_dir_all(nvapi.parent().unwrap()).unwrap();
    fs::write(&nvapi, Dll::shipped().bytes()).unwrap();
    preview
}

// Rule 6: each row judged against the picked card.

/// Each row's layer, backend and verdict, in order.
fn verdicts(layers: &[LayerReport]) -> Vec<(Layer, Option<Backend>, Verdict)> {
    layers
        .iter()
        .map(|r| (r.layer, r.backend.clone(), r.verdict))
        .collect()
}

#[test]
fn rows_holding_the_picked_card_tell_it() {
    let c = CrossOver::new(1, true);
    c.put_all(current);
    let patched = nvapi::patch(&fs::read(c.nvapi()).unwrap(), &CROSSOVER).unwrap();
    fs::write(c.nvapi(), patched).unwrap();
    let layers = c.see();
    // Wine's driver in Windows' form and NVAPI's in its own are both the
    // identity's.
    assert_eq!(
        verdicts(&layers),
        vec![
            (Layer::WineDevices, None, Verdict::Tells),
            (Layer::Dxgi, D3DMETAL, Verdict::PerBottle),
            (Layer::Dxgi, DXMT, Verdict::PerBottle),
            (Layer::Nvapi, D3DMETAL, Verdict::Tells),
            (Layer::Nvapi, DXMT, Verdict::Tells),
        ]
    );
    for r in layers {
        assert_eq!(r.short_of_card, None, "{r:?}");
        assert!(r.remedies.is_empty(), "{r:?}");
    }
}

#[test]
fn wine_holding_another_card_than_the_pick_is_fixed_by_the_gpu_identity() {
    // Every layer patched as the RTX 5090 while the RTX 4090 is picked.
    let c = CrossOver::new(1, true);
    patched_as(&c, Card::Rtx5090);
    let layers = c.engine.games_see(&c.app, Card::Rtx4090).unwrap().layers;
    let wine = row(&layers, Layer::WineDevices, None);
    assert_eq!(wine.verdict, Verdict::Other);
    assert_eq!(
        wine.short_of_card.as_deref(),
        Some("Wine reports RTX 5090, not the RTX 4090.")
    );
    assert_eq!(wine.remedies, [Remedy::GpuIdentity]);
}

#[test]
fn an_id_other_than_the_pick_s_is_said_with_the_card_it_names() {
    let b = Bottle::dlss("");
    b.c.put_all(last_other);
    let dxgi = b.d3dmetal_dxgi();
    assert_eq!(dxgi.verdict, Verdict::Other);
    assert_eq!(
        dxgi.short_of_card.as_deref(),
        Some("D3DMetal's DXGI reports device 10DE:2684 (RTX 4090), not the RTX 5090.")
    );
}

#[test]
fn a_driver_other_than_the_pick_s_is_said_alone() {
    // An earlier tool's identity: the RTX 5090 with driver 621.24.
    let c = CrossOver::new(1, false);
    c.put_all(last_other);
    let nvapi = row(&c.see(), Layer::Nvapi, D3DMETAL);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 5090"));
    assert_eq!(nvapi.verdict, Verdict::Other);
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("D3DMetal's NVAPI reports driver 621.24 (r616_41), not the RTX 5090's.")
    );
    assert!(nvapi.old_driver);
}

#[test]
fn a_row_off_by_its_card_and_driver_is_not_off_by_its_driver_alone() {
    // The earlier tool's RTX 5090 with driver 621.24, the RTX 4090 picked.
    let c = CrossOver::new(1, false);
    c.put_all(last_other);
    let layers = c.engine.games_see(&c.app, Card::Rtx4090).unwrap().layers;
    let nvapi = row(&layers, Layer::Nvapi, D3DMETAL);
    assert_eq!(nvapi.verdict, Verdict::Other);
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("D3DMetal's NVAPI reports RTX 5090, not the RTX 4090.")
    );
    assert!(!nvapi.old_driver);
}

#[test]
fn an_nvapi_naming_another_card_is_other() {
    let c = CrossOver::new(0, true);
    put(&c.unix(WINEMAC), &crossover_sites(sites::winemac), current);
    put(&c.unix(WIN32U), &crossover_sites(sites::win32u), current);
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.verdict, Verdict::Other);
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("DXMT's NVAPI reports RTX 4090, not the RTX 5090.")
    );
}

#[test]
fn a_dxgi_name_other_than_the_pick_s_is_other() {
    let b = Bottle::dlss(
        "\"D3DM_DEVICE_ID\" = \"0x2B85\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 4090\"\n",
    );
    b.c.put_all(current);
    let dxgi = row(&b.see(), Layer::Dxgi, D3DMETAL);
    assert_eq!(dxgi.verdict, Verdict::Other);
    assert_eq!(
        dxgi.short_of_card.as_deref(),
        Some("D3DMetal's DXGI reports RTX 4090, not the RTX 5090.")
    );
}

#[test]
fn wine_s_shipped_driver_is_other_than_the_pick_s() {
    // win32u.so as shipped: Wine reports NVIDIA's 560.94.
    let c = CrossOver::new(1, false);
    put(&c.unix(WINEMAC), &crossover_sites(sites::winemac), current);
    let wine = row(&c.see(), Layer::WineDevices, None);
    assert_eq!(wine.driver.as_deref(), Some("35.0.15.6094"));
    assert_eq!(wine.verdict, Verdict::Other);
    assert_eq!(
        wine.short_of_card.as_deref(),
        Some("Wine reports driver 560.94, not the RTX 5090's.")
    );
    assert!(wine.old_driver);
    assert_eq!(wine.remedies, [Remedy::GpuIdentity]);
}

#[test]
fn a_row_that_read_nothing_is_unread_and_needs_nothing() {
    let c = CrossOver::new(1, true);
    fs::write(c.unix(WINEMAC), b"no Wine").unwrap();
    fs::write(c.nvapi(), b"no NVAPI").unwrap();
    let layers = c.see();
    for r in [
        row(&layers, Layer::WineDevices, None),
        row(&layers, Layer::Nvapi, DXMT),
    ] {
        assert_eq!(r.verdict, Verdict::Unread, "{r:?}");
        assert_eq!(r.short_of_card, None, "{r:?}");
        assert!(r.remedies.is_empty(), "{r:?}");
    }
}

#[test]
fn a_runner_s_per_bottle_row_holding_another_card_s_values_is_other() {
    // D3DMetal 3.0 tells the runner its device and driver: as shipped,
    // they are no card of Cuvee's.
    let c = CrossOver::new(0, false);
    let binary = c.d3dmetal("apple_gptk3");
    fs::create_dir_all(binary.parent().unwrap()).unwrap();
    fs::write(&binary, d3dmetal_image(D3dmetalBuild::V3, 0, 0)).unwrap();
    let dxgi = row(&c.see(), Layer::Dxgi, D3DMETAL);
    assert!(dxgi.device_id.is_some(), "{dxgi:?}");
    assert_eq!(dxgi.verdict, Verdict::Other);
    assert_eq!(dxgi.remedies, [Remedy::GpuIdentity]);
}

#[test]
fn a_bottle_s_nvapi_is_read_from_the_crossover_that_runs_it() {
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    put(
        &b.c.unix(WINEMAC),
        &crossover_sites(sites::winemac),
        current,
    );
    put(&b.c.unix(WIN32U), &crossover_sites(sites::win32u), current);
    let preview = second_crossover(&b, first_other);
    let sources = |layers: Vec<LayerReport>| -> Vec<PathBuf> {
        layers
            .into_iter()
            .filter(|r| r.layer == Layer::Nvapi)
            .map(|r| r.source.unwrap())
            .collect()
    };
    assert_eq!(sources(b.see()), vec![b.c.nvapi()]);
    assert_eq!(
        sources(b.see_under(&preview)),
        vec![preview.join("Contents/SharedSupport/CrossOver/lib/dxmt/x86_64-windows/nvapi64.dll")]
    );
}

#[test]
fn a_dxmt_bottle_s_placeholder_tells_the_card_cuvee_patched_into_lib_dxmt() {
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    put(
        &b.c.unix(WINEMAC),
        &crossover_sites(sites::winemac),
        current,
    );
    put(&b.c.unix(WIN32U), &crossover_sites(sites::win32u), current);
    // What Cuvee's DXMT install leaves in lib/dxmt.
    let patched = nvapi::patch(&fs::read(b.c.nvapi()).unwrap(), &CROSSOVER).unwrap();
    fs::write(b.c.nvapi(), patched).unwrap();
    let nvapi = row(&b.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.source, Some(b.c.nvapi()));
    assert_eq!(nvapi.card.as_deref(), Some("RTX 5090"));
    assert_eq!(nvapi.driver.as_deref(), Some("999.99 (r999_99)"));
    assert_eq!(nvapi.verdict, Verdict::Tells);
}

#[test]
fn drivers_are_read_as_nvidia_numbers_them() {
    for (text, number) in [
        ("999.99 (r999_99)", Some(99_999)),
        ("621.24", Some(62_124)),
        ("32.0.16.2124", Some(62_124)),
        ("35.0.15.6094", Some(56_094)),
        ("621.2", None),
        ("32.0.16.212", None),
        ("32.0.1x.2124", None),
        ("1.2.3", None),
        ("", None),
    ] {
        assert_eq!(driver_number(text), number, "{text:?}");
    }
}

#[test]
fn identities_that_share_a_card_name_share_their_nvapi_name() {
    // Rule 6 finds Wine's identity by its card name alone.
    for a in known_identities() {
        for b in known_identities().filter(|b| b.name == a.name) {
            assert_eq!(a.nvapi_name, b.nvapi_name, "{}", a.name);
        }
    }
}

// Rule 7: what makes a disagreeing row agree.

fn remedies(layers: &[LayerReport], layer: Layer, backend: Option<Backend>) -> Vec<Remedy> {
    row(layers, layer, backend).remedies
}

/// Wine and win32u patched with CrossOver's identity.
fn current_wine(c: &CrossOver) {
    put(&c.unix(WINEMAC), &crossover_sites(sites::winemac), current);
    put(&c.unix(WIN32U), &crossover_sites(sites::win32u), current);
}

#[test]
fn a_row_that_agrees_has_no_remedy() {
    let c = CrossOver::new(1, true);
    c.put_all(current);
    let patched = nvapi::patch(&fs::read(c.nvapi()).unwrap(), &CROSSOVER).unwrap();
    fs::write(c.nvapi(), patched).unwrap();
    assert!(c.see().iter().all(|r| r.remedies.is_empty()));
}

#[test]
fn dxmt_s_nvapi_as_shipped_is_fixed_by_the_runner_s_dxmt() {
    let c = CrossOver::new(0, true);
    current_wine(&c);
    assert_eq!(remedies(&c.see(), Layer::Nvapi, DXMT), [Remedy::Dxmt]);
}

#[test]
fn a_wine_behind_the_identity_is_fixed_by_the_gpu_identity_and_each_nvapi_by_its_own() {
    // Wine on the earlier identity, which differs from the pick by its
    // driver; DXMT's NVAPI as shipped, by its card.
    let c = CrossOver::new(0, true);
    put(
        &c.unix(WINEMAC),
        &crossover_sites(sites::winemac),
        last_other,
    );
    put(&c.unix(WIN32U), &crossover_sites(sites::win32u), last_other);
    let layers = c.see();
    assert_eq!(
        remedies(&layers, Layer::WineDevices, None),
        [Remedy::GpuIdentity]
    );
    assert_eq!(remedies(&layers, Layer::Nvapi, DXMT), [Remedy::Dxmt]);
    // Cuvee's NVAPI tells the pick, whatever Wine tells.
    let patched = nvapi::patch(&fs::read(c.nvapi()).unwrap(), &CROSSOVER).unwrap();
    fs::write(c.nvapi(), patched).unwrap();
    let layers = c.see();
    assert_eq!(row(&layers, Layer::Nvapi, DXMT).verdict, Verdict::Tells);
    assert_eq!(
        remedies(&layers, Layer::WineDevices, None),
        [Remedy::GpuIdentity]
    );
}

#[test]
fn d3dmetal_on_another_identity_is_fixed_by_the_gpu_identity() {
    let b = Bottle::dlss("");
    current_wine(&b.c);
    put(
        &b.c.d3dmetal("apple_gptk"),
        &crossover_sites(sites::d3dmetal),
        last_other,
    );
    let layers = b.see();
    assert_eq!(row(&layers, Layer::Dxgi, D3DMETAL).verdict, Verdict::Other);
    assert_eq!(
        remedies(&layers, Layer::Dxgi, D3DMETAL),
        [
            Remedy::GpuIdentity,
            Remedy::BottleIdentity {
                bottle: b.dir.clone()
            }
        ]
    );
}

#[test]
fn a_dxmt_bottle_s_placeholder_is_fixed_by_the_runner_s_dxmt() {
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    current_wine(&b.c);
    assert_eq!(remedies(&b.see(), Layer::Nvapi, DXMT), [Remedy::Dxmt]);
}

#[test]
fn a_dxmt_bottle_without_an_id_is_fixed_by_its_identity() {
    // DXMT's NVIDIA switch on and no DXMT_CONFIG: NVIDIA's vendor, device 0.
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    current_wine(&b.c);
    assert_eq!(
        remedies(&b.see(), Layer::Dxgi, DXMT),
        [Remedy::BottleIdentity {
            bottle: b.dir.clone()
        }]
    );
}

#[test]
fn a_dxmt_bottle_without_its_switch_is_fixed_by_its_dxmt_step_then_identity() {
    let b = Bottle::new(DXMT_ENV, true);
    current_wine(&b.c);
    let bottle = b.dir.clone();
    assert_eq!(
        remedies(&b.see(), Layer::Dxgi, DXMT),
        [
            Remedy::BottleDxmt {
                bottle: bottle.clone()
            },
            Remedy::BottleIdentity { bottle }
        ]
    );
}

#[test]
fn a_dxmt_bottle_s_own_switch_off_is_named_where_it_is_set() {
    // The DXMT step keeps a bottle's own DXMT_ENABLE_NVEXT, "0" included.
    let b = Bottle::new(&format!("{DXMT_ENV}\"DXMT_ENABLE_NVEXT\" = \"0\"\n"), true);
    current_wine(&b.c);
    assert_eq!(
        remedies(&b.see(), Layer::Dxgi, DXMT),
        [
            Remedy::Setting {
                setting: "DXMT_ENABLE_NVEXT".into(),
                file: b.conf()
            },
            Remedy::BottleIdentity {
                bottle: b.dir.clone()
            }
        ]
    );
}

/// Applying the GPU identity replaces a card Cuvee wrote into a bottle.
#[test]
fn a_bottle_holding_another_of_cuvee_s_cards_is_fixed_by_its_identity() {
    let d3dmetal = Bottle::dlss(
        "\"D3DM_DEVICE_ID\" = \"0x2684\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 4090\"\n",
    );
    d3dmetal.c.put_all(current);
    let dxmt = Bottle::new(
        &format!(
            "{DXMT_ENV}{NVEXT_ENV}\"DXMT_CONFIG\" = \"dxgi.customDeviceId=2684;dxgi.customDeviceDesc=\\\"NVIDIA GeForce RTX 4090\\\"\"\n"
        ),
        true,
    );
    current_wine(&dxmt.c);
    for (b, backend) in [(d3dmetal, D3DMETAL), (dxmt, DXMT)] {
        assert_eq!(
            remedies(&b.see(), Layer::Dxgi, backend),
            [Remedy::BottleIdentity {
                bottle: b.dir.clone()
            }]
        );
    }
}

#[test]
fn a_bottle_s_card_that_is_cuvee_s_in_part_is_named_where_the_rest_is_set() {
    // The id is one Cuvee writes, the name is not.
    let b = Bottle::dlss(
        "\"D3DM_DEVICE_ID\" = \"0x2684\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"My RTX 4090\"\n",
    );
    b.c.put_all(current);
    assert_eq!(
        remedies(&b.see(), Layer::Dxgi, D3DMETAL),
        [
            Remedy::BottleIdentity {
                bottle: b.dir.clone()
            },
            Remedy::Setting {
                setting: "D3DM_DEVICE_DESCRIPTION".into(),
                file: b.conf()
            }
        ]
    );
}

#[test]
fn a_dxmt_config_id_of_the_bottle_s_own_is_named_where_it_is_set() {
    let b = Bottle::new(
        &format!(
            "{DXMT_ENV}{NVEXT_ENV}\"DXMT_CONFIG\" = \"dxgi.customDeviceId=2782;dxgi.customDeviceDesc=\\\"NVIDIA GeForce RTX 5090\\\"\"\n"
        ),
        true,
    );
    current_wine(&b.c);
    assert_eq!(
        remedies(&b.see(), Layer::Dxgi, DXMT),
        [Remedy::Setting {
            setting: "dxgi.customDeviceId in DXMT_CONFIG".into(),
            file: b.conf()
        }]
    );
}

#[test]
fn a_d3dmetal_bottle_s_own_settings_are_named_where_they_are_set() {
    // Cuvee writes the RTX 4090's id as 0x2684, and no RTX 4070 Ti.
    let b = Bottle::dlss(
        "\"D3DM_DEVICE_ID\" = \"9860\"\n\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 4070 Ti\"\n",
    );
    b.c.put_all(current);
    let setting = |name: &str| Remedy::Setting {
        setting: name.into(),
        file: b.conf(),
    };
    assert_eq!(
        remedies(&b.see(), Layer::Dxgi, D3DMETAL),
        [
            setting("D3DM_DEVICE_ID"),
            setting("D3DM_DEVICE_DESCRIPTION")
        ]
    );
}

/// A Yaagl whose Wine and NVIDIA switch tell Yaagl's identity, with
/// `conf` as its dxmt.conf.
fn patched_yaagl(conf: &str) -> Yaagl {
    let y = Yaagl::new();
    put(
        &y.unix(WINEMAC),
        &sites::yaagl_winemac(&YAAGL, &[]).unwrap(),
        current,
    );
    put(
        &y.unix(WIN32U),
        &sites::win32u(&YAAGL, &[]).unwrap(),
        current,
    );
    fs::write(y.conf(), conf).unwrap();
    y.user_reg(true);
    y
}

#[test]
fn a_yaagl_dxmt_conf_value_of_its_own_is_named_where_it_is_set() {
    let y = patched_yaagl("dxgi.customDeviceId = 2B85\n");
    assert_eq!(
        remedies(&y.see(), Layer::Dxgi, DXMT),
        [Remedy::Setting {
            setting: "dxgi.customDeviceId".into(),
            file: y.conf()
        }]
    );
}

#[test]
fn a_yaagl_dxmt_conf_value_cuvee_added_is_fixed_by_the_gpu_identity() {
    let y = patched_yaagl("dxgi.customDeviceId = 2B85\n");
    let notes = Paths::under_home(&y._dir.path().join("home"))
        .keep_root
        .join("Settings/Yaagl OS");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("dxmt.conf.added"), "dxgi.customDeviceId\n").unwrap();
    assert_eq!(remedies(&y.see(), Layer::Dxgi, DXMT), [Remedy::GpuIdentity]);
}

#[test]
fn a_yaagl_without_its_nvidia_switch_is_fixed_by_the_gpu_identity() {
    let y = patched_yaagl("");
    y.user_reg(false);
    assert_eq!(remedies(&y.see(), Layer::Dxgi, DXMT), [Remedy::GpuIdentity]);
}

// Cards: every layer tells the card a runner was patched as, and remedies
// lead toward the card picked for it.

/// A CrossOver binary's sites for `identity`, with every other form.
fn sites_as(sites_for: SitesFor, identity: &GpuIdentity) -> Vec<Site> {
    sites_for(
        identity,
        &other_forms(sites_for, identity, CROSSOVER_EARLIER),
    )
    .unwrap()
}

/// `c` with Wine, D3DMetal and DXMT's NVAPI all patched as `card`.
fn patched_as(c: &CrossOver, card: Card) {
    let identity = RunnerKind::CrossOver.identity(card);
    put(
        &c.unix(WINEMAC),
        &sites_as(sites::winemac, identity),
        current,
    );
    put(&c.unix(WIN32U), &sites_as(sites::win32u, identity), current);
    put(
        &c.d3dmetal("apple_gptk"),
        &sites_as(sites::d3dmetal, identity),
        current,
    );
    let patched = nvapi::patch(&fs::read(c.nvapi()).unwrap(), identity).unwrap();
    fs::write(c.nvapi(), patched).unwrap();
}

#[test]
fn a_crossover_patched_as_any_card_tells_it_in_every_layer() {
    for card in Card::ALL {
        let c = CrossOver::new(1, true);
        patched_as(&c, card);
        let layers = c.engine.games_see(&c.app, card).unwrap().layers;
        let identity = RunnerKind::CrossOver.identity(card);
        assert_eq!(layers[0].card.as_deref(), Some(identity.name), "{card:?}");
        assert_eq!(layers[0].device_id, Some(identity.device_id), "{card:?}");
        for nvapi in layers.iter().filter(|r| r.layer == Layer::Nvapi) {
            assert_eq!(nvapi.card.as_deref(), Some(identity.nvapi_name), "{card:?}");
        }
        assert!(
            layers
                .iter()
                .all(|r| matches!(r.verdict, Verdict::Tells | Verdict::PerBottle)),
            "{layers:?}"
        );
    }
}

#[test]
fn remedies_lead_toward_the_picked_card() {
    // Wine as the RTX 5090, DXMT's NVAPI as shipped, the RTX 4090.
    let c = CrossOver::new(0, true);
    current_wine(&c);
    let picked = |card| {
        let layers = c.engine.games_see(&c.app, card).unwrap().layers;
        (
            remedies(&layers, Layer::WineDevices, None),
            remedies(&layers, Layer::Nvapi, DXMT),
        )
    };
    // Toward the RTX 4090, only Wine is behind.
    assert_eq!(picked(Card::Rtx4090), (vec![Remedy::GpuIdentity], vec![]));
    // Toward the RTX 5090, only DXMT is.
    assert_eq!(picked(Card::Rtx5090), (vec![], vec![Remedy::Dxmt]));
    // Toward the RTX 4070, both are.
    assert_eq!(
        picked(Card::Rtx4070),
        (vec![Remedy::GpuIdentity], vec![Remedy::Dxmt])
    );
}

/// DXMT's NVAPI as shipped with its card name in `.rdata` too, as DXMT
/// f0f9000's build has it, so Cuvee cannot patch it (rule 8).
fn name_twice() -> Vec<u8> {
    Dll::names_card_twice(b"RTX 4090").bytes()
}

const LEFT_AS_IS: &str =
    "Cuvee leaves this nvapi64.dll as it is, because its card name is found 2 times.";

#[test]
fn an_nvapi_cuvee_cannot_patch_still_tells_dxmt_s_card_and_warns() {
    // Wine as the RTX 5090, DXMT's NVAPI the RTX 4090 Cuvee cannot patch.
    let c = CrossOver::new(0, true);
    fs::write(c.nvapi(), name_twice()).unwrap();
    current_wine(&c);
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    assert_eq!(nvapi.driver.as_deref(), Some("999.99 (r57218_000)"));
    assert_eq!(nvapi.why_unknown, None);
    assert_eq!(nvapi.left_as_is.as_deref(), Some(LEFT_AS_IS));
    assert_eq!(nvapi.verdict, Verdict::Other);
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("DXMT's NVAPI reports RTX 4090, not the RTX 5090.")
    );
    assert_eq!(
        nvapi.remedies,
        [
            Remedy::Card {
                card: Card::Rtx4090
            },
            Remedy::OtherDxmtBuild
        ]
    );
}

#[test]
fn an_nvapi_cuvee_cannot_patch_tells_the_pick_when_it_is_its_card() {
    let c = CrossOver::new(0, true);
    fs::write(c.nvapi(), name_twice()).unwrap();
    let identity = RunnerKind::CrossOver.identity(Card::Rtx4090);
    put(
        &c.unix(WINEMAC),
        &sites_as(sites::winemac, identity),
        current,
    );
    put(&c.unix(WIN32U), &sites_as(sites::win32u, identity), current);
    let layers = c.engine.games_see(&c.app, Card::Rtx4090).unwrap().layers;
    let nvapi = row(&layers, Layer::Nvapi, DXMT);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    assert_eq!(nvapi.left_as_is.as_deref(), Some(LEFT_AS_IS));
    assert_eq!(nvapi.verdict, Verdict::Tells);
    assert_eq!(nvapi.short_of_card, None);
    assert!(nvapi.remedies.is_empty());
}

#[test]
fn an_nvapi_cuvee_cannot_patch_beside_a_wine_behind_leaves_the_identity_to_wine() {
    // Wine on the earlier identity, picked the RTX 5090: Wine's row takes
    // the GPU identity, the NVAPI's the ways past it.
    let c = CrossOver::new(0, true);
    fs::write(c.nvapi(), name_twice()).unwrap();
    put(
        &c.unix(WINEMAC),
        &crossover_sites(sites::winemac),
        last_other,
    );
    put(&c.unix(WIN32U), &crossover_sites(sites::win32u), last_other);
    let layers = c.see();
    assert_eq!(
        remedies(&layers, Layer::WineDevices, None),
        [Remedy::GpuIdentity]
    );
    assert_eq!(
        remedies(&layers, Layer::Nvapi, DXMT),
        [
            Remedy::Card {
                card: Card::Rtx4090
            },
            Remedy::OtherDxmtBuild
        ]
    );
}

#[test]
fn an_nvapi_cuvee_cannot_patch_and_naming_another_card_too_tells_none() {
    use crate::dxmt::nvapi::testing::RDATA;
    let c = CrossOver::new(0, true);
    let mut dll = Dll::shipped();
    dll.put(RDATA, 32, b"RTX 5090");
    fs::write(c.nvapi(), dll.bytes()).unwrap();
    current_wine(&c);
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.card, None);
    assert_eq!(nvapi.left_as_is, None);
    assert_eq!(
        nvapi.why_unknown.as_deref(),
        Some("nvapi64.dll: its card name is found 2 times.")
    );
}

/// A row of `layer` that read nothing, as `judged` meets it before its
/// values are filled in.
fn bare(layer: Layer) -> LayerReport {
    LayerReport::unknown(layer, DXMT, None, "nothing read")
}

#[test]
fn a_row_that_read_any_one_value_of_the_pick_tells_it() {
    let own = RunnerKind::CrossOver.identity(CARD);
    let rows = [
        LayerReport {
            card: Some(own.nvapi_name.into()),
            ..bare(Layer::Nvapi)
        },
        LayerReport {
            vendor_id: Some(own.vendor_id),
            ..bare(Layer::Dxgi)
        },
        LayerReport {
            device_id: Some(own.device_id),
            ..bare(Layer::Dxgi)
        },
        LayerReport {
            driver: Some(nvapi_driver(own.driver, own.branch)),
            ..bare(Layer::Nvapi)
        },
    ];
    for row in rows {
        let told = not_own(&row, own);
        assert_eq!(told, [], "{row:?}");
        assert_eq!(verdict(&row, &told), Verdict::Tells, "{row:?}");
    }
    assert_eq!(verdict(&bare(Layer::Nvapi), &[]), Verdict::Unread);
}

#[test]
fn a_file_left_as_is_naming_the_picked_card_is_not_offered_that_card() {
    // Its driver alone differs: picking its card again changes nothing.
    let own = RunnerKind::CrossOver.identity(CARD);
    let row = LayerReport {
        card: Some(own.nvapi_name.into()),
        driver: Some("561.09 (r560_88)".into()),
        left_as_is: Some(LEFT_AS_IS.into()),
        ..bare(Layer::Nvapi)
    };
    let told = not_own(&row, own);
    assert_eq!(told, [Told::Driver]);
    assert_eq!(
        super::remedies(&row, &told, own, &Scope::CrossOver),
        [Remedy::OtherDxmtBuild]
    );
}

#[test]
fn a_dxmt_bottle_s_nvapi_cuvee_cannot_patch_is_fixed_by_its_card_or_another_build() {
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    current_wine(&b.c);
    fs::write(b.c.nvapi(), name_twice()).unwrap();
    let nvapi = row(&b.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.left_as_is.as_deref(), Some(LEFT_AS_IS));
    assert_eq!(
        nvapi.unsupported.map(|u| u.file),
        Some(NVAPI_DLL.to_owned())
    );
    assert_eq!(
        nvapi.remedies,
        [
            Remedy::Card {
                card: Card::Rtx4090
            },
            Remedy::OtherDxmtBuild
        ]
    );
}

#[test]
fn an_nvapi_whose_architecture_is_refused_still_tells_its_name_and_warns() {
    use crate::dxmt::nvapi::testing::{ARCH_AT, TEXT};
    let c = CrossOver::new(0, true);
    let mut dll = Dll::shipped();
    dll.put(TEXT, ARCH_AT, &[0xa0, 0x01, 0, 0, 0x02, 0, 0, 0]);
    fs::write(c.nvapi(), dll.bytes()).unwrap();
    current_wine(&c);
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    assert_eq!(nvapi.driver.as_deref(), Some("999.99 (r57218_000)"));
    assert_eq!(
        nvapi.left_as_is.as_deref(),
        Some("Cuvee leaves this nvapi64.dll as it is, because its architecture is not there.")
    );
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("DXMT's NVAPI reports RTX 4090, not the RTX 5090.")
    );
}

#[test]
fn an_nvapi_holding_no_branch_cuvee_knows_tells_its_name_without_a_driver() {
    use crate::dxmt::nvapi::testing::{BRANCH_AT, RDATA};
    let c = CrossOver::new(0, true);
    let mut dll = Dll::shipped();
    dll.put(RDATA, BRANCH_AT, b"r{}_001\0");
    fs::write(c.nvapi(), dll.bytes()).unwrap();
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.card.as_deref(), Some("RTX 4090"));
    assert_eq!(nvapi.driver, None);
}

#[test]
fn an_nvapi_cuvee_cannot_patch_telling_the_pick_needs_nothing_whatever_wine_tells() {
    // Wine as the RTX 5090, the RTX 4090 picked: the NVAPI tells the pick,
    // and only Wine's row needs the GPU identity.
    let c = CrossOver::new(0, true);
    fs::write(c.nvapi(), name_twice()).unwrap();
    current_wine(&c);
    let layers = c.engine.games_see(&c.app, Card::Rtx4090).unwrap().layers;
    assert_eq!(row(&layers, Layer::Nvapi, DXMT).verdict, Verdict::Tells);
    assert_eq!(remedies(&layers, Layer::Nvapi, DXMT), []);
    assert_eq!(
        remedies(&layers, Layer::WineDevices, None),
        [Remedy::GpuIdentity]
    );
}

#[test]
fn a_bottle_after_restore_shows_d3dmetal_s_card_and_leaves_wine_to_the_runner() {
    // The GPU identity restored: Wine and D3DMetal as shipped, DLSS on.
    let b = Bottle::dlss("");
    let layers = b.see();
    // Wine is the runner's: it counts against the pick, while its
    // sentence and its fix are the runner's to show.
    let wine = &layers[0];
    assert!(wine.mac_gpu);
    assert!(wine.runner_wide);
    assert_eq!(wine.verdict, Verdict::Other);
    assert_eq!(wine.short_of_card, None);
    assert!(wine.remedies.is_empty());
    let dxgi = row(&layers, Layer::Dxgi, D3DMETAL);
    assert_eq!(
        dxgi.short_of_card.as_deref(),
        Some("D3DMetal's DXGI reports device 10DE:2684 (RTX 4090), not the RTX 5090.")
    );
    // D3DMetal's own name is no card's: the bottle's identity names one.
    assert_eq!(
        dxgi.remedies,
        [
            Remedy::GpuIdentity,
            Remedy::BottleIdentity {
                bottle: b.dir.clone()
            }
        ]
    );
    let nvapi = row(&layers, Layer::Nvapi, D3DMETAL);
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("D3DMetal's NVAPI reports RTX 4090, not the RTX 5090.")
    );
    assert_eq!(nvapi.remedies, [Remedy::GpuIdentity]);
}

#[test]
fn a_bottle_s_wine_telling_the_pick_tells_it_there_too() {
    let b = Bottle::dlss("");
    current_wine(&b.c);
    let wine = row(&b.see(), Layer::WineDevices, None);
    assert!(wine.runner_wide);
    assert_eq!(wine.verdict, Verdict::Tells);
}

#[test]
fn a_runner_s_wine_is_its_own_with_its_sentence_and_fix() {
    let c = CrossOver::new(1, true);
    let wine = row(&c.see(), Layer::WineDevices, None);
    assert!(!wine.runner_wide);
    assert!(wine.short_of_card.is_some());
    assert_eq!(wine.remedies, [Remedy::GpuIdentity]);
}

#[test]
fn nvidia_s_vendor_without_a_device_is_short_of_the_card() {
    let b = Bottle::dlss("\"D3DM_DEVICE_ID\" = \"zz\"\n");
    let dxgi = row(&b.see(), Layer::Dxgi, D3DMETAL);
    assert_eq!(dxgi.vendor_id, Some(NVIDIA_VENDOR_ID));
    assert_eq!(dxgi.device_id, None);
    assert_eq!(dxgi.verdict, Verdict::Other);
    assert_eq!(
        dxgi.short_of_card.as_deref(),
        Some("D3DMetal's DXGI reports AMD Compatibility Mode, not the RTX 5090.")
    );
}

#[test]
fn dxmt_s_nvidia_switch_alone_reports_the_apple_gpu() {
    let b = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    let dxgi = row(&b.see(), Layer::Dxgi, DXMT);
    assert!(dxgi.mac_gpu);
    assert_eq!(dxgi.tells.as_deref(), Some(MAC_GPU));
    assert_eq!(
        dxgi.short_of_card.as_deref(),
        Some("DXMT's DXGI reports the Apple GPU, not the RTX 5090.")
    );
}

#[test]
fn each_row_tells_its_card_s_short_name_its_own_name_or_its_ids() {
    let tells = |env: &str| {
        let b = Bottle::new(&format!("{D3DMETAL_ENV}{env}"), false);
        row(&b.see(), Layer::Dxgi, D3DMETAL).tells
    };
    assert_eq!(
        tells("\"D3DM_DEVICE_DESCRIPTION\" = \"NVIDIA GeForce RTX 5090\"\n").as_deref(),
        Some("RTX 5090")
    );
    assert_eq!(
        tells("\"D3DM_DEVICE_DESCRIPTION\" = \"A Card\"\n").as_deref(),
        Some("A Card")
    );
    // D3DMetal's own name, whatever the device.
    assert_eq!(tells("").as_deref(), Some(COMPATIBILITY_MODE));
    assert_eq!(
        tells("\"D3DM_DEVICE_ID\" = \"0x1234\"\n").as_deref(),
        Some(COMPATIBILITY_MODE)
    );
    // A row without a name tells its ids.
    let ids = |device: u16| LayerReport {
        vendor_id: Some(NVIDIA_VENDOR_ID),
        device_id: Some(device),
        ..LayerReport::unknown(Layer::Dxgi, D3DMETAL, None, "")
    };
    assert_eq!(super::tells(&ids(0x2684)).as_deref(), Some("RTX 4090"));
    assert_eq!(super::tells(&ids(0x1234)).as_deref(), Some("10DE:1234"));
    // Nothing read tells nothing.
    let c = CrossOver::new(0, false);
    assert!(
        c.see()
            .iter()
            .filter(|r| r.layer != Layer::WineDevices)
            .all(|r| r.tells.is_none())
    );
}

#[test]
fn a_row_says_which_backend_serves_it_and_one_without_says_its_layer_alone() {
    let own = RunnerKind::CrossOver.identity(CARD);
    let mut row = LayerReport::unknown(Layer::Dxgi, None, None, "not read");
    row.vendor_id = Some(NVIDIA_VENDOR_ID);
    row.device_id = Some(0x2684);
    let said = |row: &LayerReport, apart| short_of_card(row, &[Told::Device], own, apart);
    let plain = "DXGI reports device 10DE:2684 (RTX 4090), not the RTX 5090.";
    assert_eq!(said(&row, false), plain);
    row.backend = Some(Backend::Unset);
    assert_eq!(said(&row, false), plain);
    row.backend = Some(Backend::Other("dxvk".to_owned()));
    assert_eq!(said(&row, false), format!("DXVK's {plain}"));
    row.backend = Some(Backend::Other("made-up".to_owned()));
    assert_eq!(said(&row, false), format!("made-up's {plain}"));
    // A folder is named only where the backend's folders read apart.
    row.backend = D3DMETAL;
    row.folders = vec!["apple_gptk3".to_owned()];
    assert_eq!(
        said(&row, false),
        "D3DMetal's DXGI reports device 10DE:2684 (RTX 4090), not the RTX 5090."
    );
    assert_eq!(
        said(&row, true),
        "D3DMetal's DXGI in apple_gptk3 reports device 10DE:2684 (RTX 4090), not the RTX 5090."
    );
}

/// What `row` says of a build Cuvee does not know, checking that its
/// reason keeps the detail in the engine's words.
fn unsupported(row: &LayerReport) -> Unsupported {
    let unsupported = row.unsupported.clone().expect("an unsupported build");
    assert_eq!(
        row.why_unknown.as_deref(),
        Some(format!("{}: {}.", unsupported.file, unsupported.detail).as_str())
    );
    unsupported
}

#[test]
fn a_winemac_of_a_build_cuvee_does_not_know_is_unsupported() {
    let c = CrossOver::new(0, false);
    fs::write(c.unix(WINEMAC), unknown_build()).unwrap();
    let wine = row(&c.see(), Layer::WineDevices, None);
    let unsupported = unsupported(&wine);
    assert_eq!(unsupported.file, WINEMAC);
    assert!(
        unsupported.detail.starts_with("GPU identity: "),
        "{unsupported:?}"
    );
    assert_eq!(wine.card, None);
    assert!(!wine.mac_gpu);
}

#[test]
fn a_win32u_of_a_build_cuvee_does_not_know_is_unsupported_beside_a_known_winemac() {
    for winemac in [None, Some(current as Form)] {
        let c = CrossOver::new(0, false);
        if let Some(form) = winemac {
            put(&c.unix(WINEMAC), &crossover_sites(sites::winemac), form);
        }
        fs::write(c.unix(WIN32U), unknown_build()).unwrap();
        let wine = row(&c.see(), Layer::WineDevices, None);
        let unsupported = wine.unsupported.expect("an unsupported win32u.so");
        assert_eq!(unsupported.file, WIN32U);
        // What winemac.so tells still stands.
        assert_eq!(wine.mac_gpu, winemac.is_none());
        assert_eq!(wine.card.is_some(), winemac.is_some());
        assert_eq!(wine.driver, None);
    }
}

#[test]
fn a_d3dmetal_of_a_build_cuvee_does_not_know_is_unsupported_in_both_rows() {
    let c = CrossOver::new(2, false);
    fs::write(c.d3dmetal("apple_gptk3"), unknown_build()).unwrap();
    let layers = c.see();
    for layer in [Layer::Dxgi, Layer::Nvapi] {
        let rows: Vec<&LayerReport> = layers
            .iter()
            .filter(|r| r.layer == layer && r.backend == D3DMETAL)
            .collect();
        assert_eq!(rows[0].source, Some(c.d3dmetal("apple_gptk")));
        assert_eq!(rows[0].unsupported, None);
        assert_eq!(rows[1].source, Some(c.d3dmetal("apple_gptk3")));
        assert_eq!(unsupported(rows[1]).file, "D3DMetal");
    }
}

#[test]
fn an_nvapi_of_a_build_cuvee_does_not_know_is_unsupported_whether_it_names_a_card_or_not() {
    use crate::dxmt::nvapi::testing::RDATA;
    let mut another = Dll::shipped();
    another.put(RDATA, 32, b"RTX 5090");
    for (data, card) in [(name_twice(), Some("RTX 4090")), (another.bytes(), None)] {
        let c = CrossOver::new(0, true);
        fs::write(c.nvapi(), data).unwrap();
        let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
        assert_eq!(
            nvapi.unsupported,
            Some(Unsupported {
                file: NVAPI_DLL.to_owned(),
                detail: "its card name is found 2 times".to_owned(),
            })
        );
        assert_eq!(nvapi.card.as_deref(), card);
    }
}

#[test]
fn a_missing_or_partly_patched_file_is_no_unsupported_build() {
    let c = CrossOver::new(1, true);
    fs::remove_file(c.unix(WINEMAC)).unwrap();
    fs::remove_file(c.nvapi()).unwrap();
    put_some(
        &c.d3dmetal("apple_gptk"),
        &crossover_sites(sites::d3dmetal),
        current,
        1,
    );
    for r in c.see() {
        assert_eq!(r.unsupported, None, "{r:?}");
    }
}

#[test]
fn a_partly_patched_nvapi_is_no_unsupported_build() {
    let c = CrossOver::new(0, true);
    let shipped = fs::read(c.nvapi()).unwrap();
    let patched = nvapi::patch(&shipped, &CROSSOVER).unwrap();
    let at = (0..shipped.len())
        .find(|&i| shipped[i] != patched[i])
        .unwrap();
    let mut mixed = shipped;
    mixed[at] = patched[at];
    fs::write(c.nvapi(), mixed).unwrap();
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert!(nvapi.left_as_is.is_some());
    assert_eq!(nvapi.unsupported, None);
}

#[test]
fn a_yaagl_wine_of_a_build_cuvee_does_not_know_is_unsupported() {
    let y = Yaagl::new();
    fs::write(y.unix(WINEMAC), unknown_build()).unwrap();
    let wine = row(&y.see(), Layer::WineDevices, None);
    assert_eq!(unsupported(&wine).file, WINEMAC);
}

/// DXMT's shipped NVAPI as DXMT's builds before GetFullName have it: no
/// code names a card or checks the architecture.
fn no_card_nvapi() -> Vec<u8> {
    Dll::names_no_card().bytes()
}

#[test]
fn an_nvapi_that_names_no_card_is_short_of_the_pick_and_fixed_by_cuvee_s_dxmt() {
    let c = CrossOver::new(0, true);
    fs::write(c.nvapi(), no_card_nvapi()).unwrap();
    let nvapi = row(&c.see(), Layer::Nvapi, DXMT);
    assert_eq!(nvapi.card, None);
    assert_eq!(nvapi.driver.as_deref(), Some("999.99 (r57218_000)"));
    assert_eq!(
        nvapi.why_unknown.as_deref(),
        Some("This NVAPI names no card, so games take the card from DXGI.")
    );
    // Its driver is Cuvee's, yet it names no card: games are not told the
    // pick, and the driver is not why.
    assert!(nvapi.no_card);
    assert_eq!(nvapi.tells.as_deref(), Some("no card"));
    assert_eq!(nvapi.verdict, Verdict::Other);
    assert!(!nvapi.old_driver);
    assert_eq!(
        nvapi.short_of_card.as_deref(),
        Some("DXMT's NVAPI names no card, not the RTX 5090.")
    );
    assert_eq!(nvapi.remedies, [Remedy::Dxmt]);
    assert_eq!(nvapi.left_as_is, None);
    // Not an unsupported build: Cuvee's DXMT replaces it whole.
    assert_eq!(nvapi.unsupported, None);
}

#[test]
fn crossover_26_s_wine_is_read_by_its_own_layout() {
    use crate::macho::testing::image;
    use crate::patch::testing::VENDOR;
    use crate::sites::testing::winemac_26_text;
    let c = CrossOver::new(0, true);
    fs::write(c.unix(WINEMAC), image(&winemac_26_text(0x5A), VENDOR)).unwrap();
    assert_eq!(
        c.see()[0],
        LayerReport {
            mac_gpu: true,
            tells: Some(MAC_GPU.into()),
            verdict: Verdict::Other,
            short_of_card: Some("Wine reports the Apple GPU, not the RTX 5090.".into()),
            remedies: vec![Remedy::GpuIdentity],
            ..LayerReport::unknown(
                Layer::WineDevices,
                None,
                Some(c.unix(WINEMAC)),
                WINE_NAMES_MAC
            )
        }
    );
}

#[test]
fn a_row_with_its_device_alone_tells_the_device() {
    let row = LayerReport {
        device_id: Some(0x66AF),
        ..LayerReport::unknown(
            Layer::Dxgi,
            Some(Backend::D3DMetal),
            None,
            D3DMETAL_PER_BOTTLE,
        )
    };
    assert_eq!(tells(&row).as_deref(), Some("device 66AF"));
}

#[test]
fn a_row_with_its_vendor_alone_tells_the_vendor() {
    let row = LayerReport {
        vendor_id: Some(0x106B),
        ..LayerReport::unknown(
            Layer::Dxgi,
            Some(Backend::D3DMetal),
            None,
            D3DMETAL_PER_BOTTLE,
        )
    };
    assert_eq!(tells(&row).as_deref(), Some("vendor 106B"));
}

#[test]
fn a_runner_s_d3dmetal_3_dxgi_tells_its_device() {
    let b = Bottle::new(D3DMETAL_ENV, false);
    b.d3dmetal_build(D3dmetalBuild::V3);
    let dxgi = row(&b.c.see(), Layer::Dxgi, D3DMETAL);
    assert_eq!(dxgi.tells.as_deref(), Some("device 66AF"));
}

#[test]
fn a_driver_shows_as_nvidia_numbers_it() {
    for (read, shown) in [
        ("32.0.16.2124", "621.24"),
        ("35.0.15.6094", "560.94"),
        ("30.0.15.1233", "512.33"),
        ("31.0.15.0599", "505.99"),
        ("561.09 (r560_88--11)", "561.09 (r560_88--11)"),
        ("32.0.16.212", "32.0.16.212"),
        ("1.2.3", "1.2.3"),
        ("", ""),
    ] {
        assert_eq!(shown_driver(read), shown, "{read:?}");
    }
}

/// CrossOver 27's Arm side: arm64 Wine, and DXMT's `aarch64-windows` with
/// its NVAPI as DXMT ships it.
fn arm_side(app: &Path) -> PathBuf {
    let arm64_wine = crate::crossover::testing::with_arm64_wine(app);
    let nvapi = CrossOverAt(app)
        .lib()
        .join("dxmt/aarch64-windows/nvapi64.dll");
    fs::create_dir_all(nvapi.parent().unwrap()).unwrap();
    fs::write(&nvapi, Dll::arm64x().bytes()).unwrap();
    arm64_wine
}

fn arm64_nvapi(app: &Path) -> PathBuf {
    CrossOverAt(app)
        .lib()
        .join("dxmt/aarch64-windows/nvapi64.dll")
}

/// The rows of `layer` and `backend`, each with the bottles it holds for.
fn arches(layers: &[LayerReport], layer: Layer, backend: Option<Backend>) -> Vec<Option<Arch>> {
    layers
        .iter()
        .filter(|r| r.layer == layer && r.backend == backend)
        .map(|r| r.arch)
        .collect()
}

#[test]
fn a_crossover_s_intel_and_arm_files_reading_alike_make_one_row_each_layer() {
    let c = CrossOver::new(1, true);
    arm_side(&c.app);
    let layers = c.see();
    assert_eq!(arches(&layers, Layer::WineDevices, None), [None]);
    assert_eq!(arches(&layers, Layer::Nvapi, DXMT), [None]);
    // Patched alike, they still read as one.
    c.put_all(current);
    let arm64_wine = c.lib().join("wine/aarch64-unix");
    put(
        &arm64_wine.join(WINEMAC),
        &crossover_sites(sites::winemac_arm64),
        current,
    );
    put(
        &arm64_wine.join(WIN32U),
        &crossover_sites(sites::win32u),
        current,
    );
    for nvapi in [c.nvapi(), arm64_nvapi(&c.app)] {
        let data = fs::read(&nvapi).unwrap();
        fs::write(&nvapi, nvapi::patch(&data, &CROSSOVER).unwrap()).unwrap();
    }
    let layers = c.see();
    assert_eq!(arches(&layers, Layer::WineDevices, None), [None]);
    assert_eq!(arches(&layers, Layer::Nvapi, DXMT), [None]);
    for (layer, backend) in [(Layer::WineDevices, None), (Layer::Nvapi, DXMT)] {
        assert_eq!(row(&layers, layer, backend).verdict, Verdict::Tells);
    }
}

#[test]
fn a_crossover_s_arm_files_telling_otherwise_get_rows_of_their_own() {
    let c = CrossOver::new(1, true);
    arm_side(&c.app);
    c.put_all(current);
    let data = fs::read(c.nvapi()).unwrap();
    fs::write(c.nvapi(), nvapi::patch(&data, &CROSSOVER).unwrap()).unwrap();
    let layers = c.see();
    let both = [Some(Arch::Intel), Some(Arch::Arm)];
    assert_eq!(arches(&layers, Layer::WineDevices, None), both);
    assert_eq!(arches(&layers, Layer::Nvapi, DXMT), both);
    let arm = |layer, backend| {
        layers
            .iter()
            .find(|r| r.layer == layer && r.backend == backend && r.arch == Some(Arch::Arm))
            .unwrap()
            .clone()
    };
    assert_eq!(
        arm(Layer::WineDevices, None).short_of_card.as_deref(),
        Some("Wine for Arm bottles reports the Apple GPU, not the RTX 5090.")
    );
    assert_eq!(
        arm(Layer::Nvapi, DXMT).short_of_card.as_deref(),
        Some("DXMT's NVAPI for Arm bottles reports RTX 4090, not the RTX 5090.")
    );
    assert_eq!(arm(Layer::Nvapi, DXMT).source, Some(arm64_nvapi(&c.app)));
}

#[test]
fn a_crossover_without_arm_wine_shows_no_arm_rows() {
    // DXMT's Arm build alone does not run Arm bottles.
    let c = CrossOver::new(1, true);
    fs::create_dir_all(arm64_nvapi(&c.app).parent().unwrap()).unwrap();
    fs::write(arm64_nvapi(&c.app), Dll::arm64x().bytes()).unwrap();
    let data = fs::read(c.nvapi()).unwrap();
    fs::write(c.nvapi(), nvapi::patch(&data, &CROSSOVER).unwrap()).unwrap();
    assert_eq!(arches(&c.see(), Layer::Nvapi, DXMT), [None]);
}

impl Bottle {
    /// The bottle made an Arm one, beside CrossOver 27's Arm side.
    fn arm(env: &str) -> Bottle {
        let b = Bottle::new(env, true);
        arm_side(&b.c.app);
        let conf = fs::read_to_string(b.conf()).unwrap();
        fs::write(
            b.conf(),
            format!("[Bottle]\n\"WineArch\" = \"arm64\"\n{conf}"),
        )
        .unwrap();
        b
    }
}

#[test]
fn an_arm_bottle_reads_the_arm_wine_and_dxmt_s_arm_nvapi() {
    let b = Bottle::arm(&format!("{DXMT_ENV}{NVEXT_ENV}"));
    let data = fs::read(arm64_nvapi(&b.c.app)).unwrap();
    fs::write(
        arm64_nvapi(&b.c.app),
        nvapi::patch(&data, &CROSSOVER).unwrap(),
    )
    .unwrap();
    let layers = b.see();
    let wine = row(&layers, Layer::WineDevices, None);
    assert_eq!(
        wine.source,
        Some(b.c.lib().join("wine/aarch64-unix").join(WINEMAC))
    );
    assert!(wine.mac_gpu);
    let nvapi = row(&layers, Layer::Nvapi, DXMT);
    assert_eq!(nvapi.source, Some(arm64_nvapi(&b.c.app)));
    assert_eq!(nvapi.card.as_deref(), Some("RTX 5090"));
    // A copy in the bottle is not the one games load.
    b.nvapi(Some(&data));
    assert_eq!(row(&b.see(), Layer::Nvapi, DXMT), nvapi);
    // The same bottle as an Intel one reads the x86_64 files.
    let intel = Bottle::new(&format!("{DXMT_ENV}{NVEXT_ENV}"), true);
    arm_side(&intel.c.app);
    let layers = intel.see();
    assert_eq!(
        row(&layers, Layer::WineDevices, None).source,
        Some(intel.c.unix(WINEMAC))
    );
    assert_eq!(
        row(&layers, Layer::Nvapi, DXMT).source,
        Some(intel.c.nvapi())
    );
}

/// GPTK's Arm DLLs in a made-up GPTK folder, unlike its x86_64 ones.
const GPTK_ARM_NVAPI: &[u8] = b"GPTK arm64 nvapi64 forwarder";
const GPTK_ARM_NVNGX: &[u8] = b"GPTK arm64 nvngx";

impl Bottle {
    /// An Arm D3DMetal bottle whose CrossOver's Arm Wine loads D3DMetal,
    /// as CrossOver 27.0.0.41428's does, its GPTK with Arm DLLs when
    /// `arm_files`.
    fn arm_d3dmetal(arm_files: bool) -> Bottle {
        let b = Bottle::arm(D3DMETAL_ENV);
        crate::testing::arm_wine(&b.c.app, true);
        if arm_files {
            let folder = b.c.lib().join("apple_gptk/wine/aarch64-windows");
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("nvapi64.dll"), GPTK_ARM_NVAPI).unwrap();
            fs::write(folder.join("nvngx.dll"), GPTK_ARM_NVNGX).unwrap();
        }
        b
    }
}

#[test]
fn an_arm_bottle_reads_d3dmetal_where_its_crossover_loads_it_there() {
    let b = Bottle::arm_d3dmetal(true);
    let layers = b.see();
    let runner = b.c.see();
    let dxgi = row(&layers, Layer::Dxgi, D3DMETAL);
    assert_eq!(dxgi.why_unknown, None);
    assert_eq!(dxgi.source, runner[1].source, "DXGI is D3DMetal's own");
    // Games load GPTK's own NVAPI, whichever DLL the bottle holds.
    let placeholder = row(&layers, Layer::Nvapi, D3DMETAL);
    assert_eq!(placeholder.why_unknown, None);
    for own in [GPTK_ARM_NVAPI, GPTK_NVAPI] {
        b.nvapi(Some(own));
        assert_eq!(row(&b.see(), Layer::Nvapi, D3DMETAL), placeholder);
    }
}

#[test]
fn an_arm_bottle_whose_crossover_s_gptk_has_no_arm_files_says_so() {
    let b = Bottle::arm_d3dmetal(false);
    let layers = b.see();
    for layer in [Layer::Dxgi, Layer::Nvapi] {
        assert_eq!(
            row(&layers, layer, D3DMETAL),
            LayerReport::unknown(layer, D3DMETAL, None, NO_D3DMETAL_ARM_FILES)
        );
    }
}

/// Its CrossOver's Arm Wine names no GPTK, as 27.0.0.41303's does not.
#[test]
fn an_arm_bottle_on_d3dmetal_says_d3dmetal_does_not_run_there() {
    let b = Bottle::arm(D3DMETAL_ENV);
    let layers = b.see();
    for layer in [Layer::Dxgi, Layer::Nvapi] {
        assert_eq!(
            row(&layers, layer, D3DMETAL),
            LayerReport::unknown(layer, D3DMETAL, None, NO_D3DMETAL_ARM)
        );
    }
}

#[test]
fn an_arm_bottle_whose_crossover_s_dxmt_has_no_arm_files_says_so() {
    let b = Bottle::arm(&format!("{DXMT_ENV}{NVEXT_ENV}"));
    fs::remove_dir_all(arm64_nvapi(&b.c.app).parent().unwrap()).unwrap();
    assert_eq!(
        row(&b.see(), Layer::Nvapi, DXMT),
        LayerReport::unknown(Layer::Nvapi, DXMT, None, NO_DXMT_ARM)
    );
}

/// CrossOver offers DXVK to Arm bottles too, its x86_64 DLLs emulated:
/// such a bottle runs, read as any DXVK bottle, its Wine from the Arm side.
#[test]
fn an_arm_bottle_on_dxvk_runs_as_any_dxvk_bottle() {
    let b = Bottle::arm("\"CX_GRAPHICS_BACKEND\" = \"dxvk\"\n");
    let layers = b.see();
    assert_eq!(
        row(&layers, Layer::WineDevices, None).source,
        Some(b.c.lib().join("wine/aarch64-unix").join(WINEMAC))
    );
    let dxvk = Some(Backend::Other("dxvk".into()));
    for layer in [Layer::Dxgi, Layer::Nvapi] {
        let why = row(&layers, layer, dxvk.clone()).why_unknown.unwrap();
        assert!(why.starts_with("This bottle runs games with DXVK"), "{why}");
        assert_ne!(why, NO_D3DMETAL_ARM);
    }
}

#[test]
fn an_arm_bottle_shared_by_two_crossovers_reads_each_one_s_own_arm_side() {
    let b = Bottle::arm(&format!("{DXMT_ENV}{NVEXT_ENV}"));
    // A CrossOver beside it that runs no Arm bottles: no arm64 Wine, and
    // DXMT without Arm files.
    let intel_only = b.c.dir.path().join("CrossOver 26.app");
    super::testing::crossover(&intel_only, 1, true);
    for _ in 0..2 {
        let arm = b.see();
        assert_eq!(
            row(&arm, Layer::WineDevices, None).source,
            Some(b.c.lib().join("wine/aarch64-unix").join(WINEMAC))
        );
        assert_eq!(
            row(&arm, Layer::Nvapi, DXMT).source,
            Some(arm64_nvapi(&b.c.app))
        );
        let intel = b.see_under(&intel_only);
        assert_eq!(
            row(&intel, Layer::WineDevices, None).why_unknown.as_deref(),
            Some(NO_WINE)
        );
        assert_eq!(
            row(&intel, Layer::Nvapi, DXMT),
            LayerReport::unknown(Layer::Nvapi, DXMT, None, NO_DXMT_ARM)
        );
    }
}
