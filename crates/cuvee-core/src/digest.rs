//! Checksums written the way records, GitHub and paths spell them:
//! lower-case hex.

use crate::fsx::fs::File;
use std::io::{self, Read};
use std::path::Path;

use rsa::sha2::{Digest, Sha256};

use crate::net::CHUNK;

/// `bytes` in lower-case hex, two digits each.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of `data` in lower-case hex.
pub(crate) fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// The SHA-256 of the file at `path` in lower-case hex, read in chunks so
/// a disk image is never held in memory whole.
pub(crate) fn sha256_file_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut sum = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex(&sum.finalize()));
        }
        sum.update(&buffer[..read]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::tempdir;

    #[test]
    fn hex_is_two_lower_case_digits_a_byte() {
        assert_eq!(hex(&[0x00, 0x0a, 0xff]), "000aff");
    }

    #[test]
    fn sha256_hex_is_the_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_file_s_sha256_is_its_bytes_sha256_across_chunks() {
        let dir = tempdir();
        let path = dir.path().join("data");
        let data: Vec<u8> = (0..=u8::MAX).cycle().take(CHUNK * 2 + 7).collect();
        crate::fsx::fs::write(&path, &data).unwrap();
        assert_eq!(sha256_file_hex(&path).unwrap(), sha256_hex(&data));
    }
}
