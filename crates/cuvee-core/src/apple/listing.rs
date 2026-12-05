//! The JSON answer of Apple's `listDownloads.action`: `resultCode` 0 and a
//! `downloads` array, each entry with a `name`, a `dateModified` such as
//! `11/30/26 18:19`, and `files`, each with a `remotePath`.

use serde_json::{Map, Value};

use super::error::{apple_said, shown};
use crate::gptk::GptkVersion;

/// How Apple names the GPTK downloads, up to the version: "Evaluation
/// environment for Windows games 4.0 beta 3".
pub const GPTK_NAME_PREFIX: &str = "Evaluation environment for Windows games ";

/// `resultCode` of a listing that succeeded.
const RESULT_OK: i64 = 0;
/// Extension of the disk image a GPTK entry's file must be.
const DISK_IMAGE_EXTENSION: &str = ".dmg";
/// `dateModified` years are two digits, in this century.
const CENTURY: u16 = 2000;

/// One GPTK release the listing offers for download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptkRelease {
    /// Apple's name for it, such as "Evaluation environment for Windows
    /// games 4.0 beta 3".
    pub name: String,
    pub version: GptkVersion,
    /// When Apple last changed the entry. Apple touches old entries too, so
    /// this only orders releases of equal version.
    pub date: ListingDate,
    /// The file's path on Apple's download host, such as `/Developer_Tools/…/x.dmg`.
    pub remote_path: String,
}

/// `dateModified` as the listing writes it, month/day/two-digit year and
/// hour:minute; ordered in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ListingDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl ListingDate {
    /// Reads `MM/DD/YY HH:MM`, each part one or two digits, as Ruby's
    /// `strptime('%m/%d/%y %H:%M')` in `gptk-apple-login` accepts it.
    fn parse(text: &str) -> Option<ListingDate> {
        let (date, time) = text.split_once(' ')?;
        let [month, day, year] = parts(date, '/')?;
        let [hour, minute] = parts(time, ':')?;
        let valid =
            (1..=12).contains(&month) && (1..=31).contains(&day) && hour <= 23 && minute <= 59;
        valid.then(|| ListingDate {
            year: CENTURY + u16::from(year),
            month,
            day,
            hour,
            minute,
        })
    }
}

/// `N` parts of one or two digits each, separated by `separator`.
fn parts<const N: usize>(text: &str, separator: char) -> Option<[u8; N]> {
    let mut out = [0; N];
    let mut split = text.split(separator);
    for slot in &mut out {
        let part = split.next()?;
        if !(1..=2).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    split.next().is_none().then_some(out)
}

/// Why a listing could not be read. Each names what was unexpected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ListingError {
    #[error("Apple's downloads listing was not JSON.")]
    NotJson,
    #[error(
        "Apple's downloads listing was JSON, but not an object with a resultCode and downloads."
    )]
    NotAnObject,
    /// `result_string` and `user_string` are Apple's own words, when the
    /// answer has them as text: on one line, cut short, with no address.
    #[error(
        "Apple's downloads listing answered with result code {code} instead of {RESULT_OK}{}.",
        apple_said(.result_string, .user_string)
    )]
    ResultCode {
        code: i64,
        result_string: Option<String>,
        user_string: Option<String>,
    },
    #[error("Apple's downloads listing has no {field} in {place}.")]
    Missing { field: &'static str, place: String },
    #[error("Apple's downloads listing has {field} in {place} as something other than {expected}.")]
    WrongType {
        field: &'static str,
        place: String,
        expected: &'static str,
    },
    #[error(
        "Apple lists \"{0}\", which is not named \"{GPTK_NAME_PREFIX}<version>\" as GPTK releases have been."
    )]
    UnexpectedName(String),
    #[error(
        "Apple lists \"{name}\" as changed \"{date}\", which is not a month/day/year hour:minute date."
    )]
    UnexpectedDate { name: String, date: String },
    #[error("Apple lists \"{name}\" with the file \"{path}\", which is not a disk image path.")]
    UnexpectedPath { name: String, path: String },
    #[error("Apple lists GPTK, but with no file this Apple ID may download.")]
    NotEntitled,
    #[error("Apple's downloads listing has no \"{}\" release.", GPTK_NAME_PREFIX.trim_end())]
    NoGptk,
}

type Result<T> = std::result::Result<T, ListingError>;

/// The GPTK releases in a listing answer, newest first: by version, then by
/// date, then the later-listed first, as `gptk-apple-login` orders them.
///
/// An entry is a GPTK release when its name contains Apple's name for it,
/// in any case; such an entry must then be shaped exactly as seen before.
/// Entries without a file to download are left out; when that leaves none,
/// the Apple ID is not entitled to GPTK.
pub(crate) fn gptk_releases(body: &[u8]) -> Result<Vec<GptkRelease>> {
    let root: Value = serde_json::from_slice(body).map_err(|_| ListingError::NotJson)?;
    let root = root.as_object().ok_or(ListingError::NotAnObject)?;
    let code = field(root, "resultCode", "the answer")?;
    let code = code.as_i64().ok_or_else(|| ListingError::WrongType {
        field: "resultCode",
        place: "the answer".into(),
        expected: "a whole number",
    })?;
    if code != RESULT_OK {
        return Err(ListingError::ResultCode {
            code,
            result_string: apple_text(root, "resultString"),
            user_string: apple_text(root, "userString"),
        });
    }
    let downloads = array(
        field(root, "downloads", "the answer")?,
        "downloads",
        "the answer",
    )?;

    let wanted = GPTK_NAME_PREFIX.trim_end().to_lowercase();
    let mut matched = false;
    let mut found = Vec::new();
    for (index, entry) in downloads.iter().enumerate() {
        let place = format!("download {}", index + 1);
        let entry = object(entry, "downloads", "the answer")?;
        let name = string(field(entry, "name", &place)?, "name", &place)?;
        if !name.to_lowercase().contains(&wanted) {
            continue;
        }
        matched = true;
        if let Some(release) = release(entry, name)? {
            found.push((release, index));
        }
    }
    if found.is_empty() {
        return Err(if matched {
            ListingError::NotEntitled
        } else {
            ListingError::NoGptk
        });
    }
    found.sort_by(|(a, i), (b, j)| (&a.version, a.date, i).cmp(&(&b.version, b.date, j)));
    Ok(found
        .into_iter()
        .rev()
        .map(|(release, _)| release)
        .collect())
}

/// One GPTK entry, or `None` when it has no file to download.
fn release(entry: &Map<String, Value>, name: &str) -> Result<Option<GptkRelease>> {
    let place = format!("\"{name}\"");
    let version = name
        .strip_prefix(GPTK_NAME_PREFIX)
        .and_then(GptkVersion::parse)
        .ok_or_else(|| ListingError::UnexpectedName(name.into()))?;
    let date_text = string(
        field(entry, "dateModified", &place)?,
        "dateModified",
        &place,
    )?;
    let date = ListingDate::parse(date_text).ok_or_else(|| ListingError::UnexpectedDate {
        name: name.into(),
        date: date_text.into(),
    })?;
    let Some(remote_path) = remote_path(entry, &place)? else {
        return Ok(None);
    };
    if !is_disk_image_path(remote_path) {
        return Err(ListingError::UnexpectedPath {
            name: name.into(),
            path: remote_path.into(),
        });
    }
    Ok(Some(GptkRelease {
        name: name.into(),
        version,
        date,
        remote_path: remote_path.into(),
    }))
}

/// The first file's `remotePath` that is not empty. An entry with no
/// `files`, or none with a path, is one this Apple ID cannot download.
fn remote_path<'a>(entry: &'a Map<String, Value>, place: &str) -> Result<Option<&'a str>> {
    let Some(files) = entry.get("files") else {
        return Ok(None);
    };
    for file in array(files, "files", place)? {
        let file = object(file, "files", place)?;
        if let Some(path) = file.get("remotePath") {
            let path = string(path, "remotePath", place)?;
            if !path.trim().is_empty() {
                return Ok(Some(path));
            }
        }
    }
    Ok(None)
}

/// Characters a path may hold besides ASCII letters and digits: the URL's
/// unreserved ones and `/`. The path goes into the download address's query
/// unencoded, as the scripts send it, so anything a server could read
/// differently there (`&`, `=`, `+`, `%`, `;`, `?`, `#`, a space) is refused.
const PATH_PUNCTUATION: &[u8] = b"-._~/";

/// An absolute path to a `.dmg` with nothing that would change its meaning
/// in the download address or a folder: letters, digits and
/// [`PATH_PUNCTUATION`] only, and no `..`.
pub(crate) fn is_disk_image_path(path: &str) -> bool {
    path.starts_with('/')
        && path.to_lowercase().ends_with(DISK_IMAGE_EXTENSION)
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || PATH_PUNCTUATION.contains(&b))
        && !path.split('/').any(|part| part == "..")
}

/// Apple's text in `name`, as a message may show it. Optional: no failed
/// answer of Apple's has been seen, so whether Apple uses the name at all
/// is not known; anything other than text there is left out.
fn apple_text(object: &Map<String, Value>, name: &str) -> Option<String> {
    object.get(name)?.as_str().map(shown)
}

fn field<'a>(object: &'a Map<String, Value>, name: &'static str, place: &str) -> Result<&'a Value> {
    object.get(name).ok_or_else(|| ListingError::Missing {
        field: name,
        place: place.into(),
    })
}

/// An item of the list `field` in `place`, which must be an object.
fn object<'a>(
    value: &'a Value,
    field: &'static str,
    place: &str,
) -> Result<&'a Map<String, Value>> {
    value.as_object().ok_or_else(|| ListingError::WrongType {
        field,
        place: place.into(),
        expected: "a list of objects",
    })
}

fn array<'a>(value: &'a Value, field: &'static str, place: &str) -> Result<&'a Vec<Value>> {
    value.as_array().ok_or_else(|| ListingError::WrongType {
        field,
        place: place.into(),
        expected: "a list",
    })
}

fn string<'a>(value: &'a Value, field: &'static str, place: &str) -> Result<&'a str> {
    value.as_str().ok_or_else(|| ListingError::WrongType {
        field,
        place: place.into(),
        expected: "text",
    })
}
