use super::*;
use crate::macho::testing::{calling, universal};
use crate::macho::{CPU_TYPE_ARM64, CPU_TYPE_X86_64};
use crate::testing::tempdir;

/// D3DMetal's folder for Metal's cache, as its strings give it.
const FORMAT: &str = "%s/d3dm/%s/shaders.cache/";

/// A D3DMetal whose Intel and Arm code hold these strings each.
fn d3dmetal(intel: &[&str], arm: &[&str]) -> Vec<u8> {
    universal(&[
        calling(CPU_TYPE_X86_64, intel, &["_free"]),
        calling(CPU_TYPE_ARM64, arm, &["_free"]),
    ])
}

/// GPTK folders in a temporary folder, each with the D3DMetal given, or
/// none.
fn gptk(d3dmetals: &[Option<Vec<u8>>]) -> (tempfile::TempDir, Vec<GptkDir>) {
    let root = tempdir();
    let dirs = d3dmetals
        .iter()
        .enumerate()
        .map(|(i, data)| {
            let dir = root.path().join(format!("apple_gptk{i}"));
            fs::create_dir_all(&dir).unwrap();
            if let Some(data) = data {
                let path = dir.join(D3DMETAL);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, data).unwrap();
            }
            GptkDir {
                dir,
                d3dmetal_version: None,
            }
        })
        .collect();
    (root, dirs)
}

#[test]
fn d3dmetal_s_format_is_read_from_its_strings() {
    let (_root, dirs) = gptk(&[Some(d3dmetal(&["other", FORMAT], &[FORMAT, "x"]))]);
    assert_eq!(of(&dirs).as_deref(), Some(FORMAT));
}

#[test]
fn every_d3dmetal_giving_the_same_format_gives_it_and_a_folder_without_one_is_passed_over() {
    let one = d3dmetal(&[FORMAT], &[FORMAT]);
    let (_root, dirs) = gptk(&[Some(one.clone()), None, Some(one)]);
    assert_eq!(of(&dirs).as_deref(), Some(FORMAT));
}

#[test]
fn no_d3dmetal_gives_no_folder() {
    for d3dmetals in [&[][..], &[None, None]] {
        let (_root, dirs) = gptk(d3dmetals);
        assert_eq!(of(&dirs), None, "{}", dirs.len());
    }
}

#[test]
fn a_processor_s_code_without_the_format_gives_no_folder() {
    let (_root, dirs) = gptk(&[Some(d3dmetal(&[FORMAT], &["other"]))]);
    assert_eq!(of(&dirs), None);
}

#[test]
fn two_formats_in_one_processor_s_code_give_no_folder() {
    let other = "%s/d3dm2/%s/shaders.cache/";
    let (_root, dirs) = gptk(&[Some(d3dmetal(&[FORMAT, other], &[FORMAT]))]);
    assert_eq!(of(&dirs), None);
}

#[test]
fn d3dmetals_giving_different_formats_give_no_folder() {
    let other = "%s/d3dm2/%s/shaders.cache/";
    let (_root, dirs) = gptk(&[
        Some(d3dmetal(&[FORMAT], &[FORMAT])),
        Some(d3dmetal(&[other], &[other])),
    ]);
    assert_eq!(of(&dirs), None);
    let (_root, dirs) = gptk(&[Some(d3dmetal(&[FORMAT], &[other]))]);
    assert_eq!(of(&dirs), None);
}

#[test]
fn a_d3dmetal_that_cannot_be_read_as_one_gives_no_folder() {
    let (_root, dirs) = gptk(&[
        Some(d3dmetal(&[FORMAT], &[FORMAT])),
        Some(b"not a Mach-O file".to_vec()),
    ]);
    assert_eq!(of(&dirs), None);
    // A folder where the file should be cannot be read either, and is not
    // passed over as a GPTK folder without D3DMetal.
    let one = d3dmetal(&[FORMAT], &[FORMAT]);
    let (_root, dirs) = gptk(&[Some(one.clone()), Some(one)]);
    let path = dirs[1].dir.join(D3DMETAL);
    fs::remove_file(&path).unwrap();
    fs::create_dir_all(&path).unwrap();
    assert_eq!(of(&dirs), None);
}
