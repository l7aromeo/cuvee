//! The licence read from images shaped in the test: a bare UDIF trailer
//! and property list carrying made-up resources, never Apple's.

use super::testing::{MADE_UP_RTF, bare_image, with_licence, with_resources};
use super::*;
use crate::testing::tempdir;

/// The environment variable naming a kept GPTK image of Apple's, for the
/// one test that reads a real licence.
const REAL_IMAGE: &str = "CUVEE_GPTK_IMAGE";

/// Region codes in an `LPic` table.
const US: u16 = 0;
const BRITAIN: u16 = 2;
const GERMANY: u16 = 3;

/// An `LPic` table listing `entries`, each a region and an ID offset.
fn languages(entries: &[(u16, u16)]) -> Vec<u8> {
    let count = u16::try_from(entries.len()).unwrap();
    let mut table = [0_u16.to_be_bytes(), count.to_be_bytes()].concat();
    for (region, offset) in entries {
        table.extend_from_slice(&region.to_be_bytes());
        table.extend_from_slice(&offset.to_be_bytes());
        table.extend_from_slice(&0_u16.to_be_bytes());
    }
    table
}

/// A made-up RTF document holding `text`.
fn rtf(text: &str) -> Vec<u8> {
    format!("{{\\rtf1\\ansi {text}\\par}}").into_bytes()
}

/// The licence read from `image`, written to a file first.
fn read(image: &[u8]) -> Result<Option<Licence>, UdifError> {
    let dir = tempdir();
    let path = dir.path().join("image.dmg");
    std::fs::write(&path, image).unwrap();
    licence(&path)
}

fn licence_text(image: &[u8]) -> Vec<u8> {
    read(image).unwrap().unwrap().rtf
}

/// The `why` of a refusal, failing the test on any other outcome.
fn refusal(image: &[u8]) -> String {
    match read(image) {
        Err(UdifError::Licence { why, .. } | UdifError::NotImage { why, .. }) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// `image` with its trailer's property-list offset and length set.
fn pointing(image: &[u8], offset: u64, length: u64) -> Vec<u8> {
    let mut image = image.to_vec();
    let trailer = image.len() - usize::try_from(TRAILER_LEN).unwrap();
    image[trailer + XML_OFFSET_AT..][..8].copy_from_slice(&offset.to_be_bytes());
    image[trailer + XML_LENGTH_AT..][..8].copy_from_slice(&length.to_be_bytes());
    image
}

#[test]
fn the_licence_is_read_with_its_formatting() {
    assert_eq!(
        licence_text(&with_licence(&bare_image(), MADE_UP_RTF)),
        MADE_UP_RTF
    );
}

#[test]
fn an_image_without_a_licence_reads_as_none() {
    assert_eq!(read(&bare_image()).unwrap(), None);
    let other = with_resources(&bare_image(), &[("plst", 0, vec![1, 2, 3])]);
    assert_eq!(read(&other).unwrap(), None);
}

#[test]
fn english_is_shown_before_the_languages_listed_ahead_of_it() {
    let image = with_resources(
        &bare_image(),
        &[(LANGUAGES, BASE_ID, languages(&[(GERMANY, 1), (US, 2)]))],
    );
    let image = with_texts(
        &image,
        &[(BASE_ID + 1, "Deutsch"), (BASE_ID + 2, "English")],
    );
    assert_eq!(licence_text(&image), rtf("English"));
}

#[test]
fn british_english_is_shown_when_the_image_has_no_us_english() {
    let image = with_resources(
        &bare_image(),
        &[(LANGUAGES, BASE_ID, languages(&[(GERMANY, 0), (BRITAIN, 1)]))],
    );
    let image = with_texts(&image, &[(BASE_ID, "Deutsch"), (BASE_ID + 1, "British")]);
    assert_eq!(licence_text(&image), rtf("British"));
}

#[test]
fn the_first_language_with_text_is_shown_when_english_has_none() {
    // US English is listed but its text is missing, as most of the
    // languages Apple's image lists are.
    let image = with_resources(
        &bare_image(),
        &[(LANGUAGES, BASE_ID, languages(&[(US, 0), (GERMANY, 1)]))],
    );
    let image = with_texts(&image, &[(BASE_ID + 1, "Deutsch")]);
    assert_eq!(licence_text(&image), rtf("Deutsch"));
}

#[test]
fn a_licence_without_text_is_refused_rather_than_read_as_none() {
    let image = with_resources(
        &bare_image(),
        &[(LANGUAGES, BASE_ID, languages(&[(US, 0)]))],
    );
    assert_eq!(
        refusal(&image),
        "it holds no RTF text for any of its languages"
    );
    // Text under an ID no language names is not the licence.
    let image = with_texts(&image, &[(BASE_ID + 9, "Stray")]);
    assert_eq!(
        refusal(&image),
        "it holds no RTF text for any of its languages"
    );
}

#[test]
fn a_table_naming_no_language_holds_no_text_rather_than_being_cut_short() {
    let image = with_resources(&bare_image(), &[(LANGUAGES, BASE_ID, languages(&[]))]);
    assert_eq!(
        refusal(&image),
        "it holds no RTF text for any of its languages"
    );
}

#[test]
fn a_licence_whose_text_is_not_rtf_is_refused() {
    let image = with_licence(&bare_image(), b"plain text, no formatting");
    assert_eq!(refusal(&image), "its text is not RTF");
}

#[test]
fn a_table_of_languages_shorter_than_it_says_is_refused() {
    let mut table = languages(&[(US, 0), (GERMANY, 1)]);
    table.truncate(table.len() - 1);
    let image = with_resources(&bare_image(), &[(LANGUAGES, BASE_ID, table)]);
    let image = with_texts(&image, &[(BASE_ID, "English")]);
    assert_eq!(refusal(&image), "its table of languages is cut short");
    for header in [vec![], vec![0, 0, 0]] {
        let image = with_resources(&bare_image(), &[(LANGUAGES, BASE_ID, header)]);
        assert_eq!(refusal(&image), "its table of languages is cut short");
    }
}

#[test]
fn a_table_of_languages_without_data_is_refused() {
    let image = with_licence(&bare_image(), MADE_UP_RTF);
    let image = with_raw(&image, LANGUAGES, plist::Value::Array(Vec::new()));
    assert_eq!(refusal(&image), "its languages hold no data");
    let image = with_raw(&image, LANGUAGES, plist::Value::from("not a list"));
    assert_eq!(refusal(&image), "its languages hold no data");
}

#[test]
fn a_file_shorter_than_a_trailer_is_refused() {
    let short = vec![0; usize::try_from(TRAILER_LEN).unwrap() - 1];
    assert_eq!(refusal(&short), "it is shorter than a disk image's trailer");
}

#[test]
fn a_file_that_is_only_a_trailer_is_long_enough_to_be_read() {
    let image = bare_image();
    let trailer = &image[image.len() - usize::try_from(TRAILER_LEN).unwrap()..];
    let why = refusal(&pointing(trailer, 0, 0));
    assert!(
        why.starts_with("its property list could not be read: "),
        "{why}"
    );
}

#[test]
fn a_trailer_without_its_magic_is_refused() {
    let mut unmarked = bare_image();
    let trailer = unmarked.len() - usize::try_from(TRAILER_LEN).unwrap();
    unmarked[trailer] = b'x';
    assert_eq!(
        refusal(&unmarked),
        "it does not end in a disk image's trailer"
    );
}

#[test]
fn a_trailer_pointing_outside_the_image_is_refused() {
    let image = bare_image();
    let before_trailer = u64::try_from(image.len()).unwrap() - TRAILER_LEN;
    let (_, xml_len) = xml_at(&image);
    for (offset, length) in [
        // Running into the trailer by one byte.
        (1, before_trailer),
        (0, before_trailer + 1),
        // Overflowing.
        (u64::MAX, 2),
    ] {
        assert_eq!(
            refusal(&pointing(&image, offset, length)),
            format!("its trailer points to {length} bytes at {offset}, outside the image"),
        );
    }
    // Ending right at the trailer is inside.
    assert_eq!(read(&pointing(&image, 0, xml_len)).unwrap(), None);
}

#[test]
fn a_property_list_longer_than_allowed_is_refused_before_it_is_read() {
    let image = bare_image();
    // Inside the file is not enough: the bound comes first, so nothing of
    // that size is read.
    let padded = [
        &vec![b' '; usize::try_from(MAX_XML_LEN).unwrap() + 1],
        &image[..],
    ]
    .concat();
    assert_eq!(
        refusal(&pointing(&padded, 0, MAX_XML_LEN + 1)),
        format!(
            "its property list would take {} bytes, more than the {MAX_XML_LEN} allowed",
            MAX_XML_LEN + 1
        ),
    );
}

/// A property list a hundred times Apple's 43 KB: the table of blocks of
/// a far bigger image, which must still be read.
const GROWN_XML_LEN: usize = 4 * 1024 * 1024;

#[test]
fn a_property_list_far_bigger_than_apple_s_is_read() {
    let image = with_licence(&bare_image(), MADE_UP_RTF);
    let (offset, xml_len) = xml_at(&image);
    let pad = GROWN_XML_LEN - usize::try_from(xml_len).unwrap();
    let trailer = image.len() - usize::try_from(TRAILER_LEN).unwrap();
    let padded = [&image[..trailer], &vec![b'\n'; pad], &image[trailer..]].concat();
    let padded = pointing(&padded, offset, u64::try_from(GROWN_XML_LEN).unwrap());
    assert_eq!(licence_text(&padded), MADE_UP_RTF);
}

#[test]
fn a_property_list_up_to_the_most_allowed_is_read() {
    let image = with_licence(&bare_image(), MADE_UP_RTF);
    let (offset, xml_len) = xml_at(&image);
    let pad = usize::try_from(MAX_XML_LEN - xml_len).unwrap();
    // Whitespace after the list's end pads it to the most allowed.
    let trailer = image.len() - usize::try_from(TRAILER_LEN).unwrap();
    let padded = [&image[..trailer], &vec![b'\n'; pad], &image[trailer..]].concat();
    let padded = pointing(&padded, offset, MAX_XML_LEN);
    assert_eq!(licence_text(&padded), MADE_UP_RTF);
}

#[test]
fn a_property_list_that_cannot_be_read_is_refused() {
    let image = bare_image();
    let (offset, xml_len) = xml_at(&image);
    let mut broken = image.clone();
    broken[usize::try_from(offset).unwrap()] = b'#';
    let why = refusal(&broken);
    assert!(
        why.starts_with("its property list could not be read: "),
        "{why}"
    );
    assert_eq!(xml_len, xml_at(&broken).1);
}

/// The stack GCD's global queues give each thread, the threads the app
/// runs the engine's calls on.
const ENGINE_STACK: usize = 512 * 1024;
/// Far deeper than that stack lets the parser recurse.
const CRAFTED_DEPTH: usize = 100_000;

/// An image whose property list is `xml`, with no data before it.
fn with_xml(xml: &str) -> Vec<u8> {
    let mut trailer = vec![0; usize::try_from(TRAILER_LEN).unwrap()];
    trailer[..MAGIC.len()].copy_from_slice(MAGIC);
    let image = [xml.as_bytes(), &trailer].concat();
    pointing(&image, 0, u64::try_from(xml.len()).unwrap())
}

/// A property list of arrays nested `depth` deep, each holding a string
/// before the next, and `inner` in the deepest.
fn nested(depth: usize, inner: &str) -> String {
    nested_with("<array><string>x</string>", "</array>", depth, inner)
}

/// A property list of `open`, each an array's opening tag and what
/// follows it, `depth` times, then `inner` and as many `close`.
fn nested_with(open: &str, close: &str, depth: usize, inner: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\">{}{inner}{}</plist>",
        open.repeat(depth),
        close.repeat(depth)
    )
}

/// Asserts that the image whose property list is `open` and `close`
/// nested [`CRAFTED_DEPTH`] deep is refused for its depth, read on a
/// thread with the engine's stack. Were it parsed, the parser would
/// overflow that stack and the process abort, rather than the test fail.
fn assert_refused_on_the_engine_s_stack(open: &str, close: &str) {
    let image = with_xml(&nested_with(open, close, CRAFTED_DEPTH, ""));
    let why = std::thread::Builder::new()
        .stack_size(ENGINE_STACK)
        .spawn(move || refusal(&image))
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(
        why,
        format!("its property list nests deeper than {MAX_DEPTH} levels")
    );
}

#[test]
fn a_property_list_nested_deeper_than_its_parser_can_go_is_refused_before_it_is_read() {
    assert_refused_on_the_engine_s_stack("<array><string>x</string>", "</array>");
}

#[test]
fn closing_tags_in_comments_do_not_hide_the_depth() {
    assert_refused_on_the_engine_s_stack("<array><!-- </array> -->", "</array>");
}

#[test]
fn closing_tags_in_cdata_do_not_hide_the_depth() {
    assert_refused_on_the_engine_s_stack(
        "<array><string><![CDATA[</array>]]></string>",
        "</array>",
    );
}

#[test]
fn opening_tags_with_attributes_count_toward_the_depth() {
    assert_refused_on_the_engine_s_stack("<array x=\"\">", "</array>");
}

#[test]
fn opening_tags_with_a_namespace_prefix_count_toward_the_depth() {
    assert_refused_on_the_engine_s_stack("<p:array>", "</p:array>");
}

#[test]
fn opening_tags_split_by_whitespace_count_toward_the_depth() {
    assert_refused_on_the_engine_s_stack("<array\n>", "</array>");
}

#[test]
fn a_property_list_the_xml_reader_refuses_is_refused_before_its_depth_is_known() {
    let why = refusal(&with_xml(&nested_with("<array>", "</dict>", 1, "")));
    assert!(
        why.starts_with("its property list could not be read: "),
        "{why}"
    );
}

#[test]
fn a_property_list_nested_one_deeper_than_allowed_is_refused() {
    let why = refusal(&with_xml(&nested(MAX_DEPTH + 1, "")));
    assert!(why.contains("nests deeper than"), "{why}");
}

#[test]
fn a_property_list_nested_as_deep_as_allowed_is_read_and_empty_lists_add_no_depth() {
    assert!(
        read(&with_xml(&nested(MAX_DEPTH, "<array/><dict/>")))
            .unwrap()
            .is_none()
    );
}

#[test]
fn lists_side_by_side_add_no_depth() {
    let siblings = "<array></array><dict></dict>".repeat(MAX_DEPTH);
    assert!(read(&with_xml(&nested(1, &siblings))).unwrap().is_none());
}

#[test]
fn every_image_is_a_udif_image_and_nothing_else_is() {
    let dir = tempdir();
    let path = dir.path().join("image.dmg");
    std::fs::write(&path, bare_image()).unwrap();
    assert!(is_udif(&path).unwrap());
    std::fs::write(&path, vec![0; usize::try_from(TRAILER_LEN).unwrap() - 1]).unwrap();
    assert!(!is_udif(&path).unwrap());
    std::fs::write(&path, vec![0; usize::try_from(TRAILER_LEN).unwrap()]).unwrap();
    assert!(!is_udif(&path).unwrap());
}

/// Reads the licence of a GPTK image Apple served, kept on this Mac, at
/// the path [`REAL_IMAGE`] names. Skips, saying so, when it is unset. Only
/// the licence's shape is checked; its text is never printed.
#[test]
fn a_real_gptk_image_holds_a_licence_in_rtf() {
    let Some(path) = std::env::var_os(REAL_IMAGE) else {
        eprintln!("skipped: {REAL_IMAGE} names no kept GPTK image");
        return;
    };
    let licence = licence(Path::new(&path)).unwrap().unwrap();
    assert!(licence.rtf.starts_with(RTF_START));
}

/// `image` with an `RTF ` resource for each of `texts`, an ID and the
/// text, replacing any it had.
fn with_texts(image: &[u8], texts: &[(i64, &str)]) -> Vec<u8> {
    let list = texts
        .iter()
        .map(|(id, text)| {
            let mut resource = plist::Dictionary::new();
            resource.insert(DATA.into(), plist::Value::Data(rtf(text)));
            resource.insert(ID.into(), id.to_string().into());
            plist::Value::from(resource)
        })
        .collect();
    with_raw(image, RTF, plist::Value::Array(list))
}

/// `image` with the resources of type `kind` replaced by `value`.
fn with_raw(image: &[u8], kind: &str, value: plist::Value) -> Vec<u8> {
    let (offset, xml_len) = xml_at(image);
    let (offset, xml_len) = (
        usize::try_from(offset).unwrap(),
        usize::try_from(xml_len).unwrap(),
    );
    let mut list = plist::Value::from_reader_xml(&image[offset..offset + xml_len]).unwrap();
    super::testing::fork_of(&mut list).insert(kind.into(), value);
    let mut xml = Vec::new();
    list.to_writer_xml(&mut xml).unwrap();
    let trailer = image.len() - usize::try_from(TRAILER_LEN).unwrap();
    let rebuilt = [&image[..offset], &xml, &image[trailer..]].concat();
    pointing(
        &rebuilt,
        u64::try_from(offset).unwrap(),
        u64::try_from(xml.len()).unwrap(),
    )
}

/// The property list's offset and length, as the trailer gives them.
fn xml_at(image: &[u8]) -> (u64, u64) {
    let trailer: &[u8; TRAILER_LEN as usize] = image
        [image.len() - usize::try_from(TRAILER_LEN).unwrap()..]
        .try_into()
        .unwrap();
    (
        be_u64(trailer, XML_OFFSET_AT),
        be_u64(trailer, XML_LENGTH_AT),
    )
}
