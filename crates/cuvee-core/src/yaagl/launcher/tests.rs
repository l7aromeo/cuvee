//! Reading the render backend from made-up launcher scripts.

use super::*;
use crate::testing::tempdir;
use tempfile::TempDir;

const TAG: &str = "11.8-dxmt-signed-experimental";
/// The shape of the launcher's Wine build list, with the first entry's
/// display name holding an unmatched brace to show strings are skipped.
const SCRIPT: &str = concat!(
    "\0\0{\"files\":{}}var Rd=[",
    "{id:\"11.0-1-crossover\",displayName:\"Wine 11.0 }\",remoteUrl:\"u\",attributes:{renderBackend:\"d3dmetal\",winePath:\"wine\"}},",
    "{id:\"11.8-dxmt-signed-experimental\",displayName:\"Wine 11.8 DXMT\",remoteUrl:\"u\",attributes:{renderBackend:\"dxmt\",winePath:\"wine\"}},",
    "{id:\"9.9\",displayName:\"Wine 9.9\",attributes:{winePath:\"wine\"}},",
    "{id:mo,displayName:\"Wine D3DMetal\",attributes:{renderBackend:\"d3dmetal\"}}",
    "];n.attributes.renderBackend==\"dxmt\"?{}:{}",
);

struct Launchers {
    _dir: TempDir,
    apps: Vec<PathBuf>,
}

impl Launchers {
    fn new(scripts: &[Option<&str>]) -> Launchers {
        let dir = tempdir();
        let apps = scripts
            .iter()
            .enumerate()
            .map(|(i, script)| {
                let app = dir.path().join(format!("{i}/Yaagl OS.app"));
                if let Some(script) = script {
                    let file = app.join(RESOURCES);
                    fs::create_dir_all(file.parent().unwrap()).unwrap();
                    fs::write(file, script).unwrap();
                }
                app
            })
            .collect();
        Launchers { _dir: dir, apps }
    }

    fn backend(&self, tag: &str) -> Option<Backend> {
        render_backend(&self.apps, tag)
    }
}

#[test]
fn the_backend_comes_from_the_entry_of_the_stored_wine_build() {
    let l = Launchers::new(&[Some(SCRIPT)]);
    assert_eq!(l.backend(TAG), Some(Backend::Dxmt));
    assert_eq!(l.backend("11.0-1-crossover"), Some(Backend::D3DMetal));
}

#[test]
fn an_id_that_only_starts_the_same_is_another_build() {
    let l = Launchers::new(&[Some(SCRIPT)]);
    assert_eq!(l.backend("11.8"), None);
}

#[test]
fn no_answer_without_a_plain_backend_or_a_literal_id() {
    let l = Launchers::new(&[Some(SCRIPT)]);
    assert_eq!(l.backend("9.9"), None, "entry names no backend");
    assert_eq!(l.backend("mo"), None, "id is a variable");
    let computed = SCRIPT.replace(
        "renderBackend:\"dxmt\",winePath",
        "renderBackend:\"dx\"+\"mt\",winePath",
    );
    let l = Launchers::new(&[Some(&computed)]);
    assert_eq!(l.backend(TAG), None, "backend is computed");
}

#[test]
fn an_entry_that_does_not_close_gives_no_answer() {
    let cut = &SCRIPT[..SCRIPT.find("winePath:\"wine\"}},{id:\"9.9").unwrap()];
    let l = Launchers::new(&[Some(cut)]);
    assert_eq!(l.backend(TAG), None);
}

#[test]
fn entries_or_launchers_that_disagree_give_no_answer() {
    let twice = format!("{SCRIPT}{{id:\"{TAG}\",attributes:{{renderBackend:\"d3dmetal\"}}}}");
    assert_eq!(Launchers::new(&[Some(&twice)]).backend(TAG), None);
    let other = SCRIPT.replace(
        "renderBackend:\"dxmt\",winePath",
        "renderBackend:\"d3dmetal\",winePath",
    );
    let l = Launchers::new(&[Some(SCRIPT), Some(&other)]);
    assert_eq!(l.backend(TAG), None);
    let computed = SCRIPT.replace(
        "renderBackend:\"dxmt\",winePath",
        "renderBackend:\"dx\"+\"mt\",winePath",
    );
    let l = Launchers::new(&[Some(SCRIPT), Some(&computed)]);
    assert_eq!(l.backend(TAG), None, "one launcher cannot be read");
}

#[test]
fn launchers_that_agree_or_are_absent_do_not_change_the_answer() {
    let l = Launchers::new(&[None, Some(SCRIPT), Some(SCRIPT)]);
    assert_eq!(l.backend(TAG), Some(Backend::Dxmt));
    assert_eq!(Launchers::new(&[None]).backend(TAG), None);
    assert_eq!(Launchers::new(&[]).backend(TAG), None);
}

#[test]
fn other_backend_names_are_kept() {
    let other = SCRIPT.replace(
        "renderBackend:\"dxmt\",winePath",
        "renderBackend:\"wined3d\",winePath",
    );
    let l = Launchers::new(&[Some(&other)]);
    assert_eq!(l.backend(TAG), Some(Backend::Other("wined3d".into())));
}

#[test]
fn a_backend_name_may_hold_dashes_and_underscores() {
    assert_eq!(plain_string(b"d3d-metal\","), Some(&b"d3d-metal"[..]));
    assert_eq!(plain_string(b"dx_mt\"}"), Some(&b"dx_mt"[..]));
}

#[test]
fn a_string_that_is_not_a_name_is_no_backend() {
    assert_eq!(plain_string(b"dx mt\","), None);
    assert_eq!(plain_string(b"\","), None);
}

#[test]
fn a_string_ends_only_at_its_own_closing_quote() {
    assert_eq!(object_at(b"{a:\"x}y\"}rest"), Some(&b"{a:\"x}y\"}"[..]));
}
