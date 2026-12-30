//! Whether a real file is as its maker shipped it, so a test that compares
//! it with that state skips one Cuvee changed rather than fail on it.
//!
//! Only what a change of Cuvee's leaves behind tells, never what the
//! engine makes of the patch sites: a file its maker signed that the engine
//! does not know is a new build, which the tests are there to find.

use crate::fsx::fs;
use std::path::Path;

use crate::macho::{self, HEADER_LEN, LC_CODE_SIGNATURE, read_u32};
use crate::{authenticode, pe, script};

/// A signature in a Mach-O file holds numbers in big-endian order: this
/// magic, its length, the count of its parts, then the type and offset of
/// each part.
const SIGNATURE_MAGIC: u32 = 0xFADE_0CC0;
const PARTS_OFFSET: usize = 12;
const PART_LEN: usize = 8;
/// The part that says what was signed: its type, its magic and where in it
/// the flags are.
const CODE_DIRECTORY: u32 = 0;
const CODE_DIRECTORY_MAGIC: u32 = 0xFADE_0C02;
const FLAGS_OFFSET: usize = 12;
/// The flag of a signature made without a certificate.
const ADHOC: u32 = 0x2;

/// Whether every file of `paths` is as its maker shipped it; otherwise says
/// which is not, and why.
pub(super) fn as_shipped<'a>(test: &str, paths: impl IntoIterator<Item = &'a Path>) -> bool {
    let mut all = true;
    for path in paths {
        // One that cannot be read is the test's to report.
        if let Some(why) = fs::read(path).ok().and_then(|data| changed(&data)) {
            eprintln!(
                "SKIPPED {test}: {} is not as shipped: {why}; name a CrossOver as shipped",
                path.display()
            );
            all = false;
        }
    }
    all
}

/// Why `data`, a Mach-O file, a Windows DLL or CrossOver's launcher, is not
/// as shipped, as a clause; `None` when nothing says so.
fn changed(data: &[u8]) -> Option<&'static str> {
    if let Ok(slices) = macho::slices(data) {
        return slices
            .iter()
            .any(|slice| signed_ad_hoc(&data[slice.range.clone()]).unwrap_or(false))
            .then_some("it is signed ad hoc, not by its maker");
    }
    if pe::looks_like_pe(data) {
        return (!authenticode::is_signed(data)).then_some("it has no certificate");
    }
    script::read(data, script::EDITS)
        .is_ok_and(|reading| reading.held.iter().any(Option::is_some))
        .then_some("it holds lines Cuvee wrote")
}

/// Whether thin `data` is signed without a certificate; `None` when it has
/// no signature or one that cannot be read. D3DMetal's maker names no team
/// in its signature, so a missing team says nothing.
fn signed_ad_hoc(data: &[u8]) -> Option<bool> {
    let flags = be(data, code_directory(data)? + FLAGS_OFFSET)?;
    Some(flags & ADHOC != 0)
}

/// Where the signature of thin `data` says what was signed.
fn code_directory(data: &[u8]) -> Option<usize> {
    let mut command = HEADER_LEN;
    while read_u32(data, command)? != LC_CODE_SIGNATURE {
        command += read_u32(data, command + 4).filter(|&size| size > 0)? as usize;
    }
    let signature = read_u32(data, command + 8)? as usize;
    if be(data, signature)? != SIGNATURE_MAGIC {
        return None;
    }
    let part = (0..be(data, signature + 8)? as usize)
        .map(|i| signature + PARTS_OFFSET + i * PART_LEN)
        .find(|&part| be(data, part) == Some(CODE_DIRECTORY))?;
    let directory = signature + be(data, part + 4)? as usize;
    (be(data, directory)? == CODE_DIRECTORY_MAGIC).then_some(directory)
}

fn be(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

mod tests {
    use super::*;
    use crate::macho::testing::{TEXT_OFFSET, for_cpu, image, universal, unsigned};
    use crate::macho::{CPU_TYPE_ARM64, CPU_TYPE_X86_64};
    use crate::patch::{Codesign, Signer};
    use crate::testing::tempdir;
    use crate::video_decoder::testing::{x86_64, x86_64_changed_in_place};

    /// A made-up binary for `cpu` as codesign signs it ad hoc.
    fn ad_hoc(cpu: u32) -> Vec<u8> {
        let dir = tempdir();
        let path = dir.path().join("made-up.so");
        let data = for_cpu(unsigned(&image(&[0x90; 64], &[0; 16])), cpu);
        fs::write(&path, data).unwrap();
        Codesign.sign(&path, None).unwrap();
        fs::read(&path).unwrap()
    }

    /// The same as its maker would sign it: not ad hoc.
    fn by_its_maker(cpu: u32) -> Vec<u8> {
        let mut data = ad_hoc(cpu);
        let flags = code_directory(&data).unwrap() + FLAGS_OFFSET;
        data[flags..flags + 4].fill(0);
        data
    }

    #[test]
    fn a_binary_signed_ad_hoc_is_changed_and_one_its_maker_signed_is_not() {
        for cpu in [CPU_TYPE_X86_64, CPU_TYPE_ARM64] {
            assert!(changed(&ad_hoc(cpu)).is_some());
            // Whatever it holds: a new build has to reach the test.
            let mut unknown = by_its_maker(cpu);
            assert_eq!(changed(&unknown), None);
            unknown[TEXT_OFFSET] ^= 0xFF;
            assert_eq!(changed(&unknown), None);
        }
        let (intel, arm) = (by_its_maker(CPU_TYPE_X86_64), by_its_maker(CPU_TYPE_ARM64));
        assert_eq!(changed(&universal(&[intel.clone(), arm])), None);
        assert!(changed(&universal(&[intel, ad_hoc(CPU_TYPE_ARM64)])).is_some());
    }

    /// Cuvee signs what it changes, so a signature that is missing or
    /// cannot be read is not its doing.
    #[test]
    fn a_binary_without_a_readable_signature_is_left_to_the_test() {
        let data = image(&[0x90; 64], &[0; 16]);
        assert_eq!(changed(&data), None);
        assert_eq!(changed(&unsigned(&data)), None);
    }

    #[test]
    fn a_dll_without_a_certificate_is_changed_and_one_with_it_is_not() {
        assert_eq!(changed(&x86_64()), None);
        // Other bytes under the certificate it came with.
        assert_eq!(changed(&x86_64_changed_in_place()), None);
        let unsigned = authenticode::unsigned(&x86_64()).unwrap();
        assert!(changed(&unsigned).is_some());
    }

    #[test]
    fn a_launcher_with_any_of_cuvee_s_lines_is_changed_and_another_is_not() {
        // Two edits may sit on either side of one line.
        let mut anchors: Vec<&str> = script::EDITS.iter().map(|edit| edit.anchor).collect();
        anchors.sort_unstable();
        anchors.dedup();
        let shipped = format!("#!/usr/bin/perl\n{}\n", anchors.join("\n"));
        let original = shipped.as_bytes();
        assert_eq!(changed(original), None);
        assert_eq!(changed(b"#!/usr/bin/perl\nexit 0;\n"), None);
        for edit in script::EDITS {
            let lines = edit.lines.join("\n");
            let both = match edit.side {
                script::Side::Before => format!("{lines}\n{}", edit.anchor),
                script::Side::After => format!("{}\n{lines}", edit.anchor),
            };
            let edited = shipped.replace(edit.anchor, &both);
            assert!(changed(edited.as_bytes()).is_some(), "{}", edit.label);
        }
    }

    #[test]
    fn one_changed_file_among_several_is_enough_to_skip() {
        let dir = tempdir();
        let path = |name: &str, data: Vec<u8>| {
            let path = dir.path().join(name);
            fs::write(&path, data).unwrap();
            path
        };
        let shipped = path("shipped.so", by_its_maker(CPU_TYPE_X86_64));
        let changed = path("changed.so", ad_hoc(CPU_TYPE_X86_64));
        let missing = dir.path().join("missing.so");
        assert!(as_shipped("a test", [&*shipped, &missing]));
        assert!(!as_shipped("a test", [&*changed, &shipped]));
    }
}
