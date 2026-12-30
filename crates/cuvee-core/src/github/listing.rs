//! Reading GitHub's answers about DXMT: its releases, its tags, the CI runs
//! of its last commits on `main`, the artifacts of a run, and the mirror's
//! copies of those artifacts. Each reader takes the JSON GitHub sent and
//! keeps only what Cuvee installs, or says of it.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// A release archive's name for a tag as DXMT's CI packs it, which
/// releases carry from v0.81: one archive per release, holding the 64-bit
/// and 32-bit DLLs and winemetal.so, plus the ARM64 builds Arm bottles
/// load.
pub(crate) fn archive_name(tag: &str) -> String {
    format!("dxmt-{tag}.tar.gz")
}

/// The name releases up to v0.80 carry: the CI's, renamed by hand at
/// upload. The DLLs in it are the same builtin ones.
pub(crate) fn builtin_archive_name(tag: &str) -> String {
    format!("dxmt-{tag}-builtin.tar.gz")
}

/// The names a release's archive may have, the one taken first when a
/// release has both: the CI's, since it is the file as built, unrenamed,
/// and the name DXMT's releases carry now.
pub(crate) fn archive_names(tag: &str) -> [String; 2] {
    [archive_name(tag), builtin_archive_name(tag)]
}

/// The CI artifacts a commit build is made of: the clang builds, the only
/// ones built with Direct3D 12.
pub(crate) const ARTIFACT_X86_64: &str = "clang-release-x86_64-windows-cross";
pub(crate) const ARTIFACT_X86: &str = "clang-release-x86-windows-cross";
/// The clang build of the Arm side, `aarch64-windows` and `aarch64-unix`,
/// which Arm bottles load. A run may lack it; the build is then for Intel
/// bottles only.
pub(crate) const ARTIFACT_ARM64: &str = "clang-release-arm64ec-windows-cross";
/// DXMT's CI builds the x86_64 clang artifact with `-Denable_d3d12=true`,
/// so a commit build is expected to carry `d3d12.dll`. Whether it does is
/// known only once prepared: `DxmtPayload::has_d3d12`.
const COMMIT_BUILD_CARRIES_D3D12: bool = true;
/// The mirror tags each copied run `run-<run id>`.
pub(crate) const MIRROR_TAG_PREFIX: &str = "run-";
/// How GitHub writes a file's digest.
pub(crate) const DIGEST_PREFIX: &str = "sha256:";
/// Hex digits of a SHA-256 and of a Git commit id.
pub(crate) const SHA256_HEX: usize = 64;
const COMMIT_HEX: usize = 40;
/// An asset's state once its upload is complete.
pub(crate) const UPLOADED: &str = "uploaded";
/// What a commit build's run must be: a push to `main` that succeeded.
pub(crate) const BRANCH: &str = "main";
pub(crate) const EVENT: &str = "push";
pub(crate) const SUCCESS: &str = "success";

/// What Cuvee can install from GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtBuilds {
    /// Newest first.
    pub releases: Vec<DxmtRelease>,
    /// The last commits on `main` whose CI run succeeded and whose build
    /// the mirror holds unchanged, newest first.
    pub commits: Vec<DxmtCommitBuild>,
    /// Commit builds the mirror holds but Cuvee does not offer, and why.
    pub withheld: Vec<WithheldBuild>,
    /// Commit builds offered without their Arm files, and why, in the
    /// order of `commits`.
    pub intel_only: Vec<IntelOnlyBuild>,
    /// Published releases newer than every one offered that Cuvee does
    /// not offer, and why, newest first, so a newer release never passes
    /// unseen behind an older one. With none offered, every one.
    pub withheld_releases: Vec<WithheldRelease>,
}

/// A build Cuvee can install: a stable release, or a commit's build from
/// the mirror.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DxmtBuild {
    Release(DxmtRelease),
    Commit(DxmtCommitBuild),
}

impl DxmtBuild {
    /// Whether the build carries Direct3D 12, as far as its listing tells:
    /// a commit build's artifact is built with it; a release's archive
    /// says nothing until it is unpacked, so `None`.
    pub fn carries_d3d12(&self) -> Option<bool> {
        match self {
            DxmtBuild::Release(_) => None,
            DxmtBuild::Commit(_) => Some(COMMIT_BUILD_CARRIES_D3D12),
        }
    }
}

/// A commit build the mirror holds that is not DXMT's, or not whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithheldBuild {
    pub sha: String,
    pub run_id: u64,
    pub why: String,
}

/// A commit build offered for Intel bottles only: its Arm files are
/// missing or cannot be checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntelOnlyBuild {
    /// The full commit id.
    pub sha: String,
    pub run_id: u64,
    pub why: String,
}

/// A published release of DXMT with no archive Cuvee can take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithheldRelease {
    pub tag: String,
    pub why: String,
}

/// A stable release of DXMT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtRelease {
    /// Its tag, such as `v0.80`.
    pub tag: String,
    /// When it was published, as GitHub writes it (ISO 8601, UTC).
    pub published: String,
    /// The commit it was made from, in full; None when GitHub did not say.
    pub commit: Option<String>,
    /// When its code was built, by which it stands beside a commit's build:
    /// the start of its commit's CI run where that is among the last on
    /// `main`, else when it was published.
    pub built: String,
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

/// The build of one commit on `main`, from its CI run, as the mirror holds
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DxmtCommitBuild {
    /// The full commit id.
    pub sha: String,
    /// The first line of its message.
    pub title: String,
    /// When its run started, as GitHub writes it (ISO 8601, UTC).
    pub date: String,
    pub run_id: u64,
    /// The 64-bit build.
    pub x86_64: RunArtifact,
    /// The 32-bit build.
    pub x86: RunArtifact,
    /// The Arm build, when the mirror holds DXMT's.
    pub arm64: Option<RunArtifact>,
}

/// One artifact of a CI run, as the mirror holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunArtifact {
    /// The mirror's copy's size.
    pub size: u64,
    /// SHA-256 in lower-case hex, as DXMT's CI lists it; the mirror's copy
    /// has the same.
    pub sha256: String,
    /// DXMT's own copy is gone after 90 days; the mirror's stays.
    pub expired: bool,
    /// When DXMT's copy expires or expired, as GitHub writes it.
    pub expires: String,
}

/// One clang artifact as DXMT's CI lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Artifact {
    pub(crate) sha256: Option<String>,
    pub(crate) expired: bool,
    pub(crate) expires: String,
}

/// The clang artifacts of one run as DXMT's CI lists them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RunArtifacts {
    pub(crate) x86_64: Option<Artifact>,
    pub(crate) x86: Option<Artifact>,
    pub(crate) arm64: Option<Artifact>,
}

/// One copied artifact on the mirror.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MirrorAsset {
    pub(crate) size: u64,
    pub(crate) sha256: Option<String>,
}

/// The copies of one run on the mirror.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MirrorRun {
    pub(crate) x86_64: Option<MirrorAsset>,
    pub(crate) x86: Option<MirrorAsset>,
    pub(crate) arm64: Option<MirrorAsset>,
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
/// archive, in GitHub's newest-first order, and apart from them each
/// published release above the first of those whose archive is missing or
/// still uploading, with why. One below it hides nothing newer, such as
/// DXMT's early releases with no files at all, and is left out unnamed, as
/// are drafts, which are not published.
pub(crate) fn releases(json: &[u8]) -> Result<(Vec<DxmtRelease>, Vec<WithheldRelease>), String> {
    let value = parse(json)?;
    let entries = value
        .as_array()
        .ok_or("the list of releases is not a list")?;
    let mut found = Vec::new();
    let mut withheld = Vec::new();
    for entry in entries {
        let release = object(entry, "a release")?;
        if boolean(release, "draft")? {
            continue;
        }
        let tag = string(release, "tag_name")?;
        if !is_tag(tag) {
            return Err(format!("a release's tag, {tag:?}, is not one Cuvee reads"));
        }
        let names = archive_names(tag);
        let assets = release
            .get("assets")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("release {tag} has no list of files"))?;
        // Each name's file, in the order of `names`.
        let mut archives = [None, None];
        for asset in assets {
            let asset = object(asset, "a release file")?;
            let name = string(asset, "name")?;
            if let Some(at) = names.iter().position(|wanted| wanted == name) {
                archives[at] = Some(asset);
            }
        }
        let mut uploading = None;
        let mut chosen = None;
        for (asset, name) in archives.into_iter().zip(&names) {
            let Some(asset) = asset else { continue };
            if string(asset, "state")? == UPLOADED {
                chosen = Some((asset, name));
                break;
            }
            uploading.get_or_insert(name);
        }
        let Some((asset, name)) = chosen else {
            if !found.is_empty() {
                continue;
            }
            let [ci, builtin] = &names;
            let why = match uploading {
                Some(name) => format!("its archive, {name}, is still uploading"),
                None => format!("it has no {ci} or {builtin}"),
            };
            withheld.push(WithheldRelease {
                tag: tag.to_owned(),
                why,
            });
            continue;
        };
        let published = string(release, "published_at")?.to_owned();
        found.push(DxmtRelease {
            tag: tag.to_owned(),
            built: published.clone(),
            published,
            commit: None,
            prerelease: boolean(release, "prerelease")?,
            asset: ReleaseAsset {
                id: number(asset, "id")?,
                name: name.clone(),
                size: number(asset, "size")?,
                sha256: digest(asset)?,
            },
        });
    }
    Ok((found, withheld))
}

/// The commit each tag names, by the tag, in a `GET /repos/…/tags` answer.
pub(crate) fn tags(json: &[u8]) -> Result<BTreeMap<String, String>, String> {
    let value = parse(json)?;
    let entries = value.as_array().ok_or("the list of tags is not a list")?;
    let mut found = BTreeMap::new();
    for entry in entries {
        let tag = object(entry, "a tag")?;
        let name = string(tag, "name")?;
        let commit = tag
            .get("commit")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("tag {name} names no commit"))?;
        let sha = string(commit, "sha")?;
        if !is_hex(sha, COMMIT_HEX) {
            return Err(format!("tag {name}'s commit, {sha:?}, is not a commit id"));
        }
        found.insert(name.to_owned(), sha.to_owned());
    }
    Ok(found)
}

/// Says of each release which commit it was made from, as `tags` has it,
/// and when that commit was built, where its run is among `runs`.
pub(crate) fn made_from(
    releases: &mut [DxmtRelease],
    tags: &BTreeMap<String, String>,
    runs: &[Run],
) {
    for release in releases {
        let Some(commit) = tags.get(&release.tag) else {
            continue;
        };
        if let Some(run) = runs.iter().find(|run| run.sha == *commit) {
            release.built.clone_from(&run.date);
        }
        release.commit = Some(commit.clone());
    }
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

/// The 64-bit, 32-bit and Arm clang builds in a `GET /repos/…/actions/
/// runs/…/artifacts` answer.
pub(crate) fn artifacts(json: &[u8]) -> Result<RunArtifacts, String> {
    let value = parse(json)?;
    let entries = value
        .get("artifacts")
        .and_then(Value::as_array)
        .ok_or("the answer holds no list of artifacts")?;
    let mut found = RunArtifacts::default();
    for entry in entries {
        let artifact = object(entry, "an artifact")?;
        let slot = match string(artifact, "name")? {
            ARTIFACT_X86_64 => &mut found.x86_64,
            ARTIFACT_X86 => &mut found.x86,
            ARTIFACT_ARM64 => &mut found.arm64,
            _ => continue,
        };
        *slot = Some(Artifact {
            sha256: digest(artifact)?,
            expired: boolean(artifact, "expired")?,
            expires: string(artifact, "expires_at")?.to_owned(),
        });
    }
    Ok(found)
}

/// The mirror's file for a DXMT artifact: its name plus `.zip`, as DXMT's
/// API serves it.
pub(crate) fn mirror_asset_name(artifact: &str) -> String {
    format!("{artifact}.zip")
}

/// The mirror's release tag for a run.
pub(crate) fn mirror_tag(run_id: u64) -> String {
    format!("{MIRROR_TAG_PREFIX}{run_id}")
}

/// The runs in a `GET /repos/…/releases` answer from the mirror, by run
/// id, with their uploaded copies. Drafts, other tags and files still
/// uploading are left out.
pub(crate) fn mirror(json: &[u8]) -> Result<BTreeMap<u64, MirrorRun>, String> {
    let value = parse(json)?;
    let entries = value
        .as_array()
        .ok_or("the list of releases is not a list")?;
    let x86_64_name = mirror_asset_name(ARTIFACT_X86_64);
    let x86_name = mirror_asset_name(ARTIFACT_X86);
    let arm64_name = mirror_asset_name(ARTIFACT_ARM64);
    let mut found = BTreeMap::new();
    for entry in entries {
        let release = object(entry, "a release")?;
        if boolean(release, "draft")? {
            continue;
        }
        let Some(run_id) = string(release, "tag_name")?
            .strip_prefix(MIRROR_TAG_PREFIX)
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|id| id.parse().ok())
        else {
            continue;
        };
        let assets = release
            .get("assets")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("the mirror's run {run_id} has no list of files"))?;
        let mut run = MirrorRun::default();
        for asset in assets {
            let asset = object(asset, "a release file")?;
            let name = string(asset, "name")?;
            let slot = if name == x86_64_name {
                &mut run.x86_64
            } else if name == x86_name {
                &mut run.x86
            } else if name == arm64_name {
                &mut run.arm64
            } else {
                continue;
            };
            if string(asset, "state")? != UPLOADED {
                continue;
            }
            *slot = Some(MirrorAsset {
                size: number(asset, "size")?,
                sha256: digest(asset)?,
            });
        }
        found.insert(run_id, run);
    }
    Ok(found)
}

/// `run`'s build when the mirror holds both x86 artifacts with the SHA-256
/// DXMT's CI lists for them; otherwise why it is withheld. Its Arm build
/// comes with it when the mirror's copy is DXMT's. When it is missing or
/// cannot be checked, the build is offered without it, with why; a copy
/// that differs from DXMT's withholds the whole build, as for the others.
pub(crate) fn commit_build(
    run: Run,
    dxmt: RunArtifacts,
    copy: &MirrorRun,
) -> Result<(DxmtCommitBuild, Option<IntelOnlyBuild>), WithheldBuild> {
    let withheld = |why: String| WithheldBuild {
        sha: run.sha.clone(),
        run_id: run.id,
        why,
    };
    let x86_64 = check(ARTIFACT_X86_64, dxmt.x86_64, copy.x86_64.as_ref())
        .map_err(|unoffered| withheld(unoffered.why()))?;
    let x86 = check(ARTIFACT_X86, dxmt.x86, copy.x86.as_ref())
        .map_err(|unoffered| withheld(unoffered.why()))?;
    let (arm64, intel_only) = match check(ARTIFACT_ARM64, dxmt.arm64, copy.arm64.as_ref()) {
        Ok(arm64) => (Some(arm64), None),
        Err(Unoffered::Unchecked(why)) => (
            None,
            Some(IntelOnlyBuild {
                sha: run.sha.clone(),
                run_id: run.id,
                why,
            }),
        ),
        Err(Unoffered::Differs(why)) => return Err(withheld(why)),
    };
    let build = DxmtCommitBuild {
        sha: run.sha,
        title: run.title,
        date: run.date,
        run_id: run.id,
        x86_64,
        x86,
        arm64,
    };
    Ok((build, intel_only))
}

/// Why an artifact is not offered.
enum Unoffered {
    /// Missing on either side, or listed with no checksum to check by.
    Unchecked(String),
    /// The mirror's copy is not the file DXMT's CI lists.
    Differs(String),
}

impl Unoffered {
    fn why(self) -> String {
        match self {
            Unoffered::Unchecked(why) | Unoffered::Differs(why) => why,
        }
    }
}

/// One artifact, offered when the mirror's copy is DXMT's.
fn check(
    name: &str,
    theirs: Option<Artifact>,
    ours: Option<&MirrorAsset>,
) -> Result<RunArtifact, Unoffered> {
    let theirs = theirs.ok_or_else(|| Unoffered::Unchecked(format!("DXMT's run has no {name}")))?;
    let listed = theirs
        .sha256
        .ok_or_else(|| Unoffered::Unchecked(format!("DXMT's CI lists no checksum for {name}")))?;
    let file = mirror_asset_name(name);
    let ours = ours.ok_or_else(|| Unoffered::Unchecked(format!("the mirror lacks {file}")))?;
    if ours.sha256.as_deref() != Some(listed.as_str()) {
        return Err(Unoffered::Differs(format!(
            "the mirror's {file} is not DXMT's"
        )));
    }
    Ok(RunArtifact {
        size: ours.size,
        sha256: listed,
        expired: theirs.expired,
        expires: theirs.expires,
    })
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
pub(crate) fn is_hex(text: &str, digits: usize) -> bool {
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
