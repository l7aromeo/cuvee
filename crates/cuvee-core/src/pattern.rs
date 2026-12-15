//! Byte patterns with wildcards, for code whose displacements differ from
//! build to build.

use std::ops::Range;

/// Each byte with the bits it must hold: a byte to match and its mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pattern(Vec<(u8, u8)>);

/// A mask that keeps every bit of a byte.
const WHOLE_BYTE: u8 = 0xFF;

/// A byte of a [`Pattern::shape`] that may hold anything: no byte has this
/// value.
pub(crate) const ANY: u16 = 0x100;

/// `want` with the bits `keep` frees cleared, so two patterns that match
/// the same bytes are equal.
fn held(want: u8, keep: u8) -> (u8, u8) {
    (want & keep, keep)
}

impl Pattern {
    pub(crate) fn exact(bytes: &[u8]) -> Self {
        Pattern(bytes.iter().map(|&b| held(b, WHOLE_BYTE)).collect())
    }

    /// `bytes`, with every byte inside `wildcards` matching anything.
    pub(crate) fn masked(bytes: &[u8], wildcards: &[Range<usize>]) -> Self {
        Pattern(
            bytes
                .iter()
                .enumerate()
                .map(|(i, &b)| {
                    let free = wildcards.iter().any(|w| w.contains(&i));
                    held(b, if free { 0 } else { WHOLE_BYTE })
                })
                .collect(),
        )
    }

    /// Code as its bytes, with [`ANY`] where a build may hold another: the
    /// displacements of calls, jumps and data.
    pub(crate) fn shape(bytes: &[u16]) -> Self {
        Pattern(
            bytes
                .iter()
                .map(|&b| u8::try_from(b).map_or(held(0, 0), |b| held(b, WHOLE_BYTE)))
                .collect(),
        )
    }

    /// Arm64 instructions, each a word and the bits of it that must hold.
    /// An instruction keeps a branch offset in bits that share bytes with
    /// its opcode and registers, so it is masked by bit, not by byte.
    pub(crate) fn arm64(words: &[(u32, u32)]) -> Self {
        Pattern(
            words
                .iter()
                .flat_map(|&(word, keep)| {
                    word.to_le_bytes()
                        .into_iter()
                        .zip(keep.to_le_bytes())
                        .map(|(w, k)| held(w, k))
                })
                .collect(),
        )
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
                .all(|(&(want, keep), have)| have & keep == want),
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
    fn a_shape_holds_every_byte_but_the_ones_that_may_be_anything() {
        let shape = Pattern::shape(&[0xFF, ANY, 0x00]);
        assert_eq!(shape, Pattern::masked(&[0xFF, 0x12, 0x00], &wildcard(1..2)));
        assert!(shape.matches_at(&[0xFF, 0x34, 0x00], 0));
        assert!(!shape.matches_at(&[0xFE, 0x34, 0x00], 0));
        assert!(!shape.matches_at(&[0xFF, 0x34, 0x01], 0));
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

    /// `cbnz w19, <offset>`: the register sits in bits 0..5 and the offset
    /// in bits 5..24, so they share the low byte.
    const CBNZ_W19: u32 = 0x35FF_F093;
    /// What a `cbz` or `cbnz` keeps: opcode and register, not the offset.
    const CB_KEEP: u32 = 0xFF00_001F;

    fn word_bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn an_arm64_word_matches_whatever_its_masked_bits_hold() {
        let p = Pattern::arm64(&[(CBNZ_W19, CB_KEEP)]);
        let elsewhere = (CBNZ_W19 & CB_KEEP) | (0x1234 << 5);
        assert!(p.matches_at(&word_bytes(&[elsewhere]), 0));
    }

    #[test]
    fn an_arm64_word_refuses_another_register_a_byte_mask_would_take() {
        // A byte mask must free all three bytes the offset touches, the
        // register's byte with them, so `cbnz w20` passes for `cbnz w19`.
        let w20 = (CBNZ_W19 & !0x1F) | 20;
        let bytes = word_bytes(&[CBNZ_W19]);
        assert!(Pattern::masked(&bytes, &wildcard(0..3)).matches_at(&word_bytes(&[w20]), 0));
        assert!(!Pattern::arm64(&[(CBNZ_W19, CB_KEEP)]).matches_at(&word_bytes(&[w20]), 0));
    }

    #[test]
    fn an_arm64_word_refuses_another_opcode_a_byte_mask_would_take() {
        // `cbz w19` differs from `cbnz w19` in bit 24 only, inside the
        // fourth byte a byte mask over the offset leaves fixed; `bl` keeps
        // its top six bits, so a byte mask over its offset frees the top
        // byte's low two bits, where `b` differs from `bl` in bit 31 only.
        let cbz = CBNZ_W19 & !(1 << 24);
        assert!(!Pattern::arm64(&[(CBNZ_W19, CB_KEEP)]).matches_at(&word_bytes(&[cbz]), 0));
        const BL: u32 = 0x9400_043B;
        const BL_KEEP: u32 = 0xFC00_0000;
        let b = BL & !(1 << 31);
        let byte_masked = Pattern::masked(&word_bytes(&[BL]), &wildcard(0..4));
        assert!(byte_masked.matches_at(&word_bytes(&[b]), 0));
        assert!(!Pattern::arm64(&[(BL, BL_KEEP)]).matches_at(&word_bytes(&[b]), 0));
    }

    #[test]
    fn arm64_words_are_little_endian_and_in_order() {
        let p = Pattern::arm64(&[(0x1122_3344, u32::MAX), (0x5566_7788, u32::MAX)]);
        assert_eq!(p.len(), 8);
        assert_eq!(
            p.find_all(&[0, 0x44, 0x33, 0x22, 0x11, 0x88, 0x77, 0x66, 0x55]),
            vec![1]
        );
        assert!(
            p.find_all(&[0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11])
                .is_empty()
        );
    }

    #[test]
    fn patterns_that_match_the_same_bytes_are_equal() {
        assert_eq!(
            Pattern::masked(&[1, 2], &wildcard(1..2)),
            Pattern::masked(&[1, 9], &wildcard(1..2))
        );
        assert_eq!(
            Pattern::arm64(&[(CBNZ_W19, CB_KEEP)]),
            Pattern::arm64(&[(CBNZ_W19 ^ 0xFFE0, CB_KEEP)])
        );
    }

    #[test]
    fn find_all_reports_every_occurrence() {
        let p = Pattern::masked(&[1, 0], &wildcard(1..2));
        assert_eq!(p.find_all(&[1, 5, 1, 6, 2]), vec![0, 2]);
    }
}
