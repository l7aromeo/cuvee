//! Authenticode signatures on Windows PE files (DLLs), made and checked in
//! process: Wine trusts a DLL whose signature chains to a root the bottle
//! trusts, and nothing on macOS signs PE files.
//!
//! A signature is a CMS SignedData over Microsoft's `SpcIndirectDataContent`,
//! which holds the file's Authenticode digest (SHA-256 over the file minus
//! its checksum, its certificate table entry and the table itself). It is
//! appended to the file as a `WIN_CERTIFICATE`, and the PE checksum is set
//! again, as `osslsigncode` does for the scripts.

use ::authenticode::{
    AttributeCertificateIterator, AuthenticodeSignature, DigestInfo, PeTrait,
    SPC_INDIRECT_DATA_OBJID, SpcAttributeTypeAndOptionalValue, SpcIndirectDataContent,
    WIN_CERT_REVISION_2_0, WIN_CERT_TYPE_PKCS_SIGNED_DATA, authenticode_digest,
};
use cms::builder::SignerInfoBuilder;
use cms::cert::{CertificateChoices, IssuerAndSerialNumber};
use cms::content_info::{CmsVersion, ContentInfo};
use cms::signed_data::{
    CertificateSet, EncapsulatedContentInfo, SignedData, SignerIdentifier, SignerInfos,
};
use object::FileKind;
use object::read::pe::{PeFile32, PeFile64};
use rsa::RsaPublicKey;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::sha2::{Digest, Sha256};
use rsa::signature::Verifier;
use sha2::Digest as _;
use x509_cert::Certificate;
use x509_cert::attr::Attribute;
use x509_cert::builder::Builder;
use x509_cert::der::asn1::{Any, ObjectIdentifier, OctetString, SetOfVec};
use x509_cert::der::{Decode, Encode};
use x509_cert::spki::{AlgorithmIdentifierOwned, DecodePublicKey};

use crate::signing::SigningIdentity;

/// SHA-256 (RFC 5754).
const SHA256: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.101.3.4.2.1");
/// `sha256WithRSAEncryption` and `rsaEncryption`, either of which a signer
/// info or certificate may name for an RSA PKCS #1 v1.5 signature.
const SHA256_WITH_RSA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.11");
const RSA_ENCRYPTION: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.1.1");
/// CMS `id-signedData` (RFC 5652 5.1).
const SIGNED_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.7.2");
/// CMS `messageDigest` attribute (RFC 5652 11.2).
const MESSAGE_DIGEST: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.2.840.113549.1.9.4");
/// `SPC_PE_IMAGE_DATAOBJ`: the indirect data describes a PE image.
const SPC_PE_IMAGE_DATA: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.4.1.311.2.1.15");
/// `SPC_STATEMENT_TYPE_OBJID` and its value for individual code signing.
const SPC_STATEMENT_TYPE: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.4.1.311.2.1.11");
const SPC_INDIVIDUAL_SP_KEY_PURPOSE: ObjectIdentifier =
    ObjectIdentifier::new_unwrap("1.3.6.1.4.1.311.2.1.21");
/// `SPC_SP_OPUS_INFO_OBJID`: program name and URL, both left out.
const SPC_SP_OPUS_INFO: ObjectIdentifier = ObjectIdentifier::new_unwrap("1.3.6.1.4.1.311.2.1.12");
/// `SpcPeImageData` as signtool and osslsigncode write it: no flags, and a
/// file link of the BMPString `"<<<Obsolete>>>"`.
const SPC_PE_IMAGE_DATA_VALUE: &[u8] = &[
    0x30, 0x25, 0x03, 0x01, 0x00, 0xa0, 0x20, 0xa2, 0x1e, 0x80, 0x1c, 0x00, b'<', 0x00, b'<', 0x00,
    b'<', 0x00, b'O', 0x00, b'b', 0x00, b's', 0x00, b'o', 0x00, b'l', 0x00, b'e', 0x00, b't', 0x00,
    b'e', 0x00, b'>', 0x00, b'>', 0x00, b'>',
];
/// An empty `SpcSpOpusInfo`: `SEQUENCE {}`.
const EMPTY_SEQUENCE: &[u8] = &[0x30, 0x00];
/// `WIN_CERTIFICATE`'s header: `dwLength`, `wRevision`, `wCertificateType`.
const WIN_CERTIFICATE_HEADER: usize = 8;
/// The certificate table and each entry in it are 8-byte aligned.
const ALIGNMENT: usize = 8;

/// Why a file could not be signed or checked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum AuthenticodeError {
    #[error("it is not a Windows PE file: {0}")]
    NotPe(String),
    #[error("its certificate table is not at the end of the file")]
    TableNotLast,
    #[error("it is too large to sign")]
    TooLarge,
    #[error("its signature could not be made: {0}")]
    Encoding(String),
}

fn encoding(error: impl std::fmt::Display) -> AuthenticodeError {
    AuthenticodeError::Encoding(error.to_string())
}

/// Whose signature a file carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureState {
    Unsigned,
    /// A valid signature by a leaf the given root issued, over this file.
    Ours,
    /// A signature by someone else, such as Apple. It is not checked.
    Others,
    /// A signature that names the given root but does not hold: the file
    /// changed after signing, or the signature itself is damaged.
    Invalid {
        why: String,
    },
}

/// `image` signed by `identity`. A signature it already carries is
/// replaced; it must then end the file.
pub(crate) fn sign_pe(
    image: &[u8],
    identity: &SigningIdentity,
) -> Result<Vec<u8>, AuthenticodeError> {
    let mut out = without_signature(image)?;
    out.resize(out.len().next_multiple_of(ALIGNMENT), 0);
    let digest = with_pe(&out, |pe| file_digest(pe))??;
    let signature = signature_der(&digest, identity)?;
    embed(out, &signature)
}

/// `image`, unsigned and 8-byte aligned, with `signature` appended as its
/// certificate table, the table's directory entry set and the checksum
/// written again.
fn embed(mut out: Vec<u8>, signature: &[u8]) -> Result<Vec<u8>, AuthenticodeError> {
    let table_start = out.len();
    let entry = signature.len() + WIN_CERTIFICATE_HEADER;
    let padded = entry.next_multiple_of(ALIGNMENT);
    let length = u32::try_from(padded).map_err(|_| AuthenticodeError::TooLarge)?;
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&WIN_CERT_REVISION_2_0.to_le_bytes());
    out.extend_from_slice(&WIN_CERT_TYPE_PKCS_SIGNED_DATA.to_le_bytes());
    out.extend_from_slice(signature);
    out.resize(table_start + padded, 0);

    let start = u32::try_from(table_start).map_err(|_| AuthenticodeError::TooLarge)?;
    let offsets = with_pe(&out, |pe| pe.offsets())?.map_err(not_pe)?;
    write_u32(&mut out, offsets.security_data_dir, start)?;
    write_u32(&mut out, offsets.security_data_dir + 4, length)?;
    let sum = checksum(&out, offsets.check_sum).ok_or(AuthenticodeError::TooLarge)?;
    write_u32(&mut out, offsets.check_sum, sum)?;
    Ok(out)
}

/// Whose signature `image` carries, checked against `root`.
pub(crate) fn pe_signature(
    image: &[u8],
    root: &Certificate,
) -> Result<SignatureState, AuthenticodeError> {
    signature_state(image, Some(root))
}

/// Whose signature `image` carries, checked against `root` when there is
/// one; with none, every signature is someone else's.
pub(crate) fn signature_state(
    image: &[u8],
    root: Option<&Certificate>,
) -> Result<SignatureState, AuthenticodeError> {
    with_pe(image, |pe| state(pe, root))
}

fn state(pe: &dyn PeTrait, root: Option<&Certificate>) -> SignatureState {
    let invalid = |why: &str| SignatureState::Invalid {
        why: why.to_owned(),
    };
    let entries = match AttributeCertificateIterator::new(pe) {
        Ok(None) => return SignatureState::Unsigned,
        Ok(Some(entries)) => entries,
        Err(_) => return invalid("its certificate table is damaged"),
    };
    let signature = match entries.into_iter().next() {
        Some(Ok(entry)) => entry.get_authenticode_signature(),
        _ => return invalid("its certificate table is damaged"),
    };
    let Ok(signature) = signature else {
        return invalid("its signature cannot be read");
    };
    let Some(signer) = signer_certificate(&signature) else {
        return invalid("its signature does not include the signer's certificate");
    };
    let Some(root) =
        root.filter(|root| signer.tbs_certificate.issuer == root.tbs_certificate.subject)
    else {
        return SignatureState::Others;
    };
    if !issued_by(signer, root) {
        return invalid("its signer's certificate was not issued by this root");
    }
    if signature.digest_algorithm().oid != SHA256 {
        return invalid("its digest is not SHA-256");
    }
    match file_digest(pe) {
        Ok(digest) if digest == signature.digest() => {}
        _ => return invalid("the file changed after it was signed"),
    }
    if !signed_attributes_hold(&signature, signer) {
        return invalid("its signature does not match what it signs");
    }
    SignatureState::Ours
}

/// The subject of the certificate that signed `image`, as RFC 4514 writes
/// it; `None` when it is not signed or the signer cannot be read.
pub(crate) fn signer_subject(image: &[u8]) -> Option<String> {
    with_pe(image, |pe| {
        let entry = AttributeCertificateIterator::new(pe).ok()??.next()?.ok()?;
        let signature = entry.get_authenticode_signature().ok()?;
        signer_certificate(&signature).map(|signer| signer.tbs_certificate.subject.to_string())
    })
    .ok()
    .flatten()
}

/// The certificate the signer info names by issuer and serial number.
fn signer_certificate(signature: &AuthenticodeSignature) -> Option<&Certificate> {
    let SignerIdentifier::IssuerAndSerialNumber(id) = &signature.signer_info().sid else {
        return None;
    };
    signature.certificates().find(|certificate| {
        certificate.tbs_certificate.issuer == id.issuer
            && certificate.tbs_certificate.serial_number == id.serial_number
    })
}

/// Whether `issuer`'s key made `certificate`'s signature.
pub(crate) fn issued_by(certificate: &Certificate, issuer: &Certificate) -> bool {
    let Ok(tbs) = certificate.tbs_certificate.to_der() else {
        return false;
    };
    certificate.signature_algorithm.oid == SHA256_WITH_RSA
        && rsa_verifies(issuer, &tbs, certificate.signature.raw_bytes())
}

/// Whether the message digest the signer signed is that of the signed
/// content, and the signer's signature over its attributes holds.
fn signed_attributes_hold(signature: &AuthenticodeSignature, signer: &Certificate) -> bool {
    let info = signature.signer_info();
    let Some(attributes) = &info.signed_attrs else {
        return false;
    };
    let Some(content) = signature.encapsulated_content() else {
        return false;
    };
    let message_digest = attributes
        .iter()
        .find(|attribute| attribute.oid == MESSAGE_DIGEST)
        .and_then(|attribute| attribute.values.iter().next())
        .and_then(|value| value.decode_as::<OctetString>().ok());
    let algorithm = info.signature_algorithm.oid;
    let Ok(signed) = attributes.to_der() else {
        return false;
    };
    info.digest_alg.oid == SHA256
        && (algorithm == SHA256_WITH_RSA || algorithm == RSA_ENCRYPTION)
        && message_digest
            .is_some_and(|digest| digest.as_bytes() == Sha256::digest(content).as_slice())
        && rsa_verifies(signer, &signed, info.signature.as_bytes())
}

/// Whether `certificate`'s RSA key made `signature` over `message` with
/// PKCS #1 v1.5 and SHA-256.
fn rsa_verifies(certificate: &Certificate, message: &[u8], signature: &[u8]) -> bool {
    let key = certificate
        .tbs_certificate
        .subject_public_key_info
        .to_der()
        .ok()
        .and_then(|der| RsaPublicKey::from_public_key_der(&der).ok());
    let signature = Signature::try_from(signature).ok();
    match (key, signature) {
        (Some(key), Some(signature)) => VerifyingKey::<Sha256>::new(key)
            .verify(message, &signature)
            .is_ok(),
        _ => false,
    }
}

/// The DER `ContentInfo` holding the SignedData over `digest`.
fn signature_der(digest: &[u8], identity: &SigningIdentity) -> Result<Vec<u8>, AuthenticodeError> {
    let sha256 = AlgorithmIdentifierOwned {
        oid: SHA256,
        parameters: Some(Any::null()),
    };
    let indirect = SpcIndirectDataContent {
        data: SpcAttributeTypeAndOptionalValue {
            value_type: SPC_PE_IMAGE_DATA,
            value: Any::from_der(SPC_PE_IMAGE_DATA_VALUE).map_err(encoding)?,
        },
        message_digest: DigestInfo {
            digest_algorithm: sha256.clone(),
            digest: OctetString::new(digest).map_err(encoding)?,
        },
    };
    let content = EncapsulatedContentInfo {
        econtent_type: SPC_INDIRECT_DATA_OBJID,
        econtent: Some(Any::encode_from(&indirect).map_err(encoding)?),
    };

    let leaf = identity.leaf();
    let key = identity.signing_key();
    let mut signer = SignerInfoBuilder::new(
        &key,
        SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: leaf.tbs_certificate.issuer.clone(),
            serial_number: leaf.tbs_certificate.serial_number.clone(),
        }),
        sha256.clone(),
        &content,
        None,
    )
    .map_err(encoding)?;
    // SpcStatementType is a SEQUENCE OF purposes.
    let statement = vec![SPC_INDIVIDUAL_SP_KEY_PURPOSE];
    signer
        .add_signed_attribute(attribute(
            SPC_STATEMENT_TYPE,
            Any::encode_from(&statement).map_err(encoding)?,
        )?)
        .map_err(encoding)?;
    signer
        .add_signed_attribute(attribute(
            SPC_SP_OPUS_INFO,
            Any::from_der(EMPTY_SEQUENCE).map_err(encoding)?,
        )?)
        .map_err(encoding)?;
    let signer_info = signer.build::<Signature>().map_err(encoding)?;

    // Authenticode requires version 1, which CMS gives only to id-data
    // content, so SignedData is put together here rather than by
    // cms's builder.
    let certificates = [leaf, identity.root()]
        .into_iter()
        .map(|certificate| CertificateChoices::Certificate(certificate.clone()));
    let signed = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: SetOfVec::from_iter([sha256]).map_err(encoding)?,
        encap_content_info: content,
        certificates: Some(CertificateSet(
            SetOfVec::from_iter(certificates).map_err(encoding)?,
        )),
        crls: None,
        signer_infos: SignerInfos(SetOfVec::from_iter([signer_info]).map_err(encoding)?),
    };
    ContentInfo {
        content_type: SIGNED_DATA,
        content: Any::encode_from(&signed).map_err(encoding)?,
    }
    .to_der()
    .map_err(encoding)
}

fn attribute(oid: ObjectIdentifier, value: Any) -> Result<Attribute, AuthenticodeError> {
    Ok(Attribute {
        oid,
        values: SetOfVec::from_iter([value]).map_err(encoding)?,
    })
}

/// `image` without its certificate table, which must end the file, and
/// with the table's directory entry cleared.
pub(crate) fn without_signature(image: &[u8]) -> Result<Vec<u8>, AuthenticodeError> {
    let (table, offsets) = with_pe(image, |pe| (pe.certificate_table_range(), pe.offsets()))?;
    let table = table.map_err(not_pe)?;
    let offsets = offsets.map_err(not_pe)?;
    let mut out = image.to_vec();
    if let Some(table) = table {
        if table.end != image.len() {
            return Err(AuthenticodeError::TableNotLast);
        }
        out.truncate(table.start);
    }
    write_u32(&mut out, offsets.security_data_dir, 0)?;
    write_u32(&mut out, offsets.security_data_dir + 4, 0)?;
    Ok(out)
}

/// `image` as the engine leaves a Windows DLL it changed: without its
/// signature, which no longer covers it, and with the checksum written
/// again for what is left.
pub(crate) fn unsigned(image: &[u8]) -> Result<Vec<u8>, AuthenticodeError> {
    let mut out = without_signature(image)?;
    let field = checksum_field(&out)?;
    let sum = checksum(&out, field).ok_or(AuthenticodeError::TooLarge)?;
    write_u32(&mut out, field, sum)?;
    Ok(out)
}

/// Where the checksum of `image` sits, as a file offset.
pub(crate) fn checksum_field(image: &[u8]) -> Result<usize, AuthenticodeError> {
    Ok(with_pe(image, |pe| pe.offsets())?
        .map_err(not_pe)?
        .check_sum)
}

/// Whether `image` carries a certificate table, holding or not.
pub(crate) fn is_signed(image: &[u8]) -> bool {
    !matches!(signature_state(image, None), Ok(SignatureState::Unsigned))
}

/// Whether the SHA-256 signature `image` carries covers it as it is. Who
/// signed it is not checked: this tells a vendor's file as shipped from
/// one changed after signing.
pub(crate) fn digest_holds(image: &[u8]) -> bool {
    with_pe(image, |pe| {
        let Ok(Some(mut entries)) = AttributeCertificateIterator::new(pe) else {
            return false;
        };
        let Some(Ok(entry)) = entries.next() else {
            return false;
        };
        let Ok(signature) = entry.get_authenticode_signature() else {
            return false;
        };
        signature.digest_algorithm().oid == SHA256
            && file_digest(pe).is_ok_and(|digest| digest == signature.digest())
    })
    .unwrap_or(false)
}

/// The Authenticode SHA-256 digest of `pe`, hashed with sha2 0.11, the
/// digest version authenticode takes.
fn file_digest(pe: &dyn PeTrait) -> Result<Vec<u8>, AuthenticodeError> {
    let mut hasher = sha2::Sha256::new();
    authenticode_digest(pe, &mut hasher).map_err(not_pe)?;
    Ok(hasher.finalize().to_vec())
}

/// Runs `f` on `image` read as a 32- or 64-bit PE file.
fn with_pe<T>(image: &[u8], f: impl FnOnce(&dyn PeTrait) -> T) -> Result<T, AuthenticodeError> {
    match FileKind::parse(image).map_err(not_pe)? {
        FileKind::Pe32 => Ok(f(&PeFile32::parse(image).map_err(not_pe)?)),
        FileKind::Pe64 => Ok(f(&PeFile64::parse(image).map_err(not_pe)?)),
        other => Err(AuthenticodeError::NotPe(format!("it is a {other:?} file"))),
    }
}

fn not_pe(error: impl std::fmt::Display) -> AuthenticodeError {
    AuthenticodeError::NotPe(error.to_string())
}

fn write_u32(out: &mut [u8], at: usize, value: u32) -> Result<(), AuthenticodeError> {
    out.get_mut(at..at + 4)
        .ok_or_else(|| AuthenticodeError::NotPe("a header field is past its end".into()))?
        .copy_from_slice(&value.to_le_bytes());
    Ok(())
}

/// The PE checksum (as `CheckSumMappedFile` computes it): the file summed
/// as little-endian 16-bit words with carries folded back, the four bytes
/// at `field` counted as zero, plus the file's length. `None` when the
/// length does not fit 32 bits.
pub(crate) fn checksum(image: &[u8], field: usize) -> Option<u32> {
    let mut sum: u32 = 0;
    for (index, pair) in image.chunks(2).enumerate() {
        let byte = |offset: usize| {
            let at = index * 2 + offset;
            let inside = (field..field + 4).contains(&at);
            if inside {
                0
            } else {
                pair.get(offset).copied().unwrap_or(0)
            }
        };
        sum += u32::from(u16::from_le_bytes([byte(0), byte(1)]));
        sum = (sum & 0xffff) + (sum >> 16);
    }
    u32::try_from(image.len()).ok()?.checked_add(sum)
}

/// PE files built byte by byte, for tests.
#[cfg(any(test, feature = "test-support"))]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support: a panic is the test's failure"
)]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "some parts serve only core's own tests")
)]
pub(crate) mod testing {
    /// `IMAGE_FILE_MACHINE_I386` and `IMAGE_FILE_MACHINE_AMD64`.
    pub(crate) const I386: u16 = 0x014c;
    pub(crate) const AMD64: u16 = 0x8664;
    /// Where the PE header starts, and the file alignment of sections.
    pub(crate) const PE_HEADER: usize = 0x40;
    pub(crate) const FILE_ALIGNMENT: usize = 0x200;

    /// A minimal DLL: headers, `sections` sections of one file-aligned block
    /// each, then `overlay` bytes after them.
    pub(crate) fn pe(machine: u16, sections: usize, overlay: usize) -> Vec<u8> {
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
        let put16 =
            |o: &mut [u8], at: usize, v: u16| o[at..at + 2].copy_from_slice(&v.to_le_bytes());
        let put32 =
            |o: &mut [u8], at: usize, v: u32| o[at..at + 4].copy_from_slice(&v.to_le_bytes());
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

    pub(crate) fn dll() -> Vec<u8> {
        pe(AMD64, 2, 0)
    }
}

#[cfg(test)]
mod tests;
