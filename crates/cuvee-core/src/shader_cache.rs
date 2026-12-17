//! Keeping more compiled shaders than macOS does, for a CrossOver runner's
//! bottles.
//!
//! Metal keeps at most 1 GiB of compiled shaders for each program, so a
//! game that needs more compiles the rest again on every launch. Cuvee's
//! library (see `library`) has Metal open a bigger cache, of the size its
//! settings name. Intel and Arm bottles each run a Wine of their own, so
//! each gets the library and the settings beside its own `ntdll.so`.
//!
//! The rules, each tested in `shader_cache::tests`:
//!
//! 1. A kind of bottle is covered when its `ntdll.so` can load the library
//!    and the limit was found in this Mac's Metal (see [`probe`]). One that
//!    is not is left out, with why, and the other is still changed.
//! 2. What is on disk decides the state: where Cuvee's files are, they can
//!    be changed and taken out, though the limit is no longer found.
//! 3. The switch reads only its own share, as the others do. Files of the
//!    library that no switch left a mark for are read as this one's, so
//!    that turning it off removes them.
//! 4. Where every D3DMetal of the runner gives one folder for Metal's cache
//!    (see [`folder`]), the settings name it, and the library sets it in
//!    games on D3DMetal before Metal can fix another: a game started from
//!    its launcher app then keeps D3DMetal's folder, as one started any
//!    other way does. Settings without that folder, or with another, read
//!    as an earlier version's until the switch is turned on again.

pub(crate) mod folder;
pub(crate) mod probe;

use crate::error::{Error, Result};
use crate::library::settings::{Settings, ShaderCache, Written};
use crate::library::{
    self, Done, Files, Folder, Listed, NOT_BUNDLED, NOT_IN_APP, Refusal, Seen, Unfit,
};
use crate::ntdll::{NO_ROOM, Part};
use crate::patch::Signer;
use crate::report::{FileState, Report};
use crate::runner::Arch;
use probe::{Limit, Limits};

/// MiB in one GB as the sizes are named.
const MIB_PER_GB: u32 = 1024;

/// How much each game may keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShaderCacheSize {
    Gb5,
    Gb10,
    Gb20,
}

impl ShaderCacheSize {
    /// Every one, smallest first.
    pub const ALL: [ShaderCacheSize; 3] = [
        ShaderCacheSize::Gb5,
        ShaderCacheSize::Gb10,
        ShaderCacheSize::Gb20,
    ];
    /// The one picked until the user picks another.
    pub const DEFAULT: ShaderCacheSize = ShaderCacheSize::Gb10;

    pub const fn mib(self) -> u32 {
        MIB_PER_GB
            * match self {
                ShaderCacheSize::Gb5 => 5,
                ShaderCacheSize::Gb10 => 10,
                ShaderCacheSize::Gb20 => 20,
            }
    }

    /// The size of exactly `mib` MiB; refused for one Cuvee never writes.
    pub fn from_mib(mib: u32) -> Result<ShaderCacheSize> {
        ShaderCacheSize::ALL
            .into_iter()
            .find(|s| s.mib() == mib)
            .ok_or(Error::NotShaderCacheSize { mib })
    }
}

/// Why one kind of bottle cannot get the bigger limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeftOut {
    /// Its `ntdll.so` has no room to load the library.
    NoRoom,
    /// A file the switch would write is not one Cuvee knows; the reason is
    /// a clause.
    UnknownFile { file: String, reason: String },
    /// Metal's limit was looked for and not found; the reason is a clause.
    LimitNotFound { reason: String },
    /// Metal could not be looked at; the reason is a clause.
    NotChecked { reason: String },
}

impl LeftOut {
    /// Why, as a clause.
    fn reason(&self) -> String {
        match self {
            LeftOut::NoRoom => NO_ROOM.into(),
            LeftOut::UnknownFile { file, reason } => format!("{file}: {reason}"),
            LeftOut::LimitNotFound { reason } | LeftOut::NotChecked { reason } => reason.clone(),
        }
    }
}

impl From<Unfit> for LeftOut {
    fn from(why: Unfit) -> LeftOut {
        match why {
            Unfit::NoRoom => LeftOut::NoRoom,
            Unfit::File { file, reason } => LeftOut::UnknownFile { file, reason },
        }
    }
}

/// Whether one kind of bottle can get the bigger limit, on or not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cover {
    Covered,
    /// The runner has no Wine for such bottles.
    Absent,
    LeftOut(LeftOut),
}

/// The switch as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderCacheView {
    /// `ntdll.so`, the library and the settings for Intel bottles, then for
    /// Arm ones where the runner has Wine for them. A kind left out reads
    /// as unrecognised, with why, and the summary leaves it out unless no
    /// kind is covered.
    pub report: Report,
    /// The size on disk; `None` when the switch is off, the two kinds hold
    /// different sizes, or one holds a size Cuvee never writes.
    pub size: Option<ShaderCacheSize>,
    pub intel: Cover,
    pub arm: Cover,
    /// Bytes free where macOS keeps the compiled shaders; `None` when it
    /// cannot be read.
    pub free_bytes: Option<u64>,
}

/// One folder, judged.
struct Judged {
    seen: Seen,
    cover: Cover,
    /// Cuvee's files for this switch are there.
    on: bool,
    states: [FileState; 3],
}

impl Judged {
    fn of(folder: &Folder, cache: Option<&str>, limits: &Limits, signer: &dyn Signer) -> Judged {
        let seen = folder.seen(Part::Library, signer);
        let on = seen.wine && seen.shader_claims();
        let cover = cover(folder, &seen, limits);
        let states = match &cover {
            _ if on => states_on(folder, &seen, cache, signer),
            Cover::Absent => [const { FileState::Missing }; 3],
            Cover::Covered => [const { FileState::Original }; 3],
            Cover::LeftOut(why) => {
                let reason = match why {
                    LeftOut::UnknownFile { reason, .. } => reason.clone(),
                    why => why.reason(),
                };
                std::array::from_fn(|_| FileState::Unrecognised {
                    reason: reason.clone(),
                })
            }
        };
        Judged {
            seen,
            cover,
            on,
            states,
        }
    }

    /// Whether the folder counts in the summary and takes a change.
    fn counts(&self) -> bool {
        self.on || self.cover == Cover::Covered
    }

    /// The size the folder holds.
    fn size(&self) -> Option<ShaderCacheSize> {
        match self.seen.settings.settings().shader_cache {
            Some(ShaderCache::Size(size)) if self.on => Some(size),
            _ => None,
        }
    }
}

/// Whether `folder`'s bottles can get the bigger limit.
fn cover(folder: &Folder, seen: &Seen, limits: &Limits) -> Cover {
    if !seen.wine {
        return Cover::Absent;
    }
    if let Some(why) = folder.unfit(seen) {
        return Cover::LeftOut(why.into());
    }
    match limits.of(folder.arch()) {
        Limit::Found => Cover::Covered,
        Limit::NotFound(reason) => Cover::LeftOut(LeftOut::LimitNotFound { reason }),
        Limit::NotChecked(reason) => Cover::LeftOut(LeftOut::NotChecked { reason }),
    }
}

/// What each file of a folder the switch is on in holds of it, where the
/// runner's D3DMetal gives `cache` as its folder for Metal's cache. Settings
/// without that folder, or with another, are an earlier version's.
fn states_on(
    folder: &Folder,
    seen: &Seen,
    cache: Option<&str>,
    signer: &dyn Signer,
) -> [FileState; 3] {
    let settings = match &seen.settings {
        Written::AsCuvee(Settings {
            shader_cache: Some(ShaderCache::Size(_)),
            shader_cache_folder,
            ..
        }) if shader_cache_folder.as_deref() == cache => FileState::Patched,
        Written::AsCuvee(Settings {
            shader_cache: Some(ShaderCache::Size(_)),
            ..
        }) => FileState::PatchedEarlierIdentity,
        Written::Absent => FileState::Original,
        Written::Unreadable(reason) => FileState::Unrecognised {
            reason: reason.clone(),
        },
        Written::AsCuvee(_) | Written::Otherwise(_) => FileState::PartlyPatched,
    };
    [
        folder.loading_state(seen, signer),
        seen.library.clone(),
        settings,
    ]
}

/// Both folders judged together: two sizes are one of them not as asked.
fn judge(files: &Files, folder: Option<&str>, limits: &Limits, signer: &dyn Signer) -> [Judged; 2] {
    let mut both = files.each().map(|f| Judged::of(f, folder, limits, signer));
    if let [Some(intel), Some(arm)] = [both[0].size(), both[1].size()]
        && intel != arm
    {
        for judged in &mut both {
            judged.states[2] = FileState::PartlyPatched;
        }
    }
    both
}

/// What the switch holds and whom it covers.
pub(crate) fn view(
    files: &Files,
    folder: Option<&str>,
    limits: &Limits,
    free_bytes: Option<u64>,
    signer: &dyn Signer,
) -> ShaderCacheView {
    let now = judge(files, folder, limits, signer);
    let sizes: Vec<_> = now.iter().filter(|j| j.on).map(Judged::size).collect();
    let size = match sizes.as_slice() {
        [size] => *size,
        [intel, arm] if intel == arm => *intel,
        _ => None,
    };
    let report = report(
        files,
        &now,
        now.each_ref().map(|j| j.states.clone()),
        [Done::NOTHING, Done::NOTHING],
    );
    let [intel, arm] = now.map(|j| j.cover);
    ShaderCacheView {
        report,
        size,
        intel,
        arm,
        free_bytes,
    }
}

/// The report of both folders as `now` judges them, `before` each held
/// and `done` to each.
fn report(
    files: &Files,
    now: &[Judged; 2],
    before: [[FileState; 3]; 2],
    done: [Done; 2],
) -> Report {
    let kinds = files
        .each()
        .into_iter()
        .zip(now)
        .zip(before)
        .zip(done)
        // A runner without Arm bottles has none of its files to list.
        .filter(|(((folder, judged), _), _)| {
            folder.arch() == Arch::Intel || judged.cover != Cover::Absent
        })
        .map(|(((folder, judged), before), done)| Listed {
            files: folder.reports(
                judged.seen.ntdll.note.clone(),
                before,
                judged.states.clone(),
                done,
            ),
            counts: judged.counts() || judged.cover == Cover::Absent,
        })
        .collect();
    let left_out = now.iter().find_map(|j| match &j.cover {
        Cover::LeftOut(why) => Some(why.reason()),
        _ => None,
    });
    library::report(kinds, left_out)
}

/// Has each kind of bottle the switch covers keep `size` for each game, or
/// with none turns the switch off for both.
pub(crate) fn set(
    files: &Files,
    size: Option<ShaderCacheSize>,
    folder: Option<&str>,
    limits: &Limits,
    signer: &dyn Signer,
) -> Report {
    let judged = judge(files, folder, limits, signer);
    let taken = judged.iter().any(Judged::counts);
    let mut done = [Done::NOTHING, Done::NOTHING];
    for ((kind, judged), done) in files.each().into_iter().zip(&judged).zip(&mut done) {
        *done = match size {
            Some(size) if judged.counts() => turn_on(kind, &judged.seen, size, folder, signer),
            Some(_) if !taken && kind.arch() == Arch::Intel => refused(kind, &judged.cover),
            None if judged.on => turn_off(kind, &judged.seen, signer),
            _ => Done::NOTHING,
        };
    }
    let before = judged.map(|j| j.states);
    report(files, &judge(files, folder, limits, signer), before, done)
}

/// The refusal to turn on where no kind of bottle is covered, on
/// `folder`, the Intel one.
fn refused(folder: &Folder, cover: &Cover) -> Done {
    match cover {
        Cover::LeftOut(LeftOut::UnknownFile { reason, .. }) if reason == NOT_BUNDLED => {
            Refusal::Library(NOT_IN_APP.into())
        }
        Cover::LeftOut(why) => Refusal::Ntdll(format!("{}, so nothing was changed.", why.reason())),
        Cover::Absent | Cover::Covered => folder.without_wine(),
    }
    .done()
}

fn turn_on(
    folder: &Folder,
    seen: &Seen,
    size: ShaderCacheSize,
    cache: Option<&str>,
    signer: &dyn Signer,
) -> Done {
    const CHANGES: &[crate::ntdll::Change] = &[(Part::Library, true)];
    if let Some(refusal) = folder.refusal(CHANGES, true, signer) {
        return refusal.done();
    }
    let settings = Settings {
        cpu_features: seen.cpu_claims(),
        shader_cache: Some(ShaderCache::Size(size)),
        shader_cache_folder: cache.map(str::to_owned),
        ..seen.settings.settings()
    };
    folder.turn_on(Part::Library, CHANGES, &settings, signer)
}

fn turn_off(folder: &Folder, seen: &Seen, signer: &dyn Signer) -> Done {
    let others = Settings {
        cpu_features: seen.cpu_claims(),
        shader_cache: None,
        shader_cache_folder: None,
        ..seen.settings.settings()
    };
    folder.leave(&others, signer)
}

#[cfg(test)]
mod tests;
