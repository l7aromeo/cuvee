//! What inspecting, patching or restoring found and did, per file and per
//! runner.

use std::path::PathBuf;

/// State of one binary against one identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileState {
    Missing,
    /// Every site holds the bytes the vendor shipped.
    Original,
    /// Every site holds the identity asked for.
    Patched,
    /// Every site holds the identity, but the signature does not match the
    /// code (the process stopped between writing and signing), so macOS
    /// refuses to load the file. Apply signs it.
    PatchedUnsigned,
    /// Patched by an earlier tool with an identity that is no longer
    /// current, or, for a script edit, holding the lines an earlier version
    /// of Cuvee wrote; apply moves it to the current one.
    PatchedEarlierIdentity,
    /// Some sites are patched, some are original.
    PartlyPatched,
    /// A setting file holds the user's own values for these keys, which win
    /// and are kept; the rest is set. Counts as patched in the summary.
    OwnValues {
        keys: Vec<String>,
    },
    /// Cuvee mirrored this file and something has replaced it since; Apply
    /// puts it back.
    Reverted,
    /// Not a build the engine knows; it is never written.
    Unrecognised {
        reason: String,
        /// The patch site no known build was found at; `None` when the
        /// file is unknown for any other reason.
        site: Option<String>,
    },
    /// Holds Cuvee's lines as another version of Cuvee wrote them, which
    /// this version can't change; it is never written.
    AnotherVersion {
        reason: String,
    },
}

impl FileState {
    /// A file the engine does not know for a reason other than a patch
    /// site it cannot place.
    pub(crate) fn unrecognised(reason: String) -> FileState {
        FileState::Unrecognised { reason, site: None }
    }
}

/// The note on a file done again from scratch, as a ticked row asks, that
/// ends byte for byte as it was: its outcome is `Unchanged`, so the run
/// does not count it as changed.
pub(crate) const WRITTEN_AGAIN_UNCHANGED: &str = "Written again from scratch; nothing differs.";

/// What an operation did to one binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing needed doing.
    Unchanged,
    Patched,
    /// A patched file whose signature did not verify was signed again.
    Resigned,
    /// Settings this engine wrote were taken out again.
    Removed,
    /// The kept original is back. `signature_verified` is false when
    /// codesign does not accept it, which leaves the file as the vendor
    /// shipped it but worth reporting.
    Restored {
        signature_verified: bool,
    },
    /// Left untouched on purpose; the reason says why and what to do.
    Refused {
        reason: String,
    },
    /// Tried and failed; the file is as it was before.
    Failed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReport {
    /// Short name shown to people, such as `winemac.so`.
    pub label: String,
    pub path: PathBuf,
    pub before: FileState,
    pub after: FileState,
    pub outcome: Outcome,
    /// A sentence to show beside the outcome, when how the work was done
    /// matters to the person reading it.
    pub note: Option<String>,
}

/// One word for a runner's state, derived from its files so every caller
/// shows the same thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Summary {
    Original,
    Patched,
    /// A file is patched but unsigned, so the runner will not load it until
    /// apply signs it.
    PatchedUnsigned,
    PatchedEarlierIdentity,
    PartlyPatched,
    /// A file is missing or of a build the engine does not know.
    Unsupported {
        reason: String,
    },
    /// None of the files exists.
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub files: Vec<FileReport>,
    /// Derived from each file's state after the operation.
    pub summary: Summary,
}

impl Report {
    pub(crate) fn new(files: Vec<FileReport>) -> Report {
        let summary = summarise(&files);
        Report { files, summary }
    }
}

fn summarise(files: &[FileReport]) -> Summary {
    if let Some((label, reason)) = files.iter().find_map(|f| match &f.after {
        FileState::Unrecognised { reason, .. } | FileState::AnotherVersion { reason } => {
            Some((&f.label, reason))
        }
        _ => None,
    }) {
        return Summary::Unsupported {
            reason: format!("{label}: {reason}"),
        };
    }
    if files.iter().all(|f| f.after == FileState::Missing) {
        return Summary::Missing;
    }
    if let Some(missing) = files.iter().find(|f| f.after == FileState::Missing) {
        return Summary::Unsupported {
            reason: format!(
                "{} was not found at {}",
                missing.label,
                missing.path.display()
            ),
        };
    }
    if files.iter().any(|f| f.after == FileState::PatchedUnsigned) {
        return Summary::PatchedUnsigned;
    }
    let patched =
        |state: &FileState| matches!(state, FileState::Patched | FileState::OwnValues { .. });
    let all = |state: FileState| files.iter().all(|f| f.after == state);
    if all(FileState::Original) {
        Summary::Original
    } else if files.iter().all(|f| patched(&f.after)) {
        Summary::Patched
    } else if files.iter().all(|f| {
        matches!(
            f.after,
            FileState::Patched | FileState::OwnValues { .. } | FileState::PatchedEarlierIdentity
        )
    }) {
        Summary::PatchedEarlierIdentity
    } else {
        Summary::PartlyPatched
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(label: &str, after: FileState) -> FileReport {
        FileReport {
            label: label.into(),
            path: PathBuf::from(label),
            before: after.clone(),
            after,
            outcome: Outcome::Unchanged,
            note: None,
        }
    }

    fn summary(states: &[FileState]) -> Summary {
        let files = states
            .iter()
            .enumerate()
            .map(|(i, s)| file(&format!("f{i}"), s.clone()))
            .collect();
        Report::new(files).summary
    }

    #[test]
    fn same_state_everywhere_is_that_state() {
        use FileState::*;
        assert_eq!(summary(&[Original, Original]), Summary::Original);
        assert_eq!(summary(&[Patched, Patched]), Summary::Patched);
        assert_eq!(summary(&[Missing, Missing]), Summary::Missing);
    }

    #[test]
    fn earlier_identity_anywhere_among_patched_files_is_earlier() {
        use FileState::*;
        assert_eq!(
            summary(&[Patched, PatchedEarlierIdentity]),
            Summary::PatchedEarlierIdentity
        );
    }

    #[test]
    fn original_beside_patched_is_partly_patched() {
        use FileState::*;
        assert_eq!(summary(&[Original, Patched]), Summary::PartlyPatched);
        assert_eq!(summary(&[PartlyPatched, Patched]), Summary::PartlyPatched);
    }

    #[test]
    fn another_versions_lines_win_as_an_unknown_build_does() {
        use FileState::*;
        let s = summary(&[
            Patched,
            AnotherVersion {
                reason: "theirs".into(),
            },
        ]);
        assert_eq!(
            s,
            Summary::Unsupported {
                reason: "f1: theirs".into()
            }
        );
    }

    #[test]
    fn unknown_build_wins_and_names_the_file() {
        use FileState::*;
        let s = summary(&[Patched, FileState::unrecognised("odd".into())]);
        assert_eq!(
            s,
            Summary::Unsupported {
                reason: "f1: odd".into()
            }
        );
    }

    #[test]
    fn an_unsigned_patched_file_is_reported_whatever_the_others_are() {
        use FileState::*;
        assert_eq!(
            summary(&[Patched, PatchedUnsigned]),
            Summary::PatchedUnsigned
        );
        assert_eq!(
            summary(&[Original, PatchedUnsigned]),
            Summary::PatchedUnsigned
        );
    }

    #[test]
    fn own_values_count_as_patched() {
        use FileState::*;
        let own = OwnValues {
            keys: vec!["k".into()],
        };
        assert_eq!(summary(&[Patched, own.clone()]), Summary::Patched);
        assert_eq!(summary(&[Original, own]), Summary::PartlyPatched);
    }

    #[test]
    fn one_missing_file_is_unsupported() {
        use FileState::*;
        assert!(matches!(
            summary(&[Patched, Missing]),
            Summary::Unsupported { .. }
        ));
    }
}
