//! What games see, on made-up CrossOver bundles and Yaagl folders whose
//! binaries hold each known form at their sites.

use super::*;
use crate::Engine;
use crate::crossover::testing::crossover_bundle;
use crate::dxmt::nvapi::tests::pe::Dll;
use crate::error::Error;
use crate::macho::testing::{TEXT_OFFSET, image};
use crate::patch::Locator;
use crate::patch::testing::VENDOR;
use crate::sites::testing::{win32u_data, yaagl_winemac_text};
use tempfile::TempDir;

const CROSSOVER: GpuIdentity = GpuIdentity::CROSSOVER;
const YAAGL: GpuIdentity = GpuIdentity::YAAGL;
const USER_REG: &str = "WINE REGISTRY Version 2\n\n[Environment] 1781836210\n#time=1dcff938ce09c34\n\"TEMP\"=\"C:\\\\Temp\"\n";
const NVEXT: &str = "\"DXMT_ENABLE_NVEXT\"=\"1\"\n";

/// What a site is made to hold, given the bytes there now.
type Form = fn(&Site, &[u8]) -> Vec<u8>;

fn current(site: &Site, _: &[u8]) -> Vec<u8> {
    site.current.clone()
}

/// The first other form, or the bytes there where it left the site alone.
fn first_other(site: &Site, now: &[u8]) -> Vec<u8> {
    site.earlier[0].clone().unwrap_or_else(|| now.to_vec())
}

/// The last other form, or the bytes there where it left the site alone.
fn last_other(site: &Site, now: &[u8]) -> Vec<u8> {
    site.earlier
        .last()
        .cloned()
        .flatten()
        .unwrap_or_else(|| now.to_vec())
}

/// `path` with each site of `sites` holding what `form` gives it.
fn put(path: &Path, sites: &[Site], form: Form) {
    put_some(path, sites, form, usize::MAX);
}

/// As [`put`], for the first `count` sites only.
fn put_some(path: &Path, sites: &[Site], form: Form, count: usize) {
    let mut data = fs::read(path).unwrap();
    let ranges = Inspection::of(data.clone(), sites).site_ranges();
    assert_eq!(ranges.len(), sites.len(), "every site is found");
    for (range, site) in ranges.into_iter().zip(sites).take(count) {
        let bytes = form(site, &data[range.clone()]);
        data[range].copy_from_slice(&bytes);
    }
    fs::write(path, data).unwrap();
}

/// D3DMetal's original bytes at the addresses its sites have.
fn d3dmetal_original() -> Vec<u8> {
    let sites = sites::d3dmetal(&CROSSOVER, &[]).unwrap();
    let at = |site: &Site| match site.locator {
        Locator::Address(address) => address as usize - TEXT_OFFSET,
        _ => panic!("D3DMetal's sites are at addresses"),
    };
    let end = sites
        .iter()
        .map(|s| at(s) + s.original.len())
        .max()
        .unwrap();
    let mut text = vec![0u8; end];
    for site in &sites {
        text[at(site)..at(site) + site.original.len()].copy_from_slice(&site.original.filled(0));
    }
    image(&text, VENDOR)
}

/// A CrossOver binary's sites with the other forms games_see accepts:
/// Yaagl's identity first where it fits, then the earlier ones.
fn crossover_sites(sites_for: SitesFor) -> Vec<Site> {
    sites_for(
        &CROSSOVER,
        &other_forms(sites_for, &CROSSOVER, CROSSOVER_EARLIER),
    )
    .unwrap()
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
        let dir = TempDir::new().unwrap();
        let app = dir.path().join("CrossOver.app");
        crossover_bundle(&app, true);
        let setup = CrossOver {
            engine: Engine::new(Paths::under_home(&dir.path().join("home"))),
            dir,
            app,
        };
        for folder in ["apple_gptk", "apple_gptk3"].into_iter().take(gptk) {
            let binary = setup.d3dmetal(folder);
            fs::create_dir_all(binary.parent().unwrap()).unwrap();
            fs::write(binary, d3dmetal_original()).unwrap();
        }
        if dxmt {
            fs::create_dir_all(setup.nvapi().parent().unwrap()).unwrap();
            fs::write(setup.nvapi(), Dll::shipped().bytes()).unwrap();
        }
        setup
    }

    fn lib(&self) -> PathBuf {
        self.app.join("Contents/SharedSupport/CrossOver/lib")
    }

    fn unix(&self, name: &str) -> PathBuf {
        self.lib().join("wine/x86_64-unix").join(name)
    }

    fn d3dmetal(&self, folder: &str) -> PathBuf {
        self.lib()
            .join(folder)
            .join("external/D3DMetal.framework/Versions/A/D3DMetal")
    }

    fn nvapi(&self) -> PathBuf {
        self.lib().join("dxmt/x86_64-windows/nvapi64.dll")
    }

    fn see(&self) -> Vec<LayerReport> {
        self.engine.games_see(&self.app).unwrap().layers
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
    assert_eq!(
        layers[0],
        LayerReport::unknown(
            Layer::WineDevices,
            None,
            Some(c.unix(WINEMAC)),
            WINE_NAMES_MAC
        )
    );
    let d3dmetal = Some(c.d3dmetal("apple_gptk"));
    assert_eq!(
        layers[1],
        LayerReport {
            vendor_id: Some(NVIDIA_VENDOR_ID),
            device_id: Some(0x2684),
            driver: Some("32.0.16.1656".into()),
            ..LayerReport::unknown(
                Layer::Dxgi,
                D3DMETAL,
                d3dmetal.clone(),
                D3DMETAL_NAME_FROM_BOTTLE
            )
        }
    );
    assert_eq!(
        layers[2],
        LayerReport::unknown(Layer::Dxgi, DXMT, None, DXMT_PER_BOTTLE)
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
        }
    );
}

#[test]
fn a_patched_crossover_tells_its_rtx_5090_in_every_layer() {
    let c = CrossOver::new(1, true);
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
    let dxgi = row(&layers, Layer::Dxgi, D3DMETAL);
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
    let c = CrossOver::new(1, false);
    c.put_all(last_other);
    let layers = c.see();
    let wine = row(&layers, Layer::WineDevices, None);
    assert_eq!(wine.card.as_deref(), Some("NVIDIA GeForce RTX 5090"));
    assert_eq!(wine.driver.as_deref(), Some("32.0.16.2124"));
    let dxgi = row(&layers, Layer::Dxgi, D3DMETAL);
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
            LayerReport::unknown(
                layer,
                D3DMETAL,
                Some(c.d3dmetal("apple_gptk")),
                "D3DMetal is partly patched."
            )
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
fn each_gptk_folder_has_its_own_d3dmetal_rows() {
    let c = CrossOver::new(2, true);
    put(
        &c.d3dmetal("apple_gptk3"),
        &crossover_sites(sites::d3dmetal),
        current,
    );
    let layers = c.see();
    let d3dmetal: Vec<(Layer, Option<PathBuf>, Option<String>)> = layers
        .iter()
        .filter(|r| r.backend == D3DMETAL)
        .map(|r| (r.layer, r.source.clone(), r.driver.clone()))
        .collect();
    let (first, second) = (c.d3dmetal("apple_gptk"), c.d3dmetal("apple_gptk3"));
    let driver = |text: &str| Some(text.to_owned());
    assert_eq!(
        d3dmetal,
        vec![
            (Layer::Dxgi, Some(first.clone()), driver("32.0.16.1656")),
            (Layer::Dxgi, Some(second.clone()), driver("32.0.19.9999")),
            (Layer::Nvapi, Some(first), driver("576.02 (r616_41)")),
            (Layer::Nvapi, Some(second), driver("999.99 (r999_99)")),
        ]
    );
    assert_eq!(layers.len(), 7);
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
fn a_partly_patched_nvapi_tells_no_card() {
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
    assert_eq!(nvapi.card, None);
    assert_eq!(
        nvapi.why_unknown.as_deref(),
        Some("nvapi64.dll: it is partly patched.")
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
    let err = c.engine.games_see(c.dir.path()).unwrap_err();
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
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("support/Yaagl OS");
        let setup = Yaagl {
            engine: Engine::new(Paths::under_home(&dir.path().join("home"))),
            data,
            _dir: dir,
        };
        fs::create_dir_all(setup.unix(WINEMAC).parent().unwrap()).unwrap();
        fs::write(
            setup.unix(WINEMAC),
            image(&yaagl_winemac_text(0x5A), VENDOR),
        )
        .unwrap();
        fs::write(setup.unix(WIN32U), image(&win32u_data(), VENDOR)).unwrap();
        fs::create_dir_all(setup.data.join("wineprefix")).unwrap();
        setup.user_reg(false);
        fs::create_dir_all(setup.nvapi().parent().unwrap()).unwrap();
        fs::write(setup.nvapi(), Dll::shipped().bytes()).unwrap();
        setup
    }

    fn unix(&self, name: &str) -> PathBuf {
        self.data.join("wine/lib/wine/x86_64-unix").join(name)
    }

    fn nvapi(&self) -> PathBuf {
        self.data.join("dxmt/nvapi64.dll")
    }

    fn conf(&self) -> PathBuf {
        self.data.join("dxmt.conf")
    }

    fn user_reg(&self, nvext: bool) {
        let text = if nvext {
            format!("{USER_REG}{NVEXT}")
        } else {
            USER_REG.to_owned()
        };
        fs::write(self.data.join("wineprefix/user.reg"), text).unwrap();
    }

    fn see(&self) -> Vec<LayerReport> {
        self.engine.games_see(&self.data).unwrap().layers
    }
}

#[test]
fn an_original_yaagl_tells_the_mac_s_own_gpu() {
    let y = Yaagl::new();
    assert_eq!(
        y.see(),
        vec![
            LayerReport::unknown(
                Layer::WineDevices,
                None,
                Some(y.unix(WINEMAC)),
                WINE_NAMES_MAC
            ),
            LayerReport {
                vendor_id: Some(APPLE_VENDOR_ID),
                device_id: Some(DXMT_DEFAULT_DEVICE_ID),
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
