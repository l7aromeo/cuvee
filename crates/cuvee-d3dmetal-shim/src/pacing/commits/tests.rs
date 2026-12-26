use std::panic::{AssertUnwindSafe, catch_unwind};

use objc2::ClassType;
use objc2_foundation::NSString;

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

/// A stand-in for a command buffer's address; never dereferenced.
fn buffer(n: usize) -> *const AnyObject {
    std::ptr::without_provenance(n)
}

#[test]
fn a_watched_buffer_is_told_at_its_commit_once() {
    assert!(!committed_watched(&[buffer(0x10)]), "nothing watched yet");
    watch(buffer(0x10));
    assert!(!committed_watched(&[buffer(0x20)]));
    assert!(WATCHING.load(Ordering::Acquire));
    assert!(committed_watched(&[buffer(0x20), buffer(0x10)]));
    assert!(!WATCHING.load(Ordering::Acquire), "no buffer left");
    assert!(!committed_watched(&[buffer(0x10)]), "watched no more");
}

#[test]
fn a_buffer_watched_twice_is_kept_once() {
    watch(buffer(0x10));
    watch(buffer(0x10));
    assert_eq!(watched().lock().len(), 1);
}

#[test]
fn past_the_most_the_oldest_watched_buffer_goes() {
    for n in 1..=MOST_WATCHED + 1 {
        watch(buffer(n * 0x10));
    }
    assert_eq!(watched().lock().len(), MOST_WATCHED);
    assert!(!committed_watched(&[buffer(0x10)]), "the oldest went");
    assert!(committed_watched(&[buffer(0x20)]));
    assert!(committed_watched(&[buffer((MOST_WATCHED + 1) * 0x10)]));
}

/// An error of `code` in a made-up domain.
fn error(code: isize) -> Retained<NSError> {
    let domain = NSString::from_str("CuveeTestDomain");
    // SAFETY: NSError's class method takes a domain, a code and an optional
    // dictionary, and returns an autoreleased error, retained here.
    unsafe {
        msg_send![
            NSError::class(),
            errorWithDomain: &*domain,
            code: code,
            userInfo: std::ptr::null::<AnyObject>()
        ]
    }
}

#[test]
fn a_failed_commit_of_generated_frames_says_its_error() {
    let said = failure(Some(error(5))).unwrap_or_default();
    assert!(
        said.starts_with("pacing: a frame with generated frames failed on the GPU: "),
        "{said}"
    );
    assert!(said.contains("CuveeTestDomain 5"), "{said}");
}

#[test]
fn a_commit_that_did_not_fail_says_nothing() {
    assert_eq!(failure(None), None);
}

#[test]
fn a_commit_gets_feedback_for_reflex_or_for_generated_frames() {
    assert!(needs_feedback(true, false), "GPU times for Reflex");
    assert!(
        needs_feedback(false, true),
        "the error watch, without Reflex"
    );
    assert!(needs_feedback(true, true));
    assert!(!needs_feedback(false, false), "no handler otherwise");
}
