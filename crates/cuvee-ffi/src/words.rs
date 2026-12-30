//! The engine's own words, for sample mode: its made-up GPTK install and
//! its made-up Apple say what the engine would, without running a job or
//! asking Apple. Each export copies one of core's, so a rewording there
//! reaches the sample too. The window also reads two: one to word a note,
//! one to say in the Log which bottles it leaves out of a job.

use std::path::PathBuf;

use core::gptk_words as words;
use cuvee_core as core;

/// What a GPTK job says that takes no name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GptkWords {
    pub keychain_step: String,
    pub downloading: String,
    pub checking: String,
    pub done: String,
    pub cancelled_before_install: String,
    pub cancelled_before_bottle: String,
    /// The sentence of a job cancelled before anything changed.
    pub cancelled: String,
}

#[uniffi::export]
pub fn gptk_words() -> GptkWords {
    GptkWords {
        keychain_step: words::KEYCHAIN_STEP.into(),
        downloading: words::DOWNLOADING.into(),
        checking: words::CHECKING.into(),
        done: words::DONE.into(),
        cancelled_before_install: words::CANCELLED_BEFORE_INSTALL.into(),
        cancelled_before_bottle: words::CANCELLED_BEFORE_BOTTLE.into(),
        cancelled: core::Error::Cancelled.to_string(),
    }
}

#[uniffi::export]
pub fn gptk_install_into_first(crossover: String) -> String {
    words::install_into_first(&crossover)
}

#[uniffi::export]
pub fn gptk_installing_into(crossover: String) -> String {
    words::installing_into(&crossover)
}

#[uniffi::export]
pub fn gptk_putting_into(bottle: String) -> String {
    words::putting_into(&bottle)
}

#[uniffi::export]
pub fn gptk_putting_back_in(crossover: String) -> String {
    words::putting_back_in(&crossover)
}

#[uniffi::export]
pub fn gptk_putting_back_into(bottle: String) -> String {
    words::putting_back_into(&bottle)
}

#[uniffi::export]
pub fn gptk_reusing_kept(version: String) -> String {
    words::reusing_kept(&version)
}

#[uniffi::export]
pub fn gptk_crossover_line(crossover: String, line: String) -> String {
    words::crossover_line(&crossover, &line)
}

#[uniffi::export]
pub fn gptk_bottle_line(bottle: String, line: String) -> String {
    words::bottle_line(&bottle, &line)
}

#[uniffi::export]
pub fn gptk_left_alone(reason: String) -> String {
    words::left_alone(&reason)
}

/// The Log's line of the bottle `name`, left alone for `reason`, as a GPU
/// identity job says it.
#[uniffi::export]
pub fn bottle_left_alone(name: String, reason: String) -> String {
    core::bottle_left_alone(&name, &reason)
}

/// The sentence of a GPTK install of `version` that stopped because the
/// user has not agreed to the licence its image carries.
#[uniffi::export]
pub fn gptk_licence_not_agreed_sentence(version: String) -> String {
    core::Error::LicenceNotAgreed { version }.to_string()
}

/// The sentence of a job macOS refuses for want of App Management to
/// change the app at `app`.
#[uniffi::export]
pub fn needs_app_management_sentence(app: String) -> String {
    core::Error::Blocked {
        reasons: vec![core::Blocker::NeedsAppManagement {
            app: PathBuf::from(app),
        }],
    }
    .to_string()
}

/// The sentence when reading or writing `path` fails with the system's
/// error number `os_error`.
#[uniffi::export]
pub fn io_failure_sentence(path: String, os_error: i32) -> String {
    core::Error::Io {
        path: PathBuf::from(path),
        source: std::io::Error::from_raw_os_error(os_error),
    }
    .to_string()
}

/// What Apple's listing says that takes no detail.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AppleSentences {
    pub not_entitled: String,
    pub none_listed: String,
}

#[uniffi::export]
pub fn apple_sentences() -> AppleSentences {
    AppleSentences {
        not_entitled: core::AppleError::NotEntitled.to_string(),
        none_listed: core::AppleError::NoGptkListed.to_string(),
    }
}

/// The sentence when Apple's listing answers HTTP `status` with
/// `content_type` and no JSON, as once its session has ended.
#[uniffi::export]
pub fn apple_listing_not_json_sentence(status: u16, content_type: Option<String>) -> String {
    core::AppleError::listing_not_json(status, content_type).to_string()
}

/// The sentence when Apple lists `name` with the file `path`, which is
/// not a disk image path.
#[uniffi::export]
pub fn apple_listing_with_file_sentence(name: String, path: String) -> String {
    core::AppleError::listing_with_file(name, path).to_string()
}

/// A graphics backend's name as people read it, from the key a bottle
/// writes: its name for one CrossOver knows, the key for any other.
#[uniffi::export]
pub fn backend_title(key: String) -> String {
    core::Backend::from_name(&key).title()
}

/// The engine's reason for a DXMT NVAPI every place of which holds DXMT's
/// bytes: one Cuvee can patch and has not.
#[uniffi::export]
pub fn nvapi_as_shipped_why() -> String {
    core::NVAPI_AS_SHIPPED.into()
}
