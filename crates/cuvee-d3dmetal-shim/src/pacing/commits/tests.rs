use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;

fn owned() -> bool {
    OWN.with(Cell::get)
}

#[test]
fn own_marks_its_commits_and_lets_go_after() {
    assert!(own(owned));
    assert!(!owned());
}

#[test]
fn an_inner_own_leaves_the_outer_one_marked() {
    let outer = own(|| {
        own(|| ());
        owned()
    });
    assert!(outer);
    assert!(!owned());
}

#[test]
fn own_lets_go_when_its_work_unwinds() {
    let unwound = catch_unwind(AssertUnwindSafe(|| own(|| panic!("work failed"))));
    assert!(unwound.is_err());
    assert!(!owned());
}
