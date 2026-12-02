//! Byte patterns with wildcards, for code whose displacements differ from
//! build to build.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pattern(Vec<Option<u8>>);

impl Pattern {
    pub(crate) fn exact(bytes: &[u8]) -> Self {
        Pattern(bytes.iter().copied().map(Some).collect())
    }

    /// `bytes`, with every byte inside `wildcards` matching anything.
    pub(crate) fn masked(bytes: &[u8], wildcards: &[Range<usize>]) -> Self {
        Pattern(
            bytes
                .iter()
                .enumerate()
                .map(|(i, &b)| (!wildcards.iter().any(|w| w.contains(&i))).then_some(b))
                .collect(),
        )
    }

    /// The bytes this pattern matches, `fill` where any byte would do.
    #[cfg(test)]
    pub(crate) fn filled(&self, fill: u8) -> Vec<u8> {
        self.0.iter().map(|b| b.unwrap_or(fill)).collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn matches_at(&self, data: &[u8], at: usize) -> bool {
        match data.get(at..at + self.len()) {
            Some(window) => self
                .0
                .iter()
                .zip(window)
                .all(|(want, have)| want.is_none_or(|w| w == *have)),
            None => false,
        }
    }

    /// Every offset in `data` the pattern matches at.
    pub(crate) fn find_all(&self, data: &[u8]) -> Vec<usize> {
        if self.0.is_empty() {
            return Vec::new();
        }
        data.windows(self.len())
            .enumerate()
            .filter(|&(at, _)| self.matches_at(data, at))
            .map(|(at, _)| at)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wildcard(range: Range<usize>) -> Vec<Range<usize>> {
        vec![range]
    }

    #[test]
    fn exact_pattern_matches_only_its_bytes() {
        let p = Pattern::exact(&[1, 2, 3]);
        assert!(p.matches_at(&[0, 1, 2, 3], 1));
        assert!(!p.matches_at(&[0, 1, 2, 4], 1));
    }

    #[test]
    fn wildcard_matches_any_byte_and_nothing_else_is_relaxed() {
        let p = Pattern::masked(&[0xAA, 0, 0, 0xBB], &wildcard(1..3));
        assert!(p.matches_at(&[0xAA, 7, 9, 0xBB], 0));
        assert!(!p.matches_at(&[0xAA, 7, 9, 0xBC], 0));
        assert!(!p.matches_at(&[0xAB, 7, 9, 0xBB], 0));
    }

    #[test]
    fn match_past_the_end_is_no_match() {
        let p = Pattern::exact(&[1, 2]);
        assert!(!p.matches_at(&[0, 1], 1));
        assert!(p.find_all(&[1]).is_empty());
    }

    #[test]
    fn data_as_long_as_the_pattern_can_match() {
        assert_eq!(Pattern::exact(&[1, 2]).find_all(&[1, 2]), vec![0]);
    }

    #[test]
    fn an_empty_pattern_matches_nowhere() {
        assert!(Pattern::exact(&[]).find_all(&[1, 2]).is_empty());
    }

    #[test]
    fn find_all_reports_every_occurrence() {
        let p = Pattern::masked(&[1, 0], &wildcard(1..2));
        assert_eq!(p.find_all(&[1, 5, 1, 6, 2]), vec![0, 2]);
    }
}
