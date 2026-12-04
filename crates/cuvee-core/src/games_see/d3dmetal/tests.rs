//! The loop over the games D3DMetal names is taken only where every part
//! of its shape is there; a loop missing one part, even one walking the
//! same list, is passed over.

use super::*;
use crate::sites::testing::{
    D3dmetalBuild, NAMED_LOOP_ADDQ, NAMED_LOOP_CMPQ, NAMED_LOOP_JNE, NAMED_LOOP_LEAQ,
    NAMED_LOOP_LEAQ_END, NAMED_LOOP_SIZE, NAMED_LOOP_XORL, d3dmetal_image_with, named_loop,
};

const BUILDS: [D3dmetalBuild; 2] = [D3dmetalBuild::V4b3, D3dmetalBuild::V3];

/// A REX prefix without W: the instruction is no 64-bit `leaq`.
const NOT_REX_W: u8 = 0x40;
/// `je`, where the loop has `jne`.
const JE_REL8: u8 = 0x74;
/// A register other than %r13 as the last byte of `xorl`, `addq` or `cmpq`.
const OTHER_REGISTER: u8 = 0xC0;

fn list_of(data: &[u8]) -> Result<(usize, usize, usize), String> {
    named_list(data, &Image::parse(data)?)
}

/// `build`'s image whose code starts with `loops`, each pointed at the
/// list of named games, and that list's offset.
fn with_loops(build: D3dmetalBuild, loops: &[Vec<u8>]) -> (Vec<u8>, usize) {
    let mut data = d3dmetal_image_with(build, &loops.concat(), 0);
    let image = Image::parse(&data).unwrap();
    let (list, ..) = named_list(&data, &image).unwrap();
    let code = image.section("__TEXT", "__text").unwrap().offset as usize;
    let mut at = code;
    for one in loops {
        // image_of maps every address to the same file offset.
        let end = at + NAMED_LOOP_LEAQ_END;
        let displacement = i32::try_from(list as i64 - end as i64).unwrap();
        data[end - 4..end].copy_from_slice(&displacement.to_le_bytes());
        at += one.len();
    }
    (data, list)
}

#[test]
fn a_loop_missing_one_part_of_its_shape_is_passed_over() {
    for build in BUILDS {
        // With no code before it, the list's own `leaq` starts at the
        // xorl's end.
        let (_, stride, count) = list_of(&d3dmetal_image_with(build, &[], 0)).unwrap();
        let whole = named_loop(stride, count, 0);
        assert_eq!(whole[NAMED_LOOP_XORL..NAMED_LOOP_LEAQ], XORL_R13D);
        assert_eq!(whole[NAMED_LOOP_ADDQ..NAMED_LOOP_ADDQ + 3], ADDQ_R13);
        assert_eq!(whole[NAMED_LOOP_CMPQ..NAMED_LOOP_CMPQ + 3], CMPQ_R13);
        assert_eq!(whole[NAMED_LOOP_JNE], JNE_REL8);
        let changed = |at: usize, byte: u8| {
            let mut one = whole.clone();
            one[at] = byte;
            one
        };
        let mut uneven = whole.clone();
        let size = u32::try_from(stride * count + 1).unwrap();
        uneven[NAMED_LOOP_SIZE..NAMED_LOOP_SIZE + 4].copy_from_slice(&size.to_le_bytes());
        let broken = [
            ("addq", changed(NAMED_LOOP_ADDQ + 2, OTHER_REGISTER)),
            ("cmpq", changed(NAMED_LOOP_CMPQ + 2, OTHER_REGISTER)),
            ("jne", changed(NAMED_LOOP_JNE, JE_REL8)),
            ("leaq", changed(NAMED_LOOP_LEAQ, NOT_REX_W)),
            ("xorl", changed(NAMED_LOOP_XORL + 2, OTHER_REGISTER)),
            ("a size that is no whole number of entries", uneven),
            ("one entry past the list", named_loop(stride, count + 1, 0)),
        ];
        for (what, one) in broken {
            let (data, list) = with_loops(build, &[one]);
            assert_eq!(
                list_of(&data),
                Ok((list, stride, count)),
                "{build:?}: {what}"
            );
        }
        // The same loop whole walks the list too, so it is found twice.
        let (data, _) = with_loops(build, &[whole]);
        let reason = list_of(&data).unwrap_err();
        assert!(reason.contains("found 2 times"), "{build:?}: {reason}");
    }
}

#[test]
fn a_leaq_at_the_start_of_the_code_has_no_xorl_before_it() {
    // leaq 0(%rip), %r14, then the loop's end jumping back past it.
    let leaq = [0x4C, 0x8D, 0x35, 0, 0, 0, 0];
    let back = i8::try_from(leaq.len() as isize - (leaq.len() + 13) as isize).unwrap();
    let tail = [
        &ADDQ_R13[..],
        &[0x40],
        &CMPQ_R13,
        &0x80u32.to_le_bytes(),
        &[JNE_REL8, back as u8],
    ]
    .concat();
    for build in BUILDS {
        let data = d3dmetal_image_with(build, &[&leaq[..], &tail].concat(), 0);
        let (_, stride, count) = list_of(&d3dmetal_image_with(build, &[], 0)).unwrap();
        assert!(
            matches!(list_of(&data), Ok((_, s, c)) if (s, c) == (stride, count)),
            "{build:?}"
        );
    }
}

#[test]
fn an_address_past_a_section_s_end_has_no_file_offset() {
    let data = d3dmetal_image_with(D3dmetalBuild::V4b3, &[], 0);
    let image = Image::parse(&data).unwrap();
    let last = image
        .sections
        .iter()
        .filter(|s| !s.zerofill)
        .max_by_key(|s| s.addr)
        .unwrap();
    let end = last.addr + last.size;
    assert_eq!(file_offset(&image, end - 1), Some(end as usize - 1));
    assert_eq!(file_offset(&image, end), None);
}
