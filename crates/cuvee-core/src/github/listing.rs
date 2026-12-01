//! Reading GitHub's answers about DXMT: its releases, the CI runs of its
//! last commits on `main`, and the artifacts of a run. Each reader takes
//! the JSON GitHub sent and keeps only what Cuvee installs.

use serde_json::{Map, Value};

/// The release archive's name for a tag, as DXMT names it: one archive per
/// release, holding the 64-bit and 32-bit DLLs and winemetal.so.
pub(crate) fn archive_name(tag: &str) -> String {
    format!("dxmt-{tag}-builtin.tar.gz")
}

/// The CI artifacts a commit build is made of: the clang builds, the only
/// ones built with Direct3D 12.
pub(crate) const ARTIFACT_X86_64: &str = "clang-release-x86_64-windows-cross";
pub(crate) const ARTIFACT_X86: &str = "clang-release-x86-windows-cross";
/// How GitHub writes a file's digest.
const DIGEST_PREFIX: &str = "sha256:";
/// Hex digits of a SHA-256 and of a Git commit id.
const SHA256_HEX: usize = 64;
const COMMIT_HEX: usize = 40;
/// An asset's state once its upload is complete.
const UPLOADED: &str = "uploaded";
/// What a commit build's run must be: a push to `main` that succeeded.
const BRANCH: &str = "main";
const EVENT: &str = "push";
const SUCCESS: &str = "success";

/// What Cuvee can install from GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtBuilds {
    /// Newest first.
    pub releases: Vec<DxmtRelease>,
    /// The last commits on `main` whose CI run succeeded, newest first.
    pub commits: Vec<DxmtCommitBuild>,
}

/// A stable release of DXMT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtRelease {
    /// Its tag, such as `v0.80`.
    pub tag: String,
    /// When it was published, as GitHub writes it (ISO 8601, UTC).
    pub published: String,
    /// Marked as a pre-release on GitHub.
    pub prerelease: bool,
    pub asset: ReleaseAsset,
}

/// A release's archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub id: u64,
    pub name: String,
    pub size: u64,
    /// SHA-256 in lower-case hex, when GitHub gives one.
    pub sha256: Option<String>,
}

/// The build of one commit on `main`, from its CI run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtCommitBuild {
    /// The full commit id.
    pub sha: String,
    /// The first line of its message.
    pub title: String,
    /// When its run started, as GitHub writes it (ISO 8601, UTC).
    pub date: String,
    pub run_id: u64,
    /// The 64-bit build; `None` when the run has no such artifact.
    pub x86_64: Option<RunArtifact>,
    /// The 32-bit build, as above.
    pub x86: Option<RunArtifact>,
}

/// One artifact of a CI run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunArtifact {
    pub id: u64,
    pub size: u64,
    /// SHA-256 in lower-case hex, when GitHub gives one.
    pub sha256: Option<String>,
    /// GitHub keeps artifacts 90 days; an expired one cannot be downloaded.
    pub expired: bool,
    /// When it expires or expired, as GitHub writes it.
    pub expires: String,
}

/// A CI run that built a commit, before its artifacts are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) id: u64,
    pub(crate) sha: String,
    pub(crate) title: String,
    pub(crate) date: String,
}

/// The releases in a `GET /repos/…/releases` answer that carry DXMT's
/// archive, in GitHub's order. Drafts, and releases without the archive
/// or whose archive is still uploading, are left out.
pub(crate) fn releases(json: &[u8]) -> Result<Vec<DxmtRelease>, String> {
    let value = parse(json)?;
    let entries = value
        .as_array()
        .ok_or("the list of releases is not a list")?;
    let mut found = Vec::new();
    for entry in entries {
        let release = object(entry, "a release")?;
        if boolean(release, "draft")? {
            continue;
        }
        let tag = string(release, "tag_name")?;
        if !is_tag(tag) {
            return Err(format!("a release's tag, {tag:?}, is not one Cuvee reads"));
        }
        let wanted = archive_name(tag);
        let assets = release
            .get("assets")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("release {tag} has no list of files"))?;
        let mut archive = None;
        for asset in assets {
            let asset = object(asset, "a release file")?;
            if string(asset, "name")? == wanted {
                archive = Some(asset);
            }
        }
        let Some(asset) = archive else {
            continue;
        };
        if string(asset, "state")? != UPLOADED {
            continue;
        }
        found.push(DxmtRelease {
            tag: tag.to_owned(),
            published: string(release, "published_at")?.to_owned(),
            prerelease: boolean(release, "prerelease")?,
            asset: ReleaseAsset {
                id: number(asset, "id")?,
                name: wanted,
                size: number(asset, "size")?,
                sha256: digest(asset)?,
            },
        });
    }
    Ok(found)
}

/// The first `count` runs in a `GET /repos/…/actions/workflows/…/runs`
/// answer that are successful pushes to `main`, in GitHub's order.
pub(crate) fn runs(json: &[u8], count: usize) -> Result<Vec<Run>, String> {
    let value = parse(json)?;
    let entries = value
        .get("workflow_runs")
        .and_then(Value::as_array)
        .ok_or("the answer holds no list of runs")?;
    let mut found = Vec::new();
    for entry in entries {
        if found.len() == count {
            break;
        }
        let run = object(entry, "a run")?;
        let wanted = [
            ("head_branch", BRANCH),
            ("event", EVENT),
            ("conclusion", SUCCESS),
        ];
        if wanted
            .iter()
            .any(|(key, value)| run.get(*key).and_then(Value::as_str) != Some(value))
        {
            continue;
        }
        let sha = string(run, "head_sha")?;
        if !is_hex(sha, COMMIT_HEX) {
            return Err(format!("a run's commit, {sha:?}, is not a commit id"));
        }
        let commit = run
            .get("head_commit")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("the run of {sha} names no commit"))?;
        found.push(Run {
            id: number(run, "id")?,
            sha: sha.to_owned(),
            title: string(commit, "message")?
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned(),
            date: string(run, "run_started_at")?.to_owned(),
        });
    }
    Ok(found)
}

/// The 64-bit and 32-bit clang builds in a `GET /repos/…/actions/runs/…/
/// artifacts` answer.
pub(crate) fn artifacts(json: &[u8]) -> Result<(Option<RunArtifact>, Option<RunArtifact>), String> {
    let value = parse(json)?;
    let entries = value
        .get("artifacts")
        .and_then(Value::as_array)
        .ok_or("the answer holds no list of artifacts")?;
    let mut x86_64 = None;
    let mut x86 = None;
    for entry in entries {
        let artifact = object(entry, "an artifact")?;
        let slot = match string(artifact, "name")? {
            ARTIFACT_X86_64 => &mut x86_64,
            ARTIFACT_X86 => &mut x86,
            _ => continue,
        };
        *slot = Some(RunArtifact {
            id: number(artifact, "id")?,
            size: number(artifact, "size_in_bytes")?,
            sha256: digest(artifact)?,
            expired: boolean(artifact, "expired")?,
            expires: string(artifact, "expires_at")?.to_owned(),
        });
    }
    Ok((x86_64, x86))
}

fn parse(json: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(json).map_err(|_| "the answer is not JSON".to_owned())
}

fn object<'a>(value: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{what} is not an object"))
}

fn string<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key:?} is missing or not text"))
}

fn number(object: &Map<String, Value>, key: &str) -> Result<u64, String> {
    object
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{key:?} is missing or not a whole number"))
}

fn boolean(object: &Map<String, Value>, key: &str) -> Result<bool, String> {
    object
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{key:?} is missing or not true or false"))
}

/// A file's `digest`: absent or null when GitHub has none, else SHA-256.
fn digest(object: &Map<String, Value>) -> Result<Option<String>, String> {
    match object.get("digest") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => text
            .strip_prefix(DIGEST_PREFIX)
            .filter(|hex| is_hex(hex, SHA256_HEX))
            .map(|hex| Some(hex.to_owned()))
            .ok_or_else(|| format!("a digest, {text:?}, is not a SHA-256")),
        Some(_) => Err("a digest is not text".to_owned()),
    }
}

/// Lower-case hex of exactly `digits` digits.
fn is_hex(text: &str, digits: usize) -> bool {
    text.len() == digits && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A tag safe in a path and an address: letters, digits, `.`, `-`, `_`.
pub(crate) fn is_tag(tag: &str) -> bool {
    !tag.is_empty()
        && !tag.starts_with('.')
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}
