use std::ptr;

use super::*;

/// A geometry of `len` bytes of type `kind`: each further byte differs from
/// its neighbours, so a field copied to the wrong place shows.
fn geometry(kind: u32, flags: u32, len: usize) -> Vec<u8> {
    let head = [kind.to_le_bytes(), flags.to_le_bytes()].concat();
    head.into_iter()
        .chain((head_len()..).map(|at| at as u8 + 1))
        .take(len)
        .collect()
}

/// The bytes of a type and flags.
fn head_len() -> usize {
    2 * size_of::<u32>()
}

/// Flags of a build: for fast tracing, and NVAPI's three for micromaps.
const BUILD_FLAGS: u32 = 0x1c4;

fn inputs(count: u32, layout: u32, stride: u32) -> BuildInputs {
    BuildInputs {
        kind: BOTTOM_LEVEL,
        flags: BUILD_FLAGS,
        count,
        layout,
        stride,
        pad: 0,
        geometries: ptr::dangling(),
    }
}

/// The geometries in `all`, each where its bytes are.
fn at_their_places(all: &[Vec<u8>]) -> impl Iterator<Item = Geometry<'_>> + Clone {
    all.iter().map(|bytes| Geometry {
        at: bytes.as_ptr().cast(),
        bytes,
    })
}

fn plain_array(all: &[Vec<u8>]) -> Option<Plain> {
    let step = all[0].len();
    let inputs = inputs(all.len() as u32, LAYOUT_ARRAY, step as u32);
    let made = Plain::new(&inputs, Listing::Array { step }, at_their_places(all));
    made.expect("there is memory")
}

fn plain_pointers(all: &[Vec<u8>]) -> Option<Plain> {
    let inputs = inputs(all.len() as u32, LAYOUT_POINTERS, 0);
    let made = Plain::new(&inputs, Listing::Pointers, at_their_places(all));
    made.expect("there is memory")
}

/// What D3DMetal should read for `bytes`, `kept` of which stay.
fn expected(bytes: &[u8], kind: u32, kept: usize) -> [u8; GEOMETRY_LEN] {
    let mut expected = [0; GEOMETRY_LEN];
    expected[..kept].copy_from_slice(&bytes[..kept]);
    expected[..4].copy_from_slice(&kind.to_le_bytes());
    expected
}

#[test]
fn only_a_bottom_level_with_geometries_is_read() {
    let array = inputs(2, LAYOUT_ARRAY, 0x68);
    assert_eq!(Listing::of(&array), Some(Listing::Array { step: 0x68 }));
    let pointers = inputs(2, LAYOUT_POINTERS, 0);
    assert_eq!(Listing::of(&pointers), Some(Listing::Pointers));
    for other in [
        BuildInputs { kind: 0, ..array },
        BuildInputs { count: 0, ..array },
        BuildInputs {
            geometries: ptr::null(),
            ..array
        },
        BuildInputs { layout: 2, ..array },
        BuildInputs {
            stride: 0x67,
            ..array
        },
    ] {
        assert_eq!(Listing::of(&other), None, "{other:?}");
    }
}

#[test]
fn only_a_geometry_with_a_micromap_is_read_whole() {
    assert_eq!(read_len(2), 0x68);
    for kind in [0, 1, 3, u32::MAX] {
        assert_eq!(read_len(kind), 4);
    }
}

#[test]
fn without_micromaps_the_games_own_inputs_stand() {
    let all = [geometry(0, 0, 0xa8), geometry(1, 0, 0xa8)];
    assert!(plain_array(&all).is_none());
    assert!(plain_pointers(&all).is_none());
}

#[test]
fn an_array_is_copied_at_d3dmetals_step_whatever_the_games_is() {
    for step in [0x68, 0xa8, 0xc0] {
        let all = [geometry(2, 2, step), geometry(0, 1, step)];
        let plain = plain_array(&all).expect("it has a micromap");
        let first = expected(&all[0], TRIANGLES, TRIANGLES_END);
        let second = expected(&all[1], 0, step.min(GEOMETRY_LEN));
        let copied: Vec<_> = plain._copies.iter().map(|copy| copy.0).collect();
        assert_eq!(copied, [first, second], "step {step:#x}");
        let passed = plain.inputs();
        assert_eq!(passed.stride as usize, GEOMETRY_LEN);
        assert_eq!(passed.geometries, plain._copies.as_ptr().cast());
        assert_eq!(
            (passed.kind, passed.flags, passed.count),
            (1, BUILD_FLAGS, 2)
        );
    }
}

#[test]
fn a_list_of_pointers_keeps_those_to_other_geometries() {
    let all = [
        geometry(1, 0, 4),
        geometry(2, 2, 0x68),
        geometry(0, 0, 4),
        geometry(2, 1, 0x68),
    ];
    let plain = plain_pointers(&all).expect("it has micromaps");
    let copied: Vec<_> = plain._copies.iter().map(|copy| copy.0).collect();
    let changed = [1, 3].map(|at| expected(&all[at], TRIANGLES, TRIANGLES_END));
    assert_eq!(copied, changed);
    let copy = |at: usize| ptr::from_ref(&plain._copies[at]).cast::<c_void>();
    let own = |at: usize| all[at].as_ptr().cast::<c_void>();
    assert_eq!(plain._pointers, [own(0), copy(0), own(2), copy(1)]);
    assert_eq!(plain.inputs().geometries, plain._pointers.as_ptr().cast());
    assert_eq!(plain.inputs().count, 4);
}

#[test]
fn a_null_pointer_in_a_list_goes_on_as_it_is() {
    let bytes = geometry(2, 0, 0x68);
    let listed = [
        Geometry {
            at: ptr::null(),
            bytes: &[],
        },
        Geometry {
            at: bytes.as_ptr().cast(),
            bytes: &bytes,
        },
    ];
    let inputs = inputs(2, LAYOUT_POINTERS, 0);
    let plain = Plain::new(&inputs, Listing::Pointers, listed.into_iter());
    let plain = plain.expect("there is memory").expect("it has a micromap");
    assert!(plain._pointers[0].is_null());
    assert!(!plain._pointers[1].is_null());
}

#[test]
fn what_was_found_is_counted() {
    let mut indices_only = geometry(2, 2, 0x68);
    indices_only[0x50..0x58].fill(0);
    let mut array_only = geometry(2, 3, 0x68);
    array_only[0x38..0x40].fill(0);
    let mut neither = geometry(2, 1, 0x68);
    neither[0x38..0x40].fill(0);
    neither[0x50..0x58].fill(0);
    let all = [indices_only, array_only, neither, geometry(0, 1, 0x68)];
    let found = plain_array(&all).map(|plain| plain.found());
    let expected = Found {
        changed: 3,
        with_micromap: 2,
        opaque: 1,
    };
    assert_eq!(found, Some(expected));
}
