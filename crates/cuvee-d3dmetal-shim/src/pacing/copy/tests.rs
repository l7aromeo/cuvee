use objc2::runtime::AnyObject;
use objc2::{ClassType, msg_send};
use objc2_foundation::NSString;

use super::*;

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
fn a_copy_out_that_failed_says_its_error() {
    let said = failure(MTLCommandBufferStatus::Error, Some(error(7))).unwrap_or_default();
    assert!(
        said.starts_with("pacing: a copy-out failed on the GPU: "),
        "{said}"
    );
    assert!(said.contains("CuveeTestDomain 7"), "{said}");
}

#[test]
fn a_copy_out_that_failed_without_an_error_says_so() {
    let said = failure(MTLCommandBufferStatus::Error, None);
    assert!(said.is_some_and(|l| l.ends_with("no error given")));
}

#[test]
fn a_copy_out_that_completed_says_nothing() {
    assert_eq!(
        failure(MTLCommandBufferStatus::Completed, Some(error(7))),
        None
    );
}
