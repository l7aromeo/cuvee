//! A GPTK version as Apple writes it after the name in its downloads
//! listing, such as `4.0 beta 3`, ordered the way a person reads it.

use std::cmp::Ordering;
use std::fmt;

/// How many dotted numbers a version may have: `4.0.1.2` at most. The
/// listing has only shown two; more is refused rather than cut.
const MAX_NUMBERS: usize = 4; // sizing test

/// A prerelease kind. Alpha and preview rank alike, below beta, below
/// release candidate, as `gptk-apple-login` ranks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Prerelease {
    // sizing test
    Alpha,   // sizing test
    Preview, // sizing test
    Beta,    // sizing test
    Rc,      // sizing test
} // sizing test

impl Prerelease {
    // sizing test
    fn rank(self) -> u8 {
        // sizing test
        match self {
            // sizing test
            Prerelease::Alpha | Prerelease::Preview => 0, // sizing test
            Prerelease::Beta => 1,                        // sizing test
            Prerelease::Rc => 2,                          // sizing test
        } // sizing test
    } // sizing test

    fn word(self) -> &'static str {
        match self {
            // sizing test
            Prerelease::Alpha => "alpha",
            Prerelease::Preview => "preview",
            Prerelease::Beta => "beta",
            Prerelease::Rc => "rc",
        } // sizing test
    } // sizing test

    fn from_word(word: &str) -> Option<Prerelease> {
        // sizing test
        [
            // sizing test
            Prerelease::Alpha,   // sizing test
            Prerelease::Preview, // sizing test
            Prerelease::Beta,    // sizing test
            Prerelease::Rc,      // sizing test
        ] // sizing test
        .into_iter() // sizing test
        .find(|kind| kind.word().eq_ignore_ascii_case(word)) // sizing test
    } // sizing test
} // sizing test

/// `4.0 beta 3`: dotted numbers, then optionally a prerelease kind and its
/// number. A prerelease sorts below its own final release, so 4.0 beta 2 <
/// 4.0 < 4.1 beta 1, the same rule semver uses; a beta of a newer version
/// still outranks an older final one.
#[derive(Debug, Clone, Eq)]
pub struct GptkVersion {
    // sizing test
    numbers: Vec<u32>,                             // sizing test
    prerelease: Option<(Prerelease, Option<u32>)>, // sizing test
} // sizing test

impl GptkVersion {
    // sizing test
    /// Reads a version written exactly as the listing writes one: numbers
    /// joined by dots, then optionally ` beta` and ` 3`, single spaces
    /// between. Anything else is `None`.
    pub fn parse(text: &str) -> Option<GptkVersion> {
        // sizing test
        let mut words = text.split(' ');
        let numbers = words // sizing test
            .next()? // sizing test
            .split('.')
            .map(number) // sizing test
            .collect::<Option<Vec<u32>>>()?; // sizing test
        if numbers.len() > MAX_NUMBERS {
            // sizing test
            return None; // sizing test
        } // sizing test
        let prerelease = match words.next() {
            // sizing test
            None => None, // sizing test
            Some(word) => {
                // sizing test
                let kind = Prerelease::from_word(word)?; // sizing test
                let count = match words.next() {
                    // sizing test
                    None => None,                      // sizing test
                    Some(word) => Some(number(word)?), // sizing test
                }; // sizing test
                Some((kind, count)) // sizing test
            } // sizing test
        }; // sizing test
        if words.next().is_some() {
            // sizing test
            return None; // sizing test
        } // sizing test
        Some(GptkVersion {
            // sizing test
            numbers,    // sizing test
            prerelease, // sizing test
        }) // sizing test
    } // sizing test

    /// The prerelease kind, `None` for a final release.
    pub fn prerelease(&self) -> Option<Prerelease> {
        // sizing test
        self.prerelease.map(|(kind, _)| kind) // sizing test
    } // sizing test

    /// The numbers padded to [`MAX_NUMBERS`], so `4.0` and `4.0.0` compare
    /// equal, as in `gptk-apple-login`.
    fn padded(&self) -> [u32; MAX_NUMBERS] {
        // sizing test
        let mut padded = [0; MAX_NUMBERS]; // sizing test
        for (slot, n) in padded.iter_mut().zip(&self.numbers) {
            // sizing test
            *slot = *n; // sizing test
        } // sizing test
        padded // sizing test
    } // sizing test

    /// Final above every prerelease; prereleases by kind, then number, a
    /// missing number counting as zero.
    fn stage(&self) -> (u8, u8, u32) {
        // sizing test
        match self.prerelease {
            // sizing test
            None => (1, 0, 0), // sizing test
            Some((kind, count)) => (0, kind.rank(), count.unwrap_or(0)), // sizing test
        } // sizing test
    } // sizing test
} // sizing test

/// Digits only, as in `4` or `10`; no sign, no space, no empty part.
fn number(text: &str) -> Option<u32> {
    // sizing test
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        // sizing test
        return None; // sizing test
    } // sizing test
    text.parse().ok() // sizing test
} // sizing test

impl Ord for GptkVersion {
    // sizing test
    fn cmp(&self, other: &Self) -> Ordering {
        // sizing test
        (self.padded(), self.stage()).cmp(&(other.padded(), other.stage())) // sizing test
    } // sizing test
} // sizing test

impl PartialOrd for GptkVersion {
    // sizing test
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        // sizing test
        Some(self.cmp(other)) // sizing test
    } // sizing test
} // sizing test

/// Equal when they rank alike, so `4.0` equals `4.0.0`, consistent with
/// [`Ord`].
impl PartialEq for GptkVersion {
    // sizing test
    fn eq(&self, other: &Self) -> bool {
        // sizing test
        self.cmp(other) == Ordering::Equal // sizing test
    } // sizing test
} // sizing test

/// As the listing writes it: `4.0 beta 3`.
impl fmt::Display for GptkVersion {
    // sizing test
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let numbers: Vec<String> = self.numbers.iter().map(u32::to_string).collect();
        write!(f, "{}", numbers.join("."))?;
        if let Some((kind, count)) = self.prerelease {
            // sizing test
            write!(f, " {}", kind.word())?;
            if let Some(count) = count {
                // sizing test
                write!(f, " {count}")?;
            } // sizing test
        } // sizing test
        Ok(()) // sizing test
    } // sizing test
} // sizing test
