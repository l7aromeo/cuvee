use super::testing::{asking, both, opening, write};
use super::*;
use crate::macho::testing::{calling, universal};
use crate::macho::{CPU_TYPE_ARM64, CPU_TYPE_X86_64};
use crate::testing::tempdir;

/// What is said of a GPTK folder with these two files, for Intel bottles and
/// for Arm ones.
fn each(shared: &[u8], d3dmetal: &[u8]) -> [D3dMetal; 2] {
    let dir = tempdir();
    write(dir.path(), shared, d3dmetal);
    Arch::ALL.map(|arch| look(dir.path(), arch))
}

/// The same, for files that hold alike code for both.
fn of(shared: &[u8], d3dmetal: &[u8]) -> D3dMetal {
    let [intel, arm] = each(shared, d3dmetal);
    if let (D3dMetal::Unknown { reason, .. }, D3dMetal::Unknown { reason: other, .. }) =
        (&intel, &arm)
    {
        assert_eq!(reason.replace("x86_64", "arm64"), *other);
    } else {
        assert_eq!(intel, arm);
    }
    intel
}

fn unknown_file(file: &str, reason: &str) -> D3dMetal {
    D3dMetal::Unknown {
        file: file.into(),
        reason: reason.into(),
    }
}

#[test]
fn files_that_each_ask_through_one_pointer_open_the_library() {
    let dir = tempdir();
    opening(dir.path());
    for arch in Arch::ALL {
        assert_eq!(look(dir.path(), arch), D3dMetal::Opens);
    }
}

#[test]
fn a_folder_without_either_file_has_no_d3dmetal() {
    for file in [SHARED, D3DMETAL] {
        let dir = tempdir();
        opening(dir.path());
        std::fs::remove_file(dir.path().join(file)).unwrap();
        assert_eq!(look(dir.path(), Arch::Intel), D3dMetal::Missing, "{file}");
    }
}

#[test]
fn a_libd3dshared_without_its_variable_is_too_old() {
    // GPTK 3's has no pointer to getenv either, and a name that only starts
    // the same is another.
    for shared in [
        both(&["D3DMETAL_FRAMEWORK_PATHS"], &["_free"]),
        asking("OTHER"),
    ] {
        assert_eq!(of(&shared, &asking(OVERLAP)), D3dMetal::TooOld);
    }
}

#[test]
fn a_pointer_count_other_than_one_is_not_known() {
    for (pointers, count) in [(&["_free"][..], 0), (&[GETENV, GETENV], 2)] {
        let reason = format!("its x86_64 code has {count} pointers to getenv, not one");
        assert_eq!(
            of(&both(&[OPENED], pointers), &asking(OVERLAP)),
            unknown_file("libd3dshared.dylib", &reason)
        );
        assert_eq!(
            of(&asking(OPENED), &both(&[OVERLAP], pointers)),
            unknown_file("D3DMetal", &reason)
        );
    }
}

#[test]
fn each_kind_of_bottle_is_judged_by_its_own_processors_code() {
    let intel = calling(CPU_TYPE_X86_64, &[OPENED], &[GETENV]);
    let arm = |strings: &[&str], pointers: &[&str]| calling(CPU_TYPE_ARM64, strings, pointers);
    let shared = |reason| unknown_file("libd3dshared.dylib", reason);
    for (file, expected) in [
        (
            intel.clone(),
            [D3dMetal::Opens, shared("it has no arm64 code")],
        ),
        (
            arm(&[OPENED], &[GETENV]),
            [shared("it has no x86_64 code"), D3dMetal::Opens],
        ),
        (
            universal(&[intel.clone(), arm(&[], &[GETENV])]),
            [
                D3dMetal::Opens,
                shared("its arm64 code does not know D3DMETAL_FRAMEWORK_PATH"),
            ],
        ),
        (
            universal(&[intel, arm(&[OPENED], &[])]),
            [
                D3dMetal::Opens,
                shared("its arm64 code has 0 pointers to getenv, not one"),
            ],
        ),
    ] {
        assert_eq!(each(&file, &asking(OVERLAP)), expected);
    }
}

#[test]
fn a_d3dmetal_without_its_variable_is_too_old_beside_one_that_has_its_own() {
    assert_eq!(of(&asking(OPENED), &asking("OTHER")), D3dMetal::TooOld);
    // Both of GPTK 4.0 beta 3's hold x86_64 code alone.
    let intel = |string| calling(CPU_TYPE_X86_64, &[string], &[GETENV]);
    assert_eq!(of(&intel(OPENED), &intel("OTHER")), D3dMetal::TooOld);
}

#[test]
fn a_d3dmetal_whose_variable_one_processors_code_lacks_is_not_known() {
    let d3dmetal = universal(&[
        calling(CPU_TYPE_X86_64, &[OVERLAP], &[GETENV]),
        calling(CPU_TYPE_ARM64, &[], &[GETENV]),
    ]);
    assert_eq!(
        each(&asking(OPENED), &d3dmetal),
        [
            D3dMetal::Opens,
            unknown_file(
                "D3DMetal",
                "its arm64 code does not know MPL_ALLOW_ENCODERS_OVERLAP"
            ),
        ]
    );
}

#[test]
fn files_that_cannot_be_read_as_programs_are_not_known() {
    let D3dMetal::Unknown { file, .. } = of(b"not a program", &asking(OVERLAP)) else {
        panic!("libd3dshared.dylib was accepted");
    };
    assert_eq!(file, "libd3dshared.dylib");
    let D3dMetal::Unknown { file, .. } = of(&asking(OPENED), b"not a program") else {
        panic!("D3DMetal was accepted");
    };
    assert_eq!(file, "D3DMetal");
}
