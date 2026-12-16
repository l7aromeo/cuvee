use super::testing::declare;
use super::*;
use crate::testing::tempdir;

#[test]
fn a_disk_that_declares_nothing_has_the_limit_and_plenty_of_space() {
    let dir = tempdir();
    let declared = Declared::of_sample_disk(dir.path()).unwrap();
    assert_eq!(declared, Declared::default());
    assert_eq!(declared.limit(Arch::Intel), Limit::Found);
    assert_eq!(declared.free_bytes(), Some(500_000_000_000));
}

#[test]
fn what_is_declared_is_what_the_disk_says() {
    let dir = tempdir();
    let declared = Declared {
        intel: Limit::NotFound("gone".into()),
        arm: Limit::NotChecked("not run".into()),
        free_bytes: 8,
    };
    declare(dir.path(), &declared);
    let read = Declared::of_sample_disk(dir.path()).unwrap();
    assert_eq!(read, declared);
    assert_eq!(read.limit(Arch::Intel), declared.intel);
    assert_eq!(read.limit(Arch::Arm), declared.arm);
}

#[test]
fn a_declaration_that_says_something_else_is_refused_with_why() {
    for (json, why) in [
        ("{", "the declaration is not JSON"),
        ("[]", "the declaration is not an object"),
        (r#"{"riscv": {}}"#, "riscv is no key of it"),
        (r#"{"freeBytes": "8"}"#, "freeBytes is not a number"),
        (
            r#"{"arm": {"gone": "x"}}"#,
            "a limit is neither notFound nor notChecked",
        ),
    ] {
        let dir = tempdir();
        std::fs::write(dir.path().join(SHADER_CACHE_FILE), json).unwrap();
        let error = Declared::of_sample_disk(dir.path()).unwrap_err();
        assert!(
            matches!(&error, Error::NotSampleDisk { why: said, .. } if *said == format!("{SHADER_CACHE_FILE}: {why}")),
            "{json}: {error:?}"
        );
    }
}

#[test]
fn a_declaration_that_cannot_be_read_is_an_error() {
    let dir = tempdir();
    std::fs::create_dir(dir.path().join(SHADER_CACHE_FILE)).unwrap();
    assert!(matches!(
        Declared::of_sample_disk(dir.path()),
        Err(Error::Io { .. })
    ));
}
