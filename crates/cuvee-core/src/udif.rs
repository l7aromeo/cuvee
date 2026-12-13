//! A UDIF disk image, the kind Apple serves, read as a file and never
//! attached: whether it is one, and the software licence agreement it
//! carries in its resources, which the Finder shows before it opens the
//! image. Reading the licence here accepts nothing; nothing is mounted and
//! no tool of macOS runs.
//!
//! The image ends in a trailer of [`TRAILER_LEN`] bytes that points to an
//! XML property list. Its `resource-fork` holds the licence: `LPic` maps
//! languages to resource IDs, and each language's text is an `RTF `
//! resource of that ID.

use crate::fsx::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The length of the trailer a UDIF image ends in.
pub(crate) const TRAILER_LEN: u64 = 512;
/// The trailer's first bytes.
pub(crate) const MAGIC: &[u8; 4] = b"koly";
/// Where in the trailer the property list's offset and length are, each
/// a big-endian u64.
const XML_OFFSET_AT: usize = 216;
const XML_LENGTH_AT: usize = 224;
/// The most the property list may take. Apple's GPTK image's measures
/// 43 KB, nearly all of it the table of its blocks, which grows with the
/// image; a list far past this is a damaged trailer, not a bigger image.
const MAX_XML_LEN: u64 = 64 * 1024 * 1024;
/// The deepest the property list's arrays and dictionaries may nest. A
/// UDIF image's nests four deep (the list, its resources, a type's array,
/// a resource); the parser recurses once per level, and a list nested some
/// thousands deep overflows the 512 KiB stack of the threads the engine
/// runs on, so a far deeper list is a crafted one, refused before parsing.
const MAX_DEPTH: usize = 32;
/// The containers that nest in a property list, by the local names plist
/// matches them by.
const CONTAINERS: [&str; 2] = ["array", "dict"];
/// The property list's key for the image's resources, and the resource
/// types the licence is in.
const RESOURCE_FORK: &str = "resource-fork";
const LANGUAGES: &str = "LPic";
const RTF: &str = "RTF ";
/// Keys of each resource.
const DATA: &str = "Data";
const ID: &str = "ID";
/// `LPic` gives each language's resource ID as an offset from this.
const BASE_ID: i64 = 5000;
/// The `LPic` header's length: a default language and the count of
/// languages, each a big-endian u16.
const LANGUAGES_HEADER: usize = 4;
/// Where in the header the count of languages is.
const LANGUAGE_COUNT_AT: usize = 2;
/// Each language's entry: its region code, its offset from [`BASE_ID`]
/// and whether its text is two-byte, each a big-endian u16.
const LANGUAGE_ENTRY: usize = 6;
/// Where in an entry its offset from [`BASE_ID`] is, after its region code.
const ENTRY_ID_AT: usize = 2;
/// The region codes of English: the United States, then Britain. Cuvee's
/// own words are English, so the licence shown is English where the image
/// holds it, whatever language the table names as its default; failing
/// that, the first language listed with text.
const ENGLISH_REGIONS: [u16; 2] = [0, 2];
/// How every RTF document starts; text that does not cannot be shown with
/// its formatting.
const RTF_START: &[u8] = b"{\\rtf";

/// Why an image's trailer or licence could not be read.
#[derive(Debug, thiserror::Error)]
pub enum UdifError {
    #[error("could not read {}: {source}", .path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{} is not a disk image Cuvee can read: {why}", .path.display())]
    NotImage { path: PathBuf, why: String },
    #[error("the licence in {} could not be read: {why}", .path.display())]
    Licence { path: PathBuf, why: String },
}

/// The licence an image carries, in one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Licence {
    /// The licence as an RTF document, its formatting included.
    pub rtf: Vec<u8>,
}

/// Whether the file at `path` ends in a UDIF trailer.
pub(crate) fn is_udif(path: &Path) -> std::io::Result<bool> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    if length < TRAILER_LEN {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(length - TRAILER_LEN))?;
    let mut magic = [0; MAGIC.len()];
    file.read_exact(&mut magic)?;
    Ok(&magic == MAGIC)
}

/// The licence of the image at `path`, in English where it holds English,
/// else in the first language it lists; `None` for an image without one.
/// An image that holds a licence but no text of it Cuvee can show is an
/// error, so no caller takes it for one without a licence.
pub(crate) fn licence(path: &Path) -> Result<Option<Licence>, UdifError> {
    let resources = resources(path)?;
    let Some(languages) = resources.get(LANGUAGES) else {
        return Ok(None);
    };
    let refused = |why: &str| UdifError::Licence {
        path: path.to_path_buf(),
        why: why.to_owned(),
    };
    let languages = first_data(languages).ok_or_else(|| refused("its languages hold no data"))?;
    let texts: Vec<(i64, &[u8])> = resources
        .get(RTF)
        .and_then(plist::Value::as_array)
        .map(|items| items.iter().filter_map(id_and_data).collect())
        .unwrap_or_default();
    let ids =
        language_ids(languages).ok_or_else(|| refused("its table of languages is cut short"))?;
    let rtf = ids
        .iter()
        .find_map(|id| texts.iter().find(|(text, _)| text == id))
        .map(|(_, data)| *data)
        .ok_or_else(|| refused("it holds no RTF text for any of its languages"))?;
    if !rtf.starts_with(RTF_START) {
        return Err(refused("its text is not RTF"));
    }
    Ok(Some(Licence { rtf: rtf.to_vec() }))
}

/// The image's resources, read through its trailer.
fn resources(path: &Path) -> Result<plist::Dictionary, UdifError> {
    let io = |source| UdifError::Io {
        path: path.to_path_buf(),
        source,
    };
    let not_image = |why: String| UdifError::NotImage {
        path: path.to_path_buf(),
        why,
    };
    let mut file = File::open(path).map_err(io)?;
    let length = file.metadata().map_err(io)?.len();
    if length < TRAILER_LEN {
        return Err(not_image(
            "it is shorter than a disk image's trailer".into(),
        ));
    }
    let mut trailer = [0; TRAILER_LEN as usize];
    file.seek(SeekFrom::Start(length - TRAILER_LEN))
        .map_err(io)?;
    file.read_exact(&mut trailer).map_err(io)?;
    if !trailer.starts_with(MAGIC) {
        return Err(not_image(
            "it does not end in a disk image's trailer".into(),
        ));
    }
    let offset = be_u64(&trailer, XML_OFFSET_AT);
    let xml_len = be_u64(&trailer, XML_LENGTH_AT);
    let end = offset.checked_add(xml_len);
    if xml_len > MAX_XML_LEN {
        return Err(not_image(format!(
            "its property list would take {xml_len} bytes, more than the {MAX_XML_LEN} allowed"
        )));
    }
    if end.is_none_or(|end| end > length - TRAILER_LEN) {
        return Err(not_image(format!(
            "its trailer points to {xml_len} bytes at {offset}, outside the image"
        )));
    }
    let mut xml = Vec::new();
    file.seek(SeekFrom::Start(offset)).map_err(io)?;
    file.take(xml_len).read_to_end(&mut xml).map_err(io)?;
    let unreadable =
        |e: quick_xml::Error| not_image(format!("its property list could not be read: {e}"));
    if nests_deeper_than(&xml, MAX_DEPTH).map_err(unreadable)? {
        return Err(not_image(format!(
            "its property list nests deeper than {MAX_DEPTH} levels"
        )));
    }
    let list = plist::Value::from_reader_xml(xml.as_slice())
        .map_err(|e| not_image(format!("its property list could not be read: {e}")))?;
    Ok(list
        .into_dictionary()
        .and_then(|mut list| list.remove(RESOURCE_FORK))
        .and_then(plist::Value::into_dictionary)
        .unwrap_or_default())
}

/// Whether the arrays and dictionaries of the XML property list `xml` nest
/// deeper than `most`, read with the XML reader and settings plist parses
/// with, so the two agree on every tag: comments, CDATA, attributes and
/// namespace prefixes alike. The reader is iterative and takes no stack
/// per level.
fn nests_deeper_than(xml: &[u8], most: usize) -> Result<bool, quick_xml::Error> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_reader(xml);
    let config = reader.config_mut();
    config.trim_text(false);
    config.check_end_names = true;
    let mut depth = 0_usize;
    loop {
        match reader.read_event()? {
            Event::Start(tag) if is_container(tag.local_name().as_ref()) => {
                depth += 1;
                if depth > most {
                    return Ok(true);
                }
            }
            Event::End(tag) if is_container(tag.local_name().as_ref()) => {
                depth = depth.saturating_sub(1);
            }
            Event::Eof => return Ok(false),
            _ => {}
        }
    }
}

/// Whether `name`, a tag's local name, is an array's or a dictionary's.
fn is_container(name: &str) -> bool {
    CONTAINERS.contains(&name)
}

/// The big-endian u64 at `at` in the trailer.
fn be_u64(trailer: &[u8; TRAILER_LEN as usize], at: usize) -> u64 {
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&trailer[at..at + 8]);
    u64::from_be_bytes(bytes)
}

/// The data of the first resource of a type.
fn first_data(resources: &plist::Value) -> Option<&[u8]> {
    resources
        .as_array()?
        .first()?
        .as_dictionary()?
        .get(DATA)?
        .as_data()
}

/// A resource's ID and data; `None` when either is missing.
fn id_and_data(resource: &plist::Value) -> Option<(i64, &[u8])> {
    let resource = resource.as_dictionary()?;
    let id = resource.get(ID)?.as_string()?.parse().ok()?;
    Some((id, resource.get(DATA)?.as_data()?))
}

/// The resource IDs of the licence's texts, in the order they are tried:
/// English first, then every language as listed. The table's first field
/// names a default language; Cuvee's own words are English, so it is not
/// read. `None` when the table is shorter than it says.
fn language_ids(table: &[u8]) -> Option<Vec<i64>> {
    let short = |at: usize| u16::from_be_bytes([table[at], table[at + 1]]);
    if table.len() < LANGUAGES_HEADER {
        return None;
    }
    let count = usize::from(short(LANGUAGE_COUNT_AT));
    if table.len() < LANGUAGES_HEADER + count * LANGUAGE_ENTRY {
        return None;
    }
    let entries: Vec<(u16, i64)> = (0..count)
        .map(|n| {
            let at = LANGUAGES_HEADER + n * LANGUAGE_ENTRY;
            (short(at), BASE_ID + i64::from(short(at + ENTRY_ID_AT)))
        })
        .collect();
    let english = ENGLISH_REGIONS
        .iter()
        .flat_map(|region| entries.iter().filter(move |(r, _)| r == region));
    Some(english.chain(entries.iter()).map(|(_, id)| *id).collect())
}

/// Made-up licences for tests: images carrying a licence Cuvee's tests
/// wrote, never Apple's.
#[cfg(test)]
pub(crate) mod testing {
    use super::{
        BASE_ID, DATA, ID, LANGUAGES, MAGIC, RESOURCE_FORK, RTF, TRAILER_LEN, XML_LENGTH_AT,
        XML_OFFSET_AT,
    };

    /// A licence no one wrote but this test support.
    pub(crate) const MADE_UP_RTF: &[u8] =
        b"{\\rtf1\\ansi {\\b Made-up licence} for Cuvee's tests. Nothing here is Apple's.\\par}";
    /// The strings a licence dialog shows, as `STR#` holds them; made up.
    const DIALOG: &str = "STR#";
    const DIALOG_STRINGS: [&[u8]; 6] = [
        b"English",
        b"Agree",
        b"Disagree",
        b"Print",
        b"Save",
        b"A made-up line for a test.",
    ];

    /// `image`, a UDIF image, with `rtf` as its licence in US English:
    /// its property list carries `LPic`, `RTF ` and `STR#` as Apple's
    /// images do, and its trailer points to the new list. Its data and
    /// checksums are untouched, so hdiutil still attaches it.
    pub(crate) fn with_licence(image: &[u8], rtf: &[u8]) -> Vec<u8> {
        // US English, at the base ID, the default.
        let mut languages = vec![0, 0, 0, 1];
        languages.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut dialog = u16::try_from(DIALOG_STRINGS.len())
            .unwrap()
            .to_be_bytes()
            .to_vec();
        for string in DIALOG_STRINGS {
            dialog.push(u8::try_from(string.len()).unwrap());
            dialog.extend_from_slice(string);
        }
        with_resources(
            image,
            &[
                (LANGUAGES, BASE_ID, languages),
                (RTF, BASE_ID, rtf.to_vec()),
                (DIALOG, BASE_ID, dialog),
            ],
        )
    }

    /// `image` with each of `resources`, a type, an ID and its data, put
    /// into its property list, replacing those of the same type.
    pub(crate) fn with_resources(image: &[u8], resources: &[(&str, i64, Vec<u8>)]) -> Vec<u8> {
        let (data, mut trailer, mut list) = split(image);
        let fork = fork_of(&mut list);
        for (kind, id, bytes) in resources {
            let mut resource = plist::Dictionary::new();
            resource.insert(DATA.into(), plist::Value::Data(bytes.clone()));
            resource.insert(ID.into(), id.to_string().into());
            resource.insert("Name".into(), String::new().into());
            resource.insert("Attributes".into(), "0x0000".into());
            fork.insert((*kind).into(), vec![plist::Value::from(resource)].into());
        }
        let mut xml = Vec::new();
        list.to_writer_xml(&mut xml).unwrap();
        let xml_len = u64::try_from(xml.len()).unwrap();
        trailer[XML_LENGTH_AT..XML_LENGTH_AT + 8].copy_from_slice(&xml_len.to_be_bytes());
        [data.as_slice(), &xml, &trailer].concat()
    }

    /// A file shaped as a UDIF image with no data: an empty property list
    /// and its trailer. Enough for what reads only the trailer and list.
    pub(crate) fn bare_image() -> Vec<u8> {
        let mut xml = Vec::new();
        plist::Value::from(plist::Dictionary::new())
            .to_writer_xml(&mut xml)
            .unwrap();
        let mut trailer = vec![0; usize::try_from(TRAILER_LEN).unwrap()];
        trailer[..MAGIC.len()].copy_from_slice(MAGIC);
        let xml_len = u64::try_from(xml.len()).unwrap();
        trailer[XML_LENGTH_AT..XML_LENGTH_AT + 8].copy_from_slice(&xml_len.to_be_bytes());
        [xml, trailer].concat()
    }

    /// The resources of `list`, an image's property list, made empty
    /// where it has none.
    pub(crate) fn fork_of(list: &mut plist::Value) -> &mut plist::Dictionary {
        let list = list.as_dictionary_mut().unwrap();
        if !list.contains_key(RESOURCE_FORK) {
            list.insert(RESOURCE_FORK.into(), plist::Dictionary::new().into());
        }
        list.get_mut(RESOURCE_FORK)
            .and_then(plist::Value::as_dictionary_mut)
            .unwrap()
    }

    /// The image's data before its property list, its trailer, and the
    /// list.
    fn split(image: &[u8]) -> (Vec<u8>, Vec<u8>, plist::Value) {
        let trailer_at = image.len() - usize::try_from(TRAILER_LEN).unwrap();
        let trailer = image[trailer_at..].to_vec();
        let read = |at: usize| {
            usize::try_from(u64::from_be_bytes(trailer[at..at + 8].try_into().unwrap())).unwrap()
        };
        let (offset, length) = (read(XML_OFFSET_AT), read(XML_LENGTH_AT));
        let list = plist::Value::from_reader_xml(&image[offset..offset + length]).unwrap();
        (image[..offset].to_vec(), trailer, list)
    }
}

#[cfg(test)]
mod tests;
