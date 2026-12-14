//! Finding and rewriting the `NtGetContextThread` sites, in made-up code.

use super::testing::{MADE_UP_REL, shipped, text, text_of};
use super::*;

/// The layout the engine knows by `name`.
fn layout(name: &str) -> Layout {
    layouts().into_iter().find(|l| l.name == name).unwrap()
}

/// `text` with every site of `layout` rewritten.
fn patched(layout: &Layout, text: &[u8]) -> Vec<u8> {
    let mut out = text.to_vec();
    for (site, found) in layout.sites.iter().zip(layout.find(text, 0).unwrap()) {
        assert!(!found.patched);
        let range = found.offset..found.offset + site.len();
        let new = site.form.patch(&out[range.clone()]).unwrap();
        out[range].copy_from_slice(&new);
    }
    out
}

#[test]
fn each_layout_finds_its_sites_once_and_rewrites_them_both_ways() {
    for layout in layouts() {
        let shipped = text(&layout);
        let found = layout.find(&shipped, 0x1000).unwrap();
        assert_eq!(found.len(), 2, "{}", layout.name);
        assert!(found.iter().all(|f| !f.patched), "{}", layout.name);
        let patched = patched(&layout, &shipped);
        assert_ne!(patched, shipped, "{}", layout.name);
        let again = layout.find(&patched, 0x1000).unwrap();
        assert!(again.iter().all(|f| f.patched), "{}", layout.name);
        assert_eq!(
            found.iter().map(|f| f.offset).collect::<Vec<_>>(),
            again.iter().map(|f| f.offset).collect::<Vec<_>>(),
            "{}: the sites stay where they are",
            layout.name
        );
        for (site, f) in layout.sites.iter().zip(&again) {
            let at = f.offset - 0x1000;
            let back = site.form.unpatch(&patched[at..at + site.len()]).unwrap();
            assert_eq!(back, shipped[at..at + site.len()], "{}", layout.name);
        }
    }
}

#[test]
fn crossover_27_rewrites_the_jne_into_nops_and_turns_each_copy_around() {
    let layout = layout("CrossOver 27");
    let [first, copies] = layout.sites.as_slice() else {
        panic!("two sites")
    };
    assert_eq!(
        first.form.patch(&[0x41, 0xf6, 0xc5, 0x10, 0x75, 0x08]),
        Some(vec![0x41, 0xf6, 0xc5, 0x10, 0x90, 0x90])
    );
    assert_eq!(copies.anchor, [0x41, 0xf6, 0xc5, 0x10, 0x74, 0x42]);
    let (Form::Exact { original, patched }, 66) = (&copies.form, copies.len()) else {
        panic!("a 66-byte exact site")
    };
    // movq 0x48(%rbx),%rax; movq %rax,0x2f0(%r15), turned into
    // movq 0x2f0(%r15),%rax; movq %rax,0x48(%rbx), and so on to Dr7.
    assert_eq!(
        original[..22],
        [
            0x48, 0x8b, 0x43, 0x48, 0x49, 0x89, 0x87, 0xf0, 0x02, 0x00, 0x00, 0x48, 0x8b, 0x43,
            0x50, 0x49, 0x89, 0x87, 0xf8, 0x02, 0x00, 0x00
        ]
    );
    assert_eq!(
        patched[55..],
        [
            0x49, 0x8b, 0x87, 0x18, 0x03, 0x00, 0x00, 0x48, 0x89, 0x43, 0x70
        ]
    );
}

#[test]
fn crossover_26_makes_one_call_from_the_block_start_and_jumps_over_the_filler() {
    let layout = layout("CrossOver 26");
    let [first, copies] = layout.sites.as_slice() else {
        panic!("two sites")
    };
    assert_eq!(
        first.form.patch(&[
            0x49, 0x83, 0xfe, 0xfe, 0x0f, 0x94, 0xc0, 0x41, 0xf6, 0xc7, 0x10, 0x0f, 0x94, 0xc1,
            0x20, 0xc1
        ]),
        Some(vec![
            0x49, 0x83, 0xfe, 0xfe, 0x0f, 0x94, 0xc0, 0xb1, 0x01, 0x0f, 0x1f, 0x44, 0x00, 0x00,
            0x20, 0xc1
        ])
    );
    let original = teb_calls_original(MADE_UP_REL);
    let new = copies.form.patch(&original).unwrap();
    // The first original call is four bytes into the block; the new one at
    // its start reaches the same target from four bytes further back.
    assert_eq!(new[..5], [0xe8, 0xd8, 0x1b, 0x02, 0x00]);
    assert_eq!(
        new[5..16],
        [
            0x4c, 0x8b, 0xb0, 0xf0, 0x02, 0x00, 0x00, 0x4c, 0x89, 0x73, 0x48
        ]
    );
    assert_eq!(new[71..73], [0xeb, 0x17]);
    assert!(new[73..].iter().all(|&b| b == 0xcc));
    assert_eq!(new.len(), 96);
    assert_eq!(copies.form.unpatch(&new), Some(original));
}

#[test]
fn crossover_26_calls_to_different_targets_are_not_the_copy_block() {
    let layout = layout("CrossOver 26");
    let copies = &layout.sites[1];
    let mut original = teb_calls_original(MADE_UP_REL);
    // The third call's displacement one off: it calls something else.
    original[2 * 16 + 5] ^= 1;
    assert_eq!(copies.form.patch(&original), None);
    let text = text_of(&[
        shipped(&layout)[0].clone(),
        [copies.anchor.clone(), original].concat(),
    ]);
    assert_eq!(
        layout.find(&text, 0).unwrap_err(),
        "the debug register copies was not found"
    );
}

#[test]
fn the_copy_block_counts_only_after_its_anchor() {
    let layout = layout("CrossOver 26");
    let sites = shipped(&layout);
    let block = teb_calls_original(MADE_UP_REL - 0x1000);
    // NtSetContextThread holds the same copies with no such test before
    // them; they stay as they are.
    let text = text_of(&[block, sites[0].clone(), sites[1].clone()]);
    let found = layout.find(&text, 0).unwrap();
    assert_eq!(found[1].offset, text.len() - 16 - 96);
    let twice = text_of(&[sites[1].clone(), sites[0].clone(), sites[1].clone()]);
    assert_eq!(
        layout.find(&twice, 0).unwrap_err(),
        "the debug register copies was found 2 times"
    );
}

#[test]
fn a_site_found_twice_in_either_form_or_not_at_all_is_reported() {
    let layout = layout("CrossOver 27");
    let sites = shipped(&layout);
    let twice = text_of(&[sites[0].clone(), sites[0].clone(), sites[1].clone()]);
    assert_eq!(
        layout.find(&twice, 0).unwrap_err(),
        "the thread's own registers was found 2 times"
    );
    let mut nops = sites[0].clone();
    nops[4..].copy_from_slice(&[0x90, 0x90]);
    let patched_and_not = text_of(&[nops, sites[0].clone(), sites[1].clone()]);
    assert_eq!(
        layout.find(&patched_and_not, 0).unwrap_err(),
        "the thread's own registers was found 2 times"
    );
    let none = text_of(&[sites[1].clone()]);
    assert_eq!(
        layout.find(&none, 0).unwrap_err(),
        "the thread's own registers was not found"
    );
}

#[test]
fn a_layout_reads_only_its_own_shape() {
    let (l27, l26) = (layout("CrossOver 27"), layout("CrossOver 26"));
    assert!(l27.find(&text(&l26), 0).is_err());
    assert!(l26.find(&text(&l27), 0).is_err());
}

#[test]
fn crossover_26s_calls_step_back_sixteen_bytes_each() {
    let block = teb_calls_original(MADE_UP_REL);
    let rel = |i: usize| i32::from_le_bytes(block[i * 16 + 5..i * 16 + 9].try_into().unwrap());
    assert_eq!(rel(0), 0x0002_1bd4);
    assert_eq!(rel(1), 0x0002_1bc4);
    assert_eq!(rel(5), 0x0002_1b84);
}

#[test]
fn crossover_26s_copies_are_matched_outside_their_displacements() {
    let layout = layout("CrossOver 26");
    let copies = &layout.sites[1];
    // The first store, right after the first displacement.
    let mut original = teb_calls_original(MADE_UP_REL);
    original[9] ^= 1;
    assert_eq!(copies.form.patch(&original), None);
}

#[test]
fn a_form_takes_only_bytes_of_its_own_length() {
    for layout in layouts() {
        for (site, bytes) in layout.sites.iter().zip(shipped(&layout)) {
            let body = &bytes[site.anchor.len()..];
            let patched = site.form.patch(body).unwrap();
            assert_eq!(
                site.form.patch(&[body, &[0]].concat()),
                None,
                "{}",
                site.label
            );
            assert_eq!(
                site.form.unpatch(&[patched.as_slice(), &[0]].concat()),
                None,
                "{}",
                site.label
            );
        }
    }
}
