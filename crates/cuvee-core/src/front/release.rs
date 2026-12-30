//! The released Cuvee that the library in front of D3DMetal looks for.
//!
//! That library is its author's own and not open source. It works only on a
//! Mac with a Cuvee they released, so Cuvee looks for one in the same way, to
//! say why a switch that is on has no effect.
//!
//! The rules, each tested in `front::release::tests`:
//!
//! 1. What the library asks of that Cuvee stands in its file as text, for each
//!    processor, in the words of macOS's code requirements: the certificate it
//!    is signed with. A library that holds no such text works anywhere.
//! 2. It is looked for as Cuvee.app in the folders for apps, the one of all
//!    users and the user's own, and nowhere else.
//! 3. macOS judges the signature of its program. Its other files are left
//!    aside, as the library leaves them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::pattern::Pattern;

/// Cuvee in a folder for apps.
const CUVEE: &str = "Cuvee.app";
/// How a requirement names a certificate: this, the digits of its SHA-1 and a
/// quotation mark.
const CERTIFICATE: &str = "certificate leaf = H\"";
const SHA1_DIGITS: usize = 40;
const END: &str = "\"";

/// Whether the Cuvee that `library`, the bytes of its file, asks for is in one
/// of `folders`; true where it asks for none. `signed` tells whether the app at
/// a path meets a requirement.
pub(crate) fn is_there(
    library: &[u8],
    folders: &[PathBuf],
    signed: impl Fn(&Path, &str) -> bool,
) -> bool {
    requirements(library).into_iter().all(|requirement| {
        folders
            .iter()
            .any(|folder| signed(&folder.join(CUVEE), requirement))
    })
}

/// The requirements `library` holds.
fn requirements(library: &[u8]) -> BTreeSet<&str> {
    Pattern::exact(CERTIFICATE.as_bytes())
        .find_all(library)
        .into_iter()
        .filter_map(|at| {
            let len = CERTIFICATE.len() + SHA1_DIGITS + END.len();
            let text = str::from_utf8(library.get(at..at + len)?).ok()?;
            let sha1 = text.strip_prefix(CERTIFICATE)?.strip_suffix(END)?;
            sha1.bytes()
                .all(|digit| digit.is_ascii_hexdigit())
                .then_some(text)
        })
        .collect()
}

#[cfg(test)]
mod tests;
