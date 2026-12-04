//! The macOS this engine runs on, as the system reports it.

use std::path::Path;

use crate::crossover::{plist_string, read_plist};

/// Where macOS keeps its version. A process built against a current SDK
/// reads the true version here; only SYSTEM_VERSION_COMPAT=1 would show
/// the 16.x compatibility number instead, which reads as too old.
const SYSTEM_VERSION: &str = "/System/Library/CoreServices/SystemVersion.plist";

/// This Mac's macOS major version; `None` when it cannot be read.
pub(crate) fn major() -> Option<u32> {
    major_in(Path::new(SYSTEM_VERSION))
}

/// The major version `ProductVersion` in the plist at `path` gives.
fn major_in(path: &Path) -> Option<u32> {
    plist_string(&read_plist(path)?, "ProductVersion")?
        .split('.')
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::tempdir;

    fn version(text: &str) -> Option<u32> {
        let dir = tempdir();
        let path = dir.path().join("SystemVersion.plist");
        let mut info = plist::Dictionary::new();
        info.insert("ProductVersion".into(), text.into());
        plist::Value::Dictionary(info).to_file_xml(&path).unwrap();
        major_in(&path)
    }

    #[test]
    fn the_major_version_is_the_first_number() {
        assert_eq!(version("26.2"), Some(26));
        assert_eq!(version("15.7.3"), Some(15));
        assert_eq!(version("27"), Some(27));
    }

    #[test]
    fn a_version_that_is_not_a_number_or_no_file_is_none() {
        assert_eq!(version("beta"), None);
        assert_eq!(version(""), None);
        assert_eq!(
            major_in(Path::new("/nonexistent/SystemVersion.plist")),
            None
        );
    }

    #[test]
    fn this_mac_s_version_reads() {
        assert!(major().is_some_and(|major| major >= 15));
    }
}
