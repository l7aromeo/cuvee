//! Signing and checking PE files built byte by byte, with throwaway chains.
//! When `CUVEE_OSSLSIGNCODE` names an `osslsigncode` binary, its own
//! `verify` checks the signatures too.

use std::path::PathBuf;
use std::process::Command;

use cms::signed_data::SignerInfo;

use super::*;
use crate::signing::testing::{identity, other_identity};

/// `IMAGE_FILE_MACHINE_I386` and `IMAGE_FILE_MACHINE_AMD64`.
const I386: u16 = 0x014c;
const AMD64: u16 = 0x8664;
/// Where the PE header starts, and the file alignment of sections.
const PE_HEADER: usize = 0x40;
const FILE_ALIGNMENT: usize = 0x200;

/// A minimal DLL: headers, `sections` sections of one file-aligned block
/// each, then `overlay` bytes after them.
fn pe(machine: u16, sections: usize, overlay: usize) -> Vec<u8> {
    let wide = machine == AMD64;
    let optional_size: usize = if wide { 240 } else { 224 };
    let mut out = vec![0; FILE_ALIGNMENT];
    out[..2].copy_from_slice(b"MZ");
    out[0x3c..0x40].copy_from_slice(&(PE_HEADER as u32).to_le_bytes());
    let mut header = Vec::new();
    header.extend_from_slice(b"PE\0\0");
    header.extend_from_slice(&machine.to_le_bytes());
    header.extend_from_slice(&(sections as u16).to_le_bytes());
    header.extend_from_slice(&[0; 12]);
    header.extend_from_slice(&(optional_size as u16).to_le_bytes());
    header.extend_from_slice(&0x2102u16.to_le_bytes());

    let mut optional = vec![0u8; optional_size];
    let put16 = |o: &mut [u8], at: usize, v: u16| o[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let put32 = |o: &mut [u8], at: usize, v: u32| o[at..at + 4].copy_from_slice(&v.to_le_bytes());
    put16(&mut optional, 0, if wide { 0x20b } else { 0x10b });
    put32(&mut optional, 32, 0x1000);
    put32(&mut optional, 36, FILE_ALIGNMENT as u32);
    put16(&mut optional, 40, 6);
    put16(&mut optional, 48, 6);
    put32(&mut optional, 56, 0x1000 * (sections as u32 + 1));
    put32(&mut optional, 60, FILE_ALIGNMENT as u32);
    put16(&mut optional, 68, 3);
    put32(&mut optional, if wide { 108 } else { 92 }, 16);
    header.extend_from_slice(&optional);

    for index in 0..sections {
        let mut section = [0u8; 40];
        section[..5].copy_from_slice(b".data");
        section[8..12].copy_from_slice(&(FILE_ALIGNMENT as u32).to_le_bytes());
        section[12..16].copy_from_slice(&(0x1000 * (index as u32 + 1)).to_le_bytes());
        section[16..20].copy_from_slice(&(FILE_ALIGNMENT as u32).to_le_bytes());
        section[20..24].copy_from_slice(&((FILE_ALIGNMENT * (index + 1)) as u32).to_le_bytes());
        section[36..40].copy_from_slice(&0xc000_0040u32.to_le_bytes());
        header.extend_from_slice(&section);
    }
    out[PE_HEADER..PE_HEADER + header.len()].copy_from_slice(&header);
    for index in 0..sections {
        out.extend((0..FILE_ALIGNMENT).map(|i| (i * 7 + index * 13) as u8));
    }
    out.extend((0..overlay).map(|i| (i * 3) as u8));
    out
}

fn dll() -> Vec<u8> {
    pe(AMD64, 2, 0)
}

fn offsets(image: &[u8]) -> ::authenticode::PeOffsets {
    with_pe(image, |pe| pe.offsets()).unwrap().unwrap()
}

fn read_u32(image: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(image[at..at + 4].try_into().unwrap())
}

/// Where the certificate table starts and how long it is.
fn table(image: &[u8]) -> (usize, usize) {
    let dir = offsets(image).security_data_dir;
    (
        read_u32(image, dir) as usize,
        read_u32(image, dir + 4) as usize,
    )
}

fn state(image: &[u8]) -> SignatureState {
    pe_signature(image, identity().root()).unwrap()
}

fn invalid(why: &str) -> SignatureState {
    SignatureState::Invalid { why: why.into() }
}

/// `signed` with its SignedData changed by `change` and embedded again.
fn rewrite(signed: &[u8], change: impl FnOnce(&mut SignedData)) -> Vec<u8> {
    let (start, length) = table(signed);
    let entry = &signed[start..start + length];
    let der_length = read_u32(entry, 0) as usize;
    let der = &entry[WIN_CERTIFICATE_HEADER..der_length];
    let mut reader = x509_cert::der::SliceReader::new(der).unwrap();
    let content = <ContentInfo as x509_cert::der::Decode>::decode(&mut reader).unwrap();
    let mut data: SignedData = content.content.decode_as().unwrap();
    change(&mut data);
    let der = ContentInfo {
        content_type: SIGNED_DATA,
        content: Any::encode_from(&data).unwrap(),
    }
    .to_der()
    .unwrap();
    embed(without_signature(signed).unwrap(), &der).unwrap()
}

/// Changes the one signer info in `data`.
fn change_signer(data: &mut SignedData, change: impl FnOnce(&mut SignerInfo)) {
    let mut info = data.signer_infos.0.get(0).unwrap().clone();
    change(&mut info);
    data.signer_infos = SignerInfos(SetOfVec::from_iter([info]).unwrap());
}

#[test]
fn a_signed_dll_reads_as_ours_in_both_pe_formats() {
    for machine in [AMD64, I386] {
        let image = pe(machine, 2, 0);
        assert_eq!(state(&image), SignatureState::Unsigned, "{machine:x}");
        let signed = sign_pe(&image, identity()).unwrap();
        assert_eq!(state(&signed), SignatureState::Ours, "{machine:x}");
        assert_eq!(&signed[..PE_HEADER], &image[..PE_HEADER]);
        let (start, length) = table(&signed);
        assert_eq!((start, start + length), (image.len(), signed.len()));
        assert_eq!(length % ALIGNMENT, 0);
        assert_eq!(read_u32(&signed, start) as usize, length);
        assert_eq!(&signed[start + 4..start + 8], &[0x00, 0x02, 0x02, 0x00]);
    }
}

#[test]
fn the_signature_is_one_authenticode_signer_with_the_whole_chain() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let signature = with_pe(&signed, |pe| {
        AttributeCertificateIterator::new(pe)
            .unwrap()
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .get_authenticode_signature()
            .unwrap()
    })
    .unwrap();
    let certificates: Vec<_> = signature.certificates().cloned().collect();
    assert_eq!(certificates.len(), 2);
    assert!(certificates.contains(identity().leaf()));
    assert!(certificates.contains(identity().root()));
    assert_eq!(signature.digest_algorithm().oid, SHA256);
    let attributes = signature.signer_info().signed_attrs.as_ref().unwrap();
    let find = |oid| {
        attributes
            .iter()
            .find(|attribute| attribute.oid == oid)
            .map(|attribute| attribute.values.get(0).unwrap().to_der().unwrap())
    };
    assert_eq!(
        find(SPC_STATEMENT_TYPE).unwrap(),
        Any::encode_from(&vec![SPC_INDIVIDUAL_SP_KEY_PURPOSE])
            .unwrap()
            .to_der()
            .unwrap()
    );
    assert_eq!(find(SPC_SP_OPUS_INFO).unwrap(), EMPTY_SEQUENCE);
    assert!(find(MESSAGE_DIGEST).is_some());
}

#[test]
fn the_signed_content_describes_a_pe_image_with_its_digest() {
    let image = dll();
    let signed = sign_pe(&image, identity()).unwrap();
    let (start, length) = table(&signed);
    let entry = &signed[start..start + length];
    let der = &entry[WIN_CERTIFICATE_HEADER..read_u32(entry, 0) as usize];
    let mut reader = x509_cert::der::SliceReader::new(der).unwrap();
    let content = <ContentInfo as x509_cert::der::Decode>::decode(&mut reader).unwrap();
    assert_eq!(content.content_type, SIGNED_DATA);
    // The entry, whose length its header gives, is the header and the
    // DER, padded only up to alignment.
    let der_length = content.to_der().unwrap().len();
    assert_eq!(read_u32(entry, 0) as usize, length);
    assert_eq!(
        length,
        (der_length + WIN_CERTIFICATE_HEADER).next_multiple_of(ALIGNMENT)
    );
    let data: SignedData = content.content.decode_as().unwrap();
    assert_eq!(data.version, CmsVersion::V1);
    let indirect: SpcIndirectDataContent = data
        .encap_content_info
        .econtent
        .unwrap()
        .decode_as()
        .unwrap();
    assert_eq!(indirect.data.value_type, SPC_PE_IMAGE_DATA);
    assert_eq!(
        indirect.data.value.to_der().unwrap(),
        SPC_PE_IMAGE_DATA_VALUE
    );
    let unsigned_digest = with_pe(&image, |pe| file_digest(pe)).unwrap().unwrap();
    assert_eq!(indirect.message_digest.digest.as_bytes(), unsigned_digest);
}

#[test]
fn a_file_of_unaligned_length_is_padded_before_it_is_signed() {
    let image = pe(AMD64, 1, 5);
    let signed = sign_pe(&image, identity()).unwrap();
    let (start, _) = table(&signed);
    assert_eq!(start, image.len().next_multiple_of(ALIGNMENT));
    assert_eq!(
        &signed[FILE_ALIGNMENT..image.len()],
        &image[FILE_ALIGNMENT..]
    );
    assert!(signed[image.len()..start].iter().all(|b| *b == 0));
    assert_eq!(state(&signed), SignatureState::Ours);
}

#[test]
fn signing_again_replaces_the_signature() {
    let image = dll();
    let once = sign_pe(&image, identity()).unwrap();
    let twice = sign_pe(&once, identity()).unwrap();
    assert_eq!(state(&twice), SignatureState::Ours);
    assert_eq!(table(&twice).0, image.len());
    let by_other = sign_pe(&once, other_identity()).unwrap();
    assert_eq!(table(&by_other).0, image.len());
    assert_eq!(
        pe_signature(&by_other, other_identity().root()).unwrap(),
        SignatureState::Ours
    );
}

#[test]
fn a_file_changed_after_signing_is_invalid() {
    let mut signed = sign_pe(&dll(), identity()).unwrap();
    signed[FILE_ALIGNMENT + 10] ^= 1;
    assert_eq!(
        state(&signed),
        invalid("the file changed after it was signed")
    );
}

#[test]
fn the_checksum_is_outside_the_digest() {
    let mut signed = sign_pe(&dll(), identity()).unwrap();
    let at = offsets(&signed).check_sum;
    signed[at] ^= 0xff;
    assert_eq!(state(&signed), SignatureState::Ours);
}

#[test]
fn a_signature_by_another_root_is_someone_else_s() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let mut elsewhere = other_identity().root().clone();
    elsewhere.tbs_certificate.subject = std::str::FromStr::from_str("CN=Someone Else").unwrap();
    assert_eq!(
        pe_signature(&signed, &elsewhere).unwrap(),
        SignatureState::Others
    );
}

#[test]
fn a_signature_naming_this_root_but_issued_by_another_key_is_invalid() {
    let signed = sign_pe(&dll(), other_identity()).unwrap();
    assert_eq!(
        state(&signed),
        invalid("its signer's certificate was not issued by this root")
    );
}

#[test]
fn a_damaged_signer_signature_is_invalid() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let damaged = rewrite(&signed, |data| {
        change_signer(data, |info| {
            let mut bytes = info.signature.as_bytes().to_vec();
            bytes[0] ^= 1;
            info.signature = OctetString::new(bytes).unwrap();
        });
    });
    assert_eq!(
        state(&damaged),
        invalid("its signature does not match what it signs")
    );
}

#[test]
fn a_signer_info_that_names_rsa_encryption_still_holds() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let renamed = rewrite(&signed, |data| {
        change_signer(data, |info| info.signature_algorithm.oid = RSA_ENCRYPTION);
    });
    assert_eq!(state(&renamed), SignatureState::Ours);
}

#[test]
fn each_part_of_the_signer_info_must_hold() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let wrong_digest = |info: &mut SignerInfo| {
        let attributes: Vec<Attribute> = info
            .signed_attrs
            .clone()
            .unwrap()
            .into_vec()
            .into_iter()
            .map(|mut attribute| {
                if attribute.oid == MESSAGE_DIGEST {
                    let value = Any::encode_from(&OctetString::new([0u8; 32]).unwrap()).unwrap();
                    attribute.values = SetOfVec::from_iter([value]).unwrap();
                }
                attribute
            })
            .collect();
        info.signed_attrs = Some(SetOfVec::from_iter(attributes).unwrap());
    };
    let no_digest = |info: &mut SignerInfo| {
        let attributes: Vec<Attribute> = info
            .signed_attrs
            .clone()
            .unwrap()
            .into_vec()
            .into_iter()
            .map(|mut attribute| {
                if attribute.oid == MESSAGE_DIGEST {
                    attribute.oid = SPC_SP_OPUS_INFO;
                    attribute.oid = ObjectIdentifier::new_unwrap("1.2.3.4");
                }
                attribute
            })
            .collect();
        info.signed_attrs = Some(SetOfVec::from_iter(attributes).unwrap());
    };
    type Change<'a> = &'a dyn Fn(&mut SignerInfo);
    let cases: [(&str, Change); 4] = [
        ("another signature algorithm", &|info| {
            info.signature_algorithm.oid = SHA256
        }),
        ("no signed attributes", &|info| info.signed_attrs = None),
        ("a wrong message digest", &wrong_digest),
        ("a message digest that is not an octet string", &|info| {
            let attributes: Vec<Attribute> = info
                .signed_attrs
                .clone()
                .unwrap()
                .into_vec()
                .into_iter()
                .map(|mut attribute| {
                    if attribute.oid == MESSAGE_DIGEST {
                        attribute.values = SetOfVec::from_iter([Any::null()]).unwrap();
                    }
                    attribute
                })
                .collect();
            info.signed_attrs = Some(SetOfVec::from_iter(attributes).unwrap());
        }),
    ];
    for (what, change) in cases {
        let changed = rewrite(&signed, |data| change_signer(data, change));
        assert_eq!(
            state(&changed),
            invalid("its signature does not match what it signs"),
            "{what}"
        );
    }
    // Without a message digest the signature cannot be read at all.
    let changed = rewrite(&signed, |data| change_signer(data, no_digest));
    assert_eq!(state(&changed), invalid("its signature cannot be read"));
}

#[test]
fn a_digest_other_than_sha256_is_invalid() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let sha1 = ObjectIdentifier::new_unwrap("1.3.14.3.2.26");
    let changed = rewrite(&signed, |data| {
        let mut indirect: SpcIndirectDataContent = data
            .encap_content_info
            .econtent
            .as_ref()
            .unwrap()
            .decode_as()
            .unwrap();
        indirect.message_digest.digest_algorithm.oid = sha1;
        data.encap_content_info.econtent = Some(Any::encode_from(&indirect).unwrap());
    });
    assert_eq!(state(&changed), invalid("its digest is not SHA-256"));
}

#[test]
fn a_signer_digest_algorithm_other_than_sha256_is_invalid() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let sha1 = AlgorithmIdentifierOwned {
        oid: ObjectIdentifier::new_unwrap("1.3.14.3.2.26"),
        parameters: None,
    };
    let changed = rewrite(&signed, |data| {
        change_signer(data, |info| info.digest_alg = sha1.clone());
        data.digest_algorithms = SetOfVec::from_iter([sha1]).unwrap();
    });
    assert_eq!(
        state(&changed),
        invalid("its signature does not match what it signs")
    );
}

#[test]
fn a_signature_without_the_signer_certificate_is_invalid() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let missing = invalid("its signature does not include the signer's certificate");
    let root_only = rewrite(&signed, |data| {
        let root = CertificateChoices::Certificate(identity().root().clone());
        data.certificates = Some(CertificateSet(SetOfVec::from_iter([root]).unwrap()));
    });
    assert_eq!(state(&root_only), missing);
    let other_serial = rewrite(&signed, |data| {
        change_signer(data, |info| {
            info.sid = SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
                issuer: identity().leaf().tbs_certificate.issuer.clone(),
                serial_number: x509_cert::serial_number::SerialNumber::new(&[0x7f; 8]).unwrap(),
            });
        });
    });
    assert_eq!(state(&other_serial), missing);
    let other_issuer = rewrite(&signed, |data| {
        change_signer(data, |info| {
            info.sid = SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
                issuer: identity().leaf().tbs_certificate.subject.clone(),
                serial_number: identity().leaf().tbs_certificate.serial_number.clone(),
            });
        });
    });
    assert_eq!(state(&other_issuer), missing);
    let by_key_id = rewrite(&signed, |data| {
        change_signer(data, |info| {
            info.sid = SignerIdentifier::SubjectKeyIdentifier(
                x509_cert::ext::pkix::SubjectKeyIdentifier(OctetString::new([1u8; 20]).unwrap()),
            );
        });
    });
    assert_eq!(state(&by_key_id), missing);
}

#[test]
fn a_certificate_is_trusted_only_with_sha256_rsa_by_the_issuer_s_key() {
    let (root, leaf) = (identity().root(), identity().leaf());
    assert!(issued_by(leaf, root));
    let mut renamed = leaf.clone();
    renamed.signature_algorithm.oid = RSA_ENCRYPTION;
    assert!(!issued_by(&renamed, root));
    let mut changed = leaf.clone();
    changed.tbs_certificate.subject = std::str::FromStr::from_str("CN=Changed").unwrap();
    assert!(!issued_by(&changed, root));
    let mut keyless = root.clone();
    keyless
        .tbs_certificate
        .subject_public_key_info
        .subject_public_key = x509_cert::der::asn1::BitString::from_bytes(&[1, 2, 3]).unwrap();
    assert!(!issued_by(leaf, &keyless));
}

#[test]
fn a_damaged_certificate_table_is_invalid() {
    let signed = sign_pe(&dll(), identity()).unwrap();
    let dir = offsets(&signed).security_data_dir;
    let (start, length) = table(&signed);
    let damaged = invalid("its certificate table is damaged");

    let mut short = signed.clone();
    short[dir + 4..dir + 8].copy_from_slice(&((length - 8) as u32).to_le_bytes());
    assert_eq!(state(&short), damaged);

    let mut outside = signed.clone();
    outside[dir..dir + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(state(&outside), damaged);

    let mut header_only = signed[..start].to_vec();
    header_only.extend_from_slice(&[0; 8]);
    header_only[dir + 4..dir + 8].copy_from_slice(&8u32.to_le_bytes());
    assert_eq!(state(&header_only), damaged);

    let mut garbage = signed.clone();
    garbage[start + WIN_CERTIFICATE_HEADER] ^= 0xff;
    assert_eq!(state(&garbage), invalid("its signature cannot be read"));

    let mut bad_length = signed.clone();
    bad_length[start..start + 4].copy_from_slice(&4u32.to_le_bytes());
    assert_eq!(state(&bad_length), damaged);
}

#[test]
fn a_table_that_does_not_end_the_file_is_refused() {
    let mut signed = sign_pe(&dll(), identity()).unwrap();
    signed.extend_from_slice(&[0; 8]);
    assert_eq!(
        sign_pe(&signed, identity()).unwrap_err(),
        AuthenticodeError::TableNotLast
    );
}

#[test]
fn a_file_that_is_not_pe_is_refused() {
    let elf = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0".repeat(8);
    let cut = dll()[..PE_HEADER + 10].to_vec();
    for image in [&b""[..], b"MZ", &elf, &cut] {
        assert!(
            matches!(sign_pe(image, identity()), Err(AuthenticodeError::NotPe(_))),
            "{:02x?}",
            &image[..image.len().min(4)]
        );
        assert!(matches!(
            pe_signature(image, identity().root()),
            Err(AuthenticodeError::NotPe(_))
        ));
    }
}

#[test]
fn the_checksum_is_the_folded_word_sum_plus_the_length() {
    // 0x0001 + 0xffff folds to 0x0001; the field at 4..8 counts as zero;
    // the odd last byte is a word of its own; then the 9 bytes' length.
    let image = [0x01, 0x00, 0xff, 0xff, 0xaa, 0xbb, 0xcc, 0xdd, 0x02];
    assert_eq!(checksum(&image, 4), Some(0x0001 + 0x0002 + 9));
    // With the field at 0..4: 0xbbaa + 0xddcc = 0x19976 folds to 0x9977.
    assert_eq!(checksum(&image, 0), Some(0x9977 + 0x0002 + 9));
    assert_eq!(checksum(&[], 0), Some(0));
}

#[test]
fn a_signed_file_carries_its_own_checksum() {
    let signed = sign_pe(&pe(I386, 3, 3), identity()).unwrap();
    let at = offsets(&signed).check_sum;
    assert_eq!(read_u32(&signed, at), checksum(&signed, at).unwrap());
    assert_ne!(read_u32(&signed, at), 0);
}

#[test]
fn osslsigncode_agrees_when_it_is_available() {
    let Some(tool) = std::env::var_os("CUVEE_OSSLSIGNCODE").map(PathBuf::from) else {
        eprintln!("CUVEE_OSSLSIGNCODE is not set; osslsigncode's own check is skipped");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root.pem");
    let pem = {
        use x509_cert::der::EncodePem;
        identity()
            .root()
            .to_pem(x509_cert::der::pem::LineEnding::LF)
            .unwrap()
    };
    std::fs::write(&root, pem).unwrap();
    for machine in [AMD64, I386] {
        let file = dir.path().join(format!("{machine:x}.dll"));
        let signed = sign_pe(&pe(machine, 2, 5), identity()).unwrap();
        std::fs::write(&file, &signed).unwrap();
        let output = Command::new(&tool)
            .arg("verify")
            .arg("-CAfile")
            .arg(&root)
            .arg("-in")
            .arg(&file)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "{text}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(text.contains("Signature verification: ok"), "{text}");
        assert!(!text.contains("MISMATCH"), "{text}");
        // osslsigncode prints the checksum it calculates; it must be the
        // one written into the file.
        let written = read_u32(&signed, offsets(&signed).check_sum);
        assert!(
            text.lines()
                .any(|line| line.starts_with("PE checksum")
                    && line.ends_with(&format!("{written:08X}"))),
            "{written:08X}: {text}"
        );
    }
}

#[test]
fn signing_changes_only_the_checksum_and_the_certificate_table_entry() {
    let mut image = dll();
    let dir = offsets(&image).security_data_dir;
    // Fill every other data directory, the 15 around the security one.
    let first = dir - 4 * 8;
    for (index, at) in (first..first + 16 * 8).step_by(4).enumerate() {
        if !(dir..dir + 8).contains(&at) {
            image[at..at + 4].copy_from_slice(&(index as u32 + 1).to_le_bytes());
        }
    }
    let signed = sign_pe(&image, identity()).unwrap();
    let check_sum = offsets(&signed).check_sum;
    for at in 0..FILE_ALIGNMENT {
        if (check_sum..check_sum + 4).contains(&at) || (dir..dir + 8).contains(&at) {
            continue;
        }
        assert_eq!(signed[at], image[at], "byte {at:#x}");
    }
    let resigned = sign_pe(&signed, identity()).unwrap();
    assert_eq!(&resigned[first..dir], &image[first..dir]);
}
