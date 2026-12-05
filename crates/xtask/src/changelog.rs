//! The changelog and its fragments.
//!
//! A pull request writes its entries into a file of its own under
//! `changelog.d/`, so two pull requests never edit the same lines. When a
//! release is prepared the fragments are gathered into `CHANGELOG.md` and
//! removed.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Sections a fragment may hold, in the order a release lists them.
pub(crate) const SECTIONS: [&str; 5] = ["Breaking", "Security", "Fixed", "Added", "Changed"];

/// How a section heading starts in a fragment and in the changelog.
const SECTION_MARK: &str = "### ";
/// How an entry starts.
const ENTRY_MARK: &str = "- ";
/// How a line continuing the entry above starts, such as the line under a
/// Breaking entry saying what to change.
const CONTINUATION_MARK: &str = "  ";
/// How a release heading starts in the changelog.
const RELEASE_MARK: &str = "## [v";

/// One fragment's entries by section, each entry with its continuation
/// lines.
pub(crate) type Entries = BTreeMap<&'static str, Vec<String>>;

/// The pull request number a fragment is named after, from a file name
/// such as `12.md`.
pub(crate) fn fragment_number(file_name: &str) -> Result<u64, String> {
    file_name
        .strip_suffix(".md")
        // Digits only: a parse alone would also take a sign, as in `+12`.
        .filter(|stem| stem.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|stem| stem.parse().ok())
        .ok_or_else(|| {
            format!("{file_name}: a fragment is named after its pull request, such as 12.md")
        })
}

/// Reads one fragment, refusing anything the changelog could not take as
/// it is.
pub(crate) fn parse_fragment(name: &str, text: &str) -> Result<Entries, String> {
    let mut entries = Entries::new();
    let mut section: Option<&'static str> = None;
    for (index, line) in text.lines().enumerate() {
        let at = || format!("{name}:{}", index + 1);
        if line.trim().is_empty() {
            continue;
        }
        if let Some(title) = line.strip_prefix(SECTION_MARK) {
            let known = SECTIONS
                .iter()
                .find(|known| **known == title)
                .ok_or_else(|| {
                    format!(
                        "{}: no section \"{title}\"; the sections are {}",
                        at(),
                        SECTIONS.join(", ")
                    )
                })?;
            if entries.contains_key(known) {
                return Err(format!("{}: section \"{title}\" appears twice", at()));
            }
            entries.insert(known, Vec::new());
            section = Some(known);
        } else if line.starts_with(ENTRY_MARK) {
            let section =
                section.ok_or_else(|| format!("{}: an entry before any section", at()))?;
            if !line.contains("](") {
                return Err(format!(
                    "{}: an entry links its pull request or issue",
                    at()
                ));
            }
            entries.entry(section).or_default().push(line.to_owned());
        } else if line.starts_with(CONTINUATION_MARK) {
            let last = section
                .and_then(|section| entries.get_mut(section))
                .and_then(|list| list.last_mut())
                .ok_or_else(|| format!("{}: an indented line with no entry above it", at()))?;
            last.push('\n');
            last.push_str(line);
        } else {
            return Err(format!(
                "{}: not a section, an entry or the indented line under one",
                at()
            ));
        }
    }
    if let Some((empty, _)) = entries.iter().find(|(_, list)| list.is_empty()) {
        return Err(format!("{name}: section \"{empty}\" has no entry"));
    }
    if entries.is_empty() {
        return Err(format!("{name}: no entry"));
    }
    Ok(entries)
}

/// The changelog with a section for `version` added above the earlier
/// releases, holding every fragment's entries: sections in the order of
/// [`SECTIONS`], and within one the newest pull request first.
pub(crate) fn assemble(
    changelog: &str,
    version: &str,
    date: &str,
    fragments: &[(u64, Entries)],
) -> Result<String, String> {
    if fragments.is_empty() {
        return Err("there is no fragment to release".into());
    }
    if release_body(changelog, version).is_some() {
        return Err(format!(
            "the changelog already has a section for v{version}"
        ));
    }
    let mut newest_first: Vec<&(u64, Entries)> = fragments.iter().collect();
    newest_first.sort_by_key(|(number, _)| std::cmp::Reverse(*number));

    let mut release = format!("{RELEASE_MARK}{version}] - {date}\n");
    for section in SECTIONS {
        let lines: Vec<&String> = newest_first
            .iter()
            .filter_map(|(_, entries)| entries.get(section))
            .flatten()
            .collect();
        if lines.is_empty() {
            continue;
        }
        let _ = write!(release, "\n{SECTION_MARK}{section}\n\n");
        for line in lines {
            release.push_str(line);
            release.push('\n');
        }
    }

    let (head, earlier) = match changelog.find(RELEASE_MARK) {
        Some(at) => changelog.split_at(at),
        None => (changelog, ""),
    };
    let mut out = format!("{}\n\n{release}", head.trim_end());
    if !earlier.is_empty() {
        out.push('\n');
        out.push_str(earlier);
    }
    Ok(out)
}

/// What the changelog says about `version`, without its heading; `None`
/// when it has no section for it.
pub(crate) fn release_body<'a>(changelog: &'a str, version: &str) -> Option<&'a str> {
    let heading = format!("{RELEASE_MARK}{version}]");
    let start = changelog
        .match_indices(&heading)
        .map(|(at, _)| at)
        .find(|at| *at == 0 || changelog[..*at].ends_with('\n'))?;
    let after_heading = start + changelog[start..].find('\n')?;
    let rest = &changelog[after_heading..];
    let end = rest
        .find(&format!("\n{RELEASE_MARK}"))
        .unwrap_or(rest.len());
    Some(rest[..end].trim())
}

/// The version every crate of the workspace takes, from the root
/// `Cargo.toml`.
pub(crate) fn workspace_version(cargo_toml: &str) -> Option<&str> {
    let table = cargo_toml.split("[workspace.package]").nth(1)?;
    let table = table.split("\n[").next()?;
    table.lines().find_map(|line| {
        let value = line
            .strip_prefix("version")?
            .trim_start()
            .strip_prefix('=')?;
        Some(value.trim().trim_matches('"'))
    })
}

/// Whether `version` is three numbers, with an optional pre-release part
/// after a hyphen, such as `0.2.0` or `1.0.0-rc.1`.
pub(crate) fn is_version(version: &str) -> bool {
    let core = version.split('-').next().unwrap_or_default();
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && version
            .split_once('-')
            .is_none_or(|(_, pre)| !pre.is_empty() && !pre.contains(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "# Changelog\n\nWhat changed in each release.\n";

    fn fragment(text: &str) -> Entries {
        parse_fragment("1.md", text).unwrap()
    }

    #[test]
    fn a_fragment_is_named_after_its_pull_request() {
        assert_eq!(fragment_number("12.md"), Ok(12));
        for wrong in ["fix.md", "12.txt", ".md", "12a.md", "-1.md", "+12.md", "12"] {
            assert!(fragment_number(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn entries_are_read_by_section_with_their_continuation_lines() {
        let entries = fragment(
            "### Breaking\n\n- **Old flag gone.** ([#1](u))\n  Use the new one.\n\n### Fixed\n\n- **A.** ([#1](u))\n- **B.** ([#1](u))\n",
        );
        assert_eq!(
            entries["Breaking"],
            ["- **Old flag gone.** ([#1](u))\n  Use the new one."]
        );
        assert_eq!(entries["Fixed"].len(), 2);
    }

    #[test]
    fn an_unknown_section_is_refused_and_the_known_ones_named() {
        let error = parse_fragment("3.md", "### Improved\n\n- **A.** ([#3](u))\n").unwrap_err();
        assert!(
            error.starts_with("3.md:1: no section \"Improved\""),
            "{error}"
        );
        assert!(error.contains("Breaking, Security, Fixed, Added, Changed"));
    }

    #[test]
    fn a_section_twice_is_refused() {
        let text = "### Fixed\n\n- **A.** ([#1](u))\n\n### Fixed\n\n- **B.** ([#1](u))\n";
        assert!(parse_fragment("1.md", text).unwrap_err().contains("twice"));
    }

    #[test]
    fn an_entry_before_any_section_is_refused() {
        let error = parse_fragment("1.md", "- **A.** ([#1](u))\n").unwrap_err();
        assert!(error.contains("before any section"), "{error}");
    }

    #[test]
    fn an_entry_without_a_link_is_refused() {
        let error = parse_fragment("1.md", "### Fixed\n\n- **A.**\n").unwrap_err();
        assert!(error.contains("links its pull request"), "{error}");
    }

    #[test]
    fn free_text_is_refused() {
        let error = parse_fragment("1.md", "### Fixed\n\nSome prose.\n").unwrap_err();
        assert!(error.starts_with("1.md:3:"), "{error}");
    }

    #[test]
    fn an_indented_line_needs_an_entry_above_it() {
        let error = parse_fragment("1.md", "### Fixed\n\n  Orphan.\n").unwrap_err();
        assert!(error.contains("no entry above"), "{error}");
    }

    #[test]
    fn a_section_without_an_entry_is_refused() {
        let text = "### Fixed\n\n### Added\n\n- **A.** ([#1](u))\n";
        let error = parse_fragment("1.md", text).unwrap_err();
        assert!(error.contains("\"Fixed\" has no entry"), "{error}");
    }

    #[test]
    fn an_empty_fragment_is_refused() {
        assert!(
            parse_fragment("1.md", "\n\n")
                .unwrap_err()
                .contains("no entry")
        );
    }

    #[test]
    fn a_release_lists_sections_in_order_and_the_newest_pull_request_first() {
        let fragments = [
            (4, fragment("### Added\n\n- **Four.** ([#4](u))\n")),
            (
                9,
                fragment(
                    "### Fixed\n\n- **Nine.** ([#9](u))\n\n### Added\n\n- **Nine too.** ([#9](u))\n",
                ),
            ),
        ];
        let out = assemble(HEAD, "0.2.0", "2026-12-01", &fragments).unwrap();
        assert_eq!(
            out,
            "# Changelog\n\nWhat changed in each release.\n\n## [v0.2.0] - 2026-12-01\n\n### Fixed\n\n- **Nine.** ([#9](u))\n\n### Added\n\n- **Nine too.** ([#9](u))\n- **Four.** ([#4](u))\n"
        );
    }

    #[test]
    fn a_new_release_goes_above_the_earlier_ones() {
        let first = assemble(
            HEAD,
            "0.1.0",
            "2026-12-01",
            &[(1, fragment("### Added\n\n- **One.** ([#1](u))\n"))],
        )
        .unwrap();
        let second = assemble(
            &first,
            "0.2.0",
            "2026-12-08",
            &[(2, fragment("### Fixed\n\n- **Two.** ([#2](u))\n"))],
        )
        .unwrap();
        let newer = second.find("## [v0.2.0]").unwrap();
        let older = second.find("## [v0.1.0]").unwrap();
        assert!(newer < older);
        assert!(second.starts_with(HEAD));
        assert_eq!(
            release_body(&second, "0.2.0"),
            Some("### Fixed\n\n- **Two.** ([#2](u))")
        );
        assert_eq!(
            release_body(&second, "0.1.0"),
            Some("### Added\n\n- **One.** ([#1](u))")
        );
    }

    #[test]
    fn a_version_released_already_is_refused() {
        let fragments = [(1, fragment("### Added\n\n- **One.** ([#1](u))\n"))];
        let first = assemble(HEAD, "0.1.0", "2026-12-01", &fragments).unwrap();
        let error = assemble(&first, "0.1.0", "2026-12-02", &fragments).unwrap_err();
        assert!(
            error.contains("already has a section for v0.1.0"),
            "{error}"
        );
    }

    #[test]
    fn a_release_without_fragments_is_refused() {
        assert!(assemble(HEAD, "0.1.0", "2026-12-01", &[]).is_err());
    }

    #[test]
    fn notes_are_found_for_the_exact_version_only() {
        let log = "# Changelog\n\n## [v0.10.0] - 2026-12-08\n\nTen.\n\n## [v0.1.0] - 2026-12-01\n\nOne.\n";
        assert_eq!(release_body(log, "0.1.0"), Some("One."));
        assert_eq!(release_body(log, "0.10.0"), Some("Ten."));
        assert_eq!(release_body(log, "0.1"), None);
        assert_eq!(release_body(log, "0.2.0"), None);
    }

    #[test]
    fn a_release_heading_starts_its_line() {
        assert_eq!(
            release_body("## [v0.1.0] - 2026-12-01\n\nOne.\n", "0.1.0"),
            Some("One.")
        );
        let mentioned =
            "# Changelog\n\nSee ## [v0.2.0] below.\n\n## [v0.1.0] - 2026-12-01\n\nOne.\n";
        assert_eq!(release_body(mentioned, "0.2.0"), None);
        assert_eq!(release_body(mentioned, "0.1.0"), Some("One."));
    }

    #[test]
    fn the_workspace_version_is_read_from_its_own_table() {
        let toml = "[workspace]\nmembers = []\n\n[workspace.package]\nedition = \"2024\"\nversion = \"0.3.1\"\n\n[workspace.dependencies]\nversion = \"9.9.9\"\n";
        assert_eq!(workspace_version(toml), Some("0.3.1"));
        assert_eq!(workspace_version("[package]\nversion = \"1.0.0\"\n"), None);
    }

    #[test]
    fn versions_are_three_numbers_with_an_optional_pre_release() {
        for good in ["0.1.0", "12.0.3", "1.0.0-rc.1"] {
            assert!(is_version(good), "{good}");
        }
        for bad in ["0.1", "v0.1.0", "0.1.0-", "0.1.x", "", "0.1.0 beta"] {
            assert!(!is_version(bad), "{bad}");
        }
    }
}
