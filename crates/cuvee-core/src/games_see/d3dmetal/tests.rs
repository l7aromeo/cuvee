//! The loop over the games D3DMetal names is taken only where every part
//! of its shape is there, counting in one register; a loop missing one
//! part, even one walking the same list, is passed over. Where an entry
//! keeps its vendor is read from the store after the loop, whichever
//! register it goes through.

use super::*;
use crate::sites::testing::{
    D3dmetalBuild, NAMED_EXES, NAMED_LOOP_ADDQ, NAMED_LOOP_CMPQ, NAMED_LOOP_JNE, NAMED_LOOP_LEAQ,
    NAMED_LOOP_LEAQ_END, NAMED_LOOP_SIZE, NAMED_LOOP_XORL, apple_vendor_store, d3dmetal_image_with,
    d3dmetal_thin_image, named_layout, named_loop_in,
};

const BUILDS: [D3dmetalBuild; 3] = [D3dmetalBuild::V4b3, D3dmetalBuild::V3, D3dmetalBuild::V4b4];

/// A REX prefix without W: the instruction is no 64-bit `leaq`.
const NOT_REX_W: u8 = 0x40;
/// `je`, where the loop has `jne`.
const JE_REL8: u8 = 0x74;
/// REX.W without B: the register is one of %rax to %rdi, not %r8 to %r15.
const LOW_REX_W: u8 = 0x48;
/// `nop`, filling code between the instructions a test is about.
const NOP: u8 = 0x90;

fn list_of(data: &[u8]) -> Result<NamedList, String> {
    named_list(data, &Image::parse(data)?)
}

/// `build`'s image whose code starts with `loops`, each pointed at the
/// list of named games, and that list's offset.
fn with_loops(build: D3dmetalBuild, loops: &[Vec<u8>]) -> (Vec<u8>, usize) {
    let mut data = d3dmetal_thin_image(build, &loops.concat(), 0);
    let image = Image::parse(&data).unwrap();
    let list = named_list(&data, &image).unwrap().at;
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
fn each_build_s_list_is_read_with_where_its_code_stores_the_vendor() {
    for build in BUILDS {
        let (stride, vendor_at, _) = named_layout(build);
        let list = list_of(&d3dmetal_thin_image(build, &[], 0)).unwrap();
        assert_eq!(
            (list.stride, list.count, list.vendor_at),
            (stride, NAMED_EXES.len(), vendor_at),
            "{build:?}"
        );
    }
}

#[test]
fn a_loop_missing_one_part_of_its_shape_is_passed_over() {
    for build in BUILDS {
        let (_, _, counter) = named_layout(build);
        let list = list_of(&d3dmetal_thin_image(build, &[], 0)).unwrap();
        let whole = named_loop_in(counter, list.stride, list.count, 0);
        assert_eq!(
            whole[NAMED_LOOP_XORL..NAMED_LOOP_LEAQ],
            [0x45, 0x31, 0xC0 | counter << 3 | counter]
        );
        assert_eq!(
            whole[NAMED_LOOP_ADDQ..NAMED_LOOP_ADDQ + 3],
            [0x49, 0x83, 0xC0 | counter]
        );
        assert_eq!(
            whole[NAMED_LOOP_CMPQ..NAMED_LOOP_CMPQ + 3],
            [0x49, 0x81, 0xF8 | counter]
        );
        assert_eq!(whole[NAMED_LOOP_JNE], JNE_REL8);
        let changed = |at: usize, byte: u8| {
            let mut one = whole.clone();
            one[at] = byte;
            one
        };
        // Another register in one instruction alone.
        let other = counter ^ 1;
        let mut uneven = whole.clone();
        let size = u32::try_from(list.stride * list.count + 1).unwrap();
        uneven[NAMED_LOOP_SIZE..NAMED_LOOP_SIZE + 4].copy_from_slice(&size.to_le_bytes());
        let broken = [
            ("addq", changed(NAMED_LOOP_ADDQ + 2, 0xC0 | other)),
            // REX.W alone: the same ModRM names %rax to %rdi.
            ("addq's prefix", changed(NAMED_LOOP_ADDQ, LOW_REX_W)),
            ("cmpq's prefix", changed(NAMED_LOOP_CMPQ, LOW_REX_W)),
            ("cmpq", changed(NAMED_LOOP_CMPQ + 2, 0xF8 | other)),
            ("jne", changed(NAMED_LOOP_JNE, JE_REL8)),
            ("leaq", changed(NAMED_LOOP_LEAQ, NOT_REX_W)),
            (
                "xorl",
                changed(NAMED_LOOP_XORL + 2, 0xC0 | other << 3 | other),
            ),
            ("a size that is no whole number of entries", uneven),
            (
                "one entry past the list",
                named_loop_in(counter, list.stride, list.count + 1, 0),
            ),
        ];
        for (what, one) in broken {
            let (data, at) = with_loops(build, &[one]);
            assert_eq!(
                list_of(&data),
                Ok(NamedList { at, ..list }),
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
        &[0x49, 0x83, 0xC5, 0x40][..],
        &[0x49, 0x81, 0xFD],
        &0x80u32.to_le_bytes(),
        &[JNE_REL8, back as u8],
    ]
    .concat();
    for build in BUILDS {
        let data = d3dmetal_thin_image(build, &[&leaq[..], &tail].concat(), 0);
        let list = list_of(&d3dmetal_thin_image(build, &[], 0)).unwrap();
        assert!(
            matches!(list_of(&data), Ok(l) if (l.stride, l.count) == (list.stride, list.count)),
            "{build:?}"
        );
    }
}

/// `build`'s image with D3DMetal's store of Apple's vendor replaced by
/// `store`, which runs over the padding after it.
fn with_store(build: D3dmetalBuild, store: &[u8]) -> Vec<u8> {
    let (_, vendor_at, _) = named_layout(build);
    let mut data = d3dmetal_thin_image(build, &[], 0);
    let ours = apple_vendor_store(vendor_at);
    let at = data.windows(ours.len()).position(|w| w == ours).unwrap();
    data[at..at + store.len()].copy_from_slice(store);
    data
}

#[test]
fn a_vendor_store_right_after_the_loop_is_read() {
    for build in BUILDS {
        let (_, vendor_at, counter) = named_layout(build);
        let mut data = d3dmetal_thin_image(build, &[], 0);
        let list = list_of(&data).unwrap();
        // From addq on, the loop is the same wherever its list is.
        let tail = named_loop_in(counter, list.stride, list.count, 0).split_off(NAMED_LOOP_ADDQ);
        let end = data.windows(tail.len()).position(|w| w == tail).unwrap() + tail.len();
        // Another offset than the store further on, which stays.
        let moved = vendor_at - 8;
        let store = apple_vendor_store(moved);
        data[end..end + store.len()].copy_from_slice(&store);
        assert_eq!(list_of(&data).map(|l| l.vendor_at), Ok(moved), "{build:?}");
    }
}

#[test]
fn a_vendor_store_is_read_only_within_its_reach_of_the_kind_check() {
    // cmpl $12, 0x14(%rbx), then movq $0x106b, 0x30(%rbx); and through %r15.
    let low = (
        &[0x83, 0x7B, 0x14, 0x0C][..],
        &[0x48, 0xC7, 0x43, 0x30, 0x6B, 0x10, 0, 0][..],
    );
    let high = (
        &[0x41, 0x83, 0x7F, 0x14, 0x0C][..],
        &[0x49, 0xC7, 0x47, 0x30, 0x6B, 0x10, 0, 0][..],
    );
    for (check, store) in [low, high] {
        let after = |gap: usize| vendor_at(&[check, &vec![NOP; gap], store, &[NOP; 8]].concat());
        let furthest = VENDOR_STORE_REACH - store.len();
        assert_eq!(after(furthest), Some(0x30), "{check:x?}");
        assert_eq!(after(furthest + 1), None, "{check:x?}");
    }
}

#[test]
fn the_vendor_store_through_a_high_register_is_read_too() {
    // cmpl $12, 0x14(%r15); jne +8; movq $0x106b, 0x30(%r15), as in 3.0.
    let r15 = [
        0x41, 0x83, 0x7F, 0x14, 0x0C, 0x75, 0x08, 0x49, 0xC7, 0x47, 0x30, 0x6B, 0x10, 0, 0,
    ];
    let data = with_store(D3dmetalBuild::V4b3, &r15);
    assert_eq!(list_of(&data).map(|l| l.vendor_at), Ok(0x30));
}

#[test]
fn a_list_without_its_vendor_store_is_not_read() {
    let build = D3dmetalBuild::V4b3;
    let (_, vendor_at, _) = named_layout(build);
    let store = apple_vendor_store(vendor_at);
    let changed = |at: usize, byte: u8| {
        let mut one = store.clone();
        one[at] = byte;
        one
    };
    let broken = [
        // cmpl $12 at 0x18, or $13 at 0x14.
        ("the kind's offset", changed(2, 0x18)),
        ("the kind", changed(3, 0x0D)),
        // A store through %rcx after a check of %rbx.
        ("the store's register", changed(8, 0x41)),
        ("the store's value", changed(10, 0x6C)),
        ("the store's REX prefix", changed(6, 0x49)),
    ];
    for (what, one) in broken {
        assert_eq!(
            list_of(&with_store(build, &one)).unwrap_err(),
            "the store of Apple's vendor into a game D3DMetal names was not found after its loop",
            "{what}"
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

#[test]
fn a_universal_d3dmetal_is_read_from_its_x86_64_slice() {
    use crate::identity::GpuIdentity;
    use crate::patch::Inspection;
    use crate::sites::testing::{NAMED_EXES, d3dmetal_image};
    let sites = crate::sites::d3dmetal_4b4(&GpuIdentity::CROSSOVER, &[]).unwrap();
    let data = d3dmetal_image(D3dmetalBuild::V4b4, 0, 0);
    let ranges = Inspection::of(data.clone(), &sites).site_ranges();
    let read = dxgi(&data, &sites, &ranges).unwrap();
    let Dxgi::PerVendor(entries) = &read else {
        panic!("4.0b4 has a vendor table: {read:?}");
    };
    let nvidia = &entries[1];
    assert_eq!(
        (nvidia.vendor, nvidia.device, nvidia.driver.as_str()),
        (0x10DE, 0x2684, "32.0.16.1656")
    );
    let named = named_games(&data, &read).unwrap();
    let exes: Vec<&str> = named.iter().map(|g| g.exe.as_str()).collect();
    assert_eq!(exes, NAMED_EXES);
}

#[test]
fn a_d3dmetal_without_an_x86_64_binary_is_not_read() {
    use crate::sites::testing::{d3dmetal_arm64_image, d3dmetal_arm64_text};
    let arm = d3dmetal_arm64_image(&d3dmetal_arm64_text(0, 0), 0);
    let read = Dxgi::Shared(VendorEntry {
        vendor: 0,
        device: 0,
        driver: String::new(),
        description: String::new(),
    });
    assert_eq!(
        dxgi(&arm, &[], &[]).unwrap_err(),
        "the file has no x86_64 binary"
    );
    assert_eq!(
        named_games(&arm, &read).unwrap_err(),
        "the file has no x86_64 binary"
    );
}
