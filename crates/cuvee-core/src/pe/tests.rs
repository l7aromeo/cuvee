use super::testing::{AMD64, ARM64, I386, dll, wide};
use super::*;
use crate::authenticode::{sign_pe, testing::FILE_ALIGNMENT};
use crate::signing::testing::foreign_identity;

fn rdata() -> Vec<u8> {
    wide("\0WINELOADER\0")
}

#[test]
fn sections_are_read_by_name_at_their_place() {
    for machine in [I386, AMD64, ARM64] {
        let data = dll(machine, &[(".text", &[0xc3; 8]), (".rdata", &rdata())]);
        let image = Image::parse(&data).unwrap();
        assert_eq!(image.machine, machine);
        let section = image.section(".rdata").unwrap();
        assert_eq!(section.file.start, 2 * FILE_ALIGNMENT);
        assert_eq!(
            &data[section.file.start..section.file.start + rdata().len()],
            rdata()
        );
        assert!(image.section(".data").is_none());
    }
}

#[test]
fn an_i386_dll_is_built_as_pe32_and_the_others_as_pe32_plus() {
    use object::FileKind;
    let rdata = rdata();
    let kind = |machine| FileKind::parse(dll(machine, &[(".rdata", &rdata)]).as_slice()).unwrap();
    assert_eq!(kind(I386), FileKind::Pe32);
    assert_eq!(kind(AMD64), FileKind::Pe64);
    assert_eq!(kind(ARM64), FileKind::Pe64);
}

#[test]
fn a_section_named_twice_is_no_one_section() {
    let data = dll(AMD64, &[(".rdata", b"a"), (".rdata", b"b")]);
    assert!(Image::parse(&data).unwrap().section(".rdata").is_none());
}

#[test]
fn what_is_not_a_dll_is_refused() {
    let error = Image::parse(b"MZ but nothing more").unwrap_err();
    assert!(
        error.starts_with("the file is not a Windows DLL ("),
        "{error}"
    );
    assert!(Image::parse(b"\x7fELF").is_err());
    assert!(looks_like_pe(&dll(AMD64, &[])));
    assert!(!looks_like_pe(b"\xcf\xfa\xed\xfe"));
}

#[test]
fn a_section_running_past_the_file_is_refused() {
    let mut data = dll(AMD64, &[(".rdata", &rdata())]);
    data.truncate(data.len() - 1);
    let error = Image::parse(&data).unwrap_err();
    assert!(error.contains("past the end"), "{error}");
}

#[test]
fn only_an_arm64_image_with_the_arm64x_section_is_arm64x() {
    let arm64x = dll(ARM64, &[(".rdata", b"x"), (".a64xrm", b"x")]);
    assert!(Image::parse(&arm64x).unwrap().is_arm64x());
    let arm64 = dll(ARM64, &[(".rdata", b"x")]);
    assert!(!Image::parse(&arm64).unwrap().is_arm64x());
    let x64 = dll(AMD64, &[(".rdata", b"x"), (".a64xrm", b"x")]);
    assert!(!Image::parse(&x64).unwrap().is_arm64x());
}

/// A made-up `data` with `forms` in turn at `hits`, for one_per_view.
fn holding(hits: &[usize], forms: &[&[u8]]) -> Vec<u8> {
    let mut data = vec![0; 64];
    for (&at, form) in hits.iter().zip(forms.iter().cycle()) {
        data[at..at + form.len()].copy_from_slice(form);
    }
    data
}

#[test]
fn an_arm64x_image_takes_a_place_found_twice_in_one_form() {
    let image = Image::parse(&dll(ARM64, &[(".rdata", b"x"), (".a64xrm", b"x")])).unwrap();
    assert_eq!(image.views(), 2);
    let data = holding(&[0, 16], &[b"ab"]);
    assert_eq!(image.one_per_view(&data, &[0, 16], 2), Ok(()));
}

#[test]
fn an_arm64x_image_refuses_any_other_count_or_two_forms() {
    let image = Image::parse(&dll(ARM64, &[(".rdata", b"x"), (".a64xrm", b"x")])).unwrap();
    let data = holding(&[0, 16, 32], &[b"ab"]);
    for (hits, why) in [
        (&[][..], "not found in the file"),
        (
            &[0][..],
            "found 1 times where an ARM64X image holds it twice",
        ),
        (
            &[0, 16, 32][..],
            "found 3 times where an ARM64X image holds it twice",
        ),
    ] {
        assert_eq!(image.one_per_view(&data, hits, 2), Err(why.to_owned()));
    }
    let two_forms = holding(&[0, 16], &[b"ab", b"cd"]);
    assert_eq!(
        image.one_per_view(&two_forms, &[0, 16], 2),
        Err("found twice, in two different forms".to_owned())
    );
}

#[test]
fn any_other_image_takes_a_place_found_once_only() {
    for image in [
        dll(AMD64, &[(".rdata", b"x")]),
        dll(ARM64, &[(".rdata", b"x")]),
        dll(AMD64, &[(".rdata", b"x"), (".a64xrm", b"x")]),
    ] {
        let image = Image::parse(&image).unwrap();
        assert_eq!(image.views(), 1);
        let data = holding(&[0, 16], &[b"ab"]);
        assert_eq!(image.one_per_view(&data, &[0], 2), Ok(()));
        assert_eq!(
            image.one_per_view(&data, &[0, 16], 2),
            Err("found 2 times, so which one to patch is unknown".to_owned())
        );
        assert_eq!(
            image.one_per_view(&data, &[], 2),
            Err("not found in the file".to_owned())
        );
    }
}

#[test]
fn a_signed_file_and_its_unsigned_copy_are_one_build() {
    let data = dll(AMD64, &[(".rdata", &rdata())]);
    let signed = sign_pe(&data, foreign_identity()).unwrap();
    let unsigned = crate::authenticode::unsigned(&signed).unwrap();
    assert_eq!(same_build(&signed, &unsigned, &[]), Ok(()));
    assert_eq!(same_build(&signed, &data, &[]), Ok(()));
}

#[test]
fn a_change_is_the_same_build_only_inside_the_masked_ranges() {
    let data = dll(AMD64, &[(".rdata", &rdata())]);
    // The one section starts right after the headers.
    let at = FILE_ALIGNMENT + 2;
    let mut changed = data.clone();
    changed[at] = b'X';
    let site = at..at + 2;
    assert_eq!(
        same_build(&data, &changed, std::slice::from_ref(&site)),
        Ok(())
    );
    let error = same_build(&data, &changed, &[]).unwrap_err();
    assert!(error.contains("outside the patch sites"), "{error}");
}

#[test]
fn files_of_another_length_are_another_build() {
    let a = dll(AMD64, &[(".rdata", &rdata())]);
    let b = dll(AMD64, &[(".rdata", &rdata()), (".data", b"more")]);
    assert_eq!(
        same_build(&a, &b, &[]),
        Err("the files differ in length".into())
    );
}

#[test]
fn unsigned_takes_the_signature_off_and_writes_the_checksum_again() {
    let data = dll(I386, &[(".rdata", &rdata())]);
    let signed = sign_pe(&data, foreign_identity()).unwrap();
    assert!(crate::authenticode::is_signed(&signed));
    assert!(crate::authenticode::digest_holds(&signed));
    let unsigned = crate::authenticode::unsigned(&signed).unwrap();
    assert!(!crate::authenticode::is_signed(&unsigned));
    assert_eq!(unsigned.len(), data.len());
    let field = crate::authenticode::checksum_field(&unsigned).unwrap();
    assert_eq!(
        crate::macho::read_u32(&unsigned, field),
        crate::authenticode::checksum(&unsigned, field)
    );
}

#[test]
fn a_signature_no_longer_holds_once_the_file_changes() {
    let data = dll(AMD64, &[(".rdata", &rdata())]);
    let mut signed = sign_pe(&data, foreign_identity()).unwrap();
    signed[FILE_ALIGNMENT + 2] = b'X';
    assert!(crate::authenticode::is_signed(&signed));
    assert!(!crate::authenticode::digest_holds(&signed));
    assert!(!crate::authenticode::digest_holds(&data));
}
