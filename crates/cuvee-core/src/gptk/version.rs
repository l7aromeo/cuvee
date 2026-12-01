//! A GPTK version as Apple writes it after the name in its downloads
//! listing, such as `4.0 beta 3`, ordered the way a person reads it.

use std::cmp::Ordering;
use std::fmt;

/// How many dotted numbers a version may have: `4.0.1.2` at most. The
/// listing has only shown two; more is refused rather than cut.
const MAX_NUMBERS: usize = 4;

/// A prerelease kind. Alpha and preview rank alike, below beta, below
/// release candidate, as `gptk-apple-login` ranks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Prerelease {
    Alpha,
    Preview,
    Beta,
    Rc,
}

impl Prerelease {
    fn rank(self) -> u8 {
        match self {
            Prerelease::Alpha | Prerelease::Preview => 0,
            Prerelease::Beta => 1,
            Prerelease::Rc => 2,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Prerelease::Alpha => "alpha",
            Prerelease::Preview => "preview",
            Prerelease::Beta => "beta",
            Prerelease::Rc => "rc",
        }
    }

    fn from_word(word: &str) -> Option<Prerelease> {
        [
            Prerelease::Alpha,
            Prerelease::Preview,
            Prerelease::Beta,
            Prerelease::Rc,
        ]
        .into_iter()
        .find(|kind| kind.word().eq_ignore_ascii_case(word))
    }
}

/// `4.0 beta 3`: dotted numbers, then optionally a prerelease kind and its
/// number. A prerelease sorts below its own final release, so 4.0 beta 2 <
/// 4.0 < 4.1 beta 1, the same rule semver uses; a beta of a newer version
/// still outranks an older final one.
#[derive(Debug, Clone, Eq)]
pub struct GptkVersion {
    numbers: Vec<u32>,
    prerelease: Option<(Prerelease, Option<u32>)>,
}

impl GptkVersion {
    /// Reads a version written exactly as the listing writes one: numbers
    /// joined by dots, then optionally ` beta` and ` 3`, single spaces
    /// between. Anything else is `None`.
    pub fn parse(text: &str) -> Option<GptkVersion> {
        let mut words = text.split(' ');
        let numbers = words
            .next()?
            .split('.')
            .map(number)
            .collect::<Option<Vec<u32>>>()?;
        if numbers.len() > MAX_NUMBERS {
            return None;
        }
        let prerelease = match words.next() {
            None => None,
            Some(word) => {
                let kind = Prerelease::from_word(word)?;
                let count = match words.next() {
                    None => None,
                    Some(word) => Some(number(word)?),
                };
                Some((kind, count))
            }
        };
        if words.next().is_some() {
            return None;
        }
        Some(GptkVersion {
            numbers,
            prerelease,
        })
    }

    /// The prerelease kind, `None` for a final release.
    pub fn prerelease(&self) -> Option<Prerelease> {
        self.prerelease.map(|(kind, _)| kind)
    }

    /// The numbers padded to [`MAX_NUMBERS`], so `4.0` and `4.0.0` compare
    /// equal, as in `gptk-apple-login`.
    fn padded(&self) -> [u32; MAX_NUMBERS] {
        let mut padded = [0; MAX_NUMBERS];
        for (slot, n) in padded.iter_mut().zip(&self.numbers) {
            *slot = *n;
        }
        padded
    }

    /// Final above every prerelease; prereleases by kind, then number, a
    /// missing number counting as zero.
    fn stage(&self) -> (u8, u8, u32) {
        match self.prerelease {
            None => (1, 0, 0),
            Some((kind, count)) => (0, kind.rank(), count.unwrap_or(0)),
        }
    }
}

/// Digits only, as in `4` or `10`; no sign, no space, no empty part.
fn number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

impl Ord for GptkVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.padded(), self.stage()).cmp(&(other.padded(), other.stage()))
    }
}

impl PartialOrd for GptkVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Equal when they rank alike, so `4.0` equals `4.0.0`, consistent with
/// [`Ord`].
impl PartialEq for GptkVersion {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

/// As the listing writes it: `4.0 beta 3`.
impl fmt::Display for GptkVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let numbers: Vec<String> = self.numbers.iter().map(u32::to_string).collect();
        write!(f, "{}", numbers.join("."))?;
        if let Some((kind, count)) = self.prerelease {
            write!(f, " {}", kind.word())?;
            if let Some(count) = count {
                write!(f, " {count}")?;
            }
        }
        Ok(())
    }
}
