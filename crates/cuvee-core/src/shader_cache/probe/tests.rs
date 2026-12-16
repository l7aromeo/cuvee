use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::testing::tempdir;

/// A stand-in for the check program doing `does`, asked for `arch`.
fn answers(does: &str, arch: Arch) -> Limit {
    let dir = tempdir();
    let program = dir.path().join("cuvee-metal-check");
    std::fs::write(&program, format!("#!/bin/sh\n{does}\n")).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    ThisMac {
        program: Some(program),
    }
    .limit(arch)
}

#[test]
fn the_check_programs_answer_is_read_from_how_it_ends() {
    assert_eq!(answers("exit 0", Arch::Arm), Limit::Found);
    assert_eq!(
        answers("echo 'two calls look alike'; exit 1", Arch::Arm),
        Limit::NotFound("two calls look alike".into())
    );
    // Neither is an answer: `arch` itself ends with 1 and prints nothing
    // there when the code cannot run.
    for does in ["exit 1", "echo why; exit 2", "kill -9 $$"] {
        assert_eq!(
            answers(does, Arch::Arm),
            Limit::NotChecked(
                "the program that looks for the shader limit did not run as Arm code".into()
            ),
            "{does}"
        );
    }
    assert_eq!(
        answers("exit 2", Arch::Intel),
        Limit::NotChecked(
            "the program that looks for the shader limit did not run as Intel code".into()
        )
    );
}

#[test]
fn an_app_without_the_check_program_cannot_tell() {
    let gone = ThisMac {
        program: Some(tempdir().path().join("cuvee-metal-check")),
    };
    for mac in [ThisMac::default(), gone] {
        assert_eq!(mac.limit(Arch::Intel), Limit::NotChecked(NO_PROGRAM.into()));
    }
}

#[test]
fn the_free_space_is_the_volumes_and_none_where_it_cannot_be_read() {
    let free = ThisMac::default().free_bytes().unwrap();
    // More than a megabyte, and less than any Mac holds.
    assert!((1 << 20..1 << 60).contains(&free), "{free}");
    assert_eq!(super::free(Path::new("/nowhere/at/all")), None);
}

#[test]
fn each_kind_is_asked_for_once_a_read_and_only_when_needed() {
    #[derive(Default)]
    struct Counts([AtomicUsize; 2]);
    impl Probe for Counts {
        fn limit(&self, arch: Arch) -> Limit {
            self.0[usize::from(arch == Arch::Arm)].fetch_add(1, Ordering::SeqCst);
            match arch {
                Arch::Intel => Limit::Found,
                Arch::Arm => Limit::NotFound("no".into()),
            }
        }
        fn free_bytes(&self) -> Option<u64> {
            None
        }
    }
    let counts = Counts::default();
    let limits = Limits::new(&counts);
    let asked = || counts.0.each_ref().map(|n| n.load(Ordering::SeqCst));
    assert_eq!(asked(), [0, 0]);
    for _ in 0..2 {
        assert_eq!(limits.of(Arch::Intel), Limit::Found);
    }
    assert_eq!(asked(), [1, 0]);
    assert_eq!(limits.of(Arch::Arm), Limit::NotFound("no".into()));
    assert_eq!(asked(), [1, 1]);
}
