//! Signing a gathered DXMT build: its DLLs with Cuvee's chain, which the
//! bottles trust, and `winemetal.so` ad hoc, as every changed Mach-O.
//!
//! The rules, each tested in `sign::tests`:
//!
//! 1. An unsigned DLL is signed with Cuvee's chain.
//! 2. A DLL already signed, by Cuvee or anyone else, is left as it is.
//! 3. A DLL whose signature names Cuvee's root but does not hold refuses
//!    the build.
//! 4. `winemetal.so` is signed ad hoc and its signature checked; a signer
//!    that fails refuses the build.

use crate::fsx::fs;

use super::DxmtPayload;
use super::error::{DxmtError, io_at};
use crate::authenticode::{self, SignatureState};
use crate::patch::Signer;
use crate::signing::SigningIdentity;

/// Signs `payload` in place.
pub(crate) fn sign(
    payload: &DxmtPayload,
    identity: &SigningIdentity,
    signer: &dyn Signer,
) -> Result<(), DxmtError> {
    let root = payload.root();
    for path in payload.dlls() {
        let label = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let data = fs::read(&path).map_err(io_at(&path))?;
        let state = authenticode::pe_signature(&data, identity.root()).map_err(|error| {
            DxmtError::WrongFile {
                file: label.clone(),
                why: error.to_string(),
            }
        })?;
        match state {
            SignatureState::Unsigned => {
                let signed =
                    authenticode::sign_pe(&data, identity).map_err(|error| DxmtError::Signing {
                        file: label.clone(),
                        why: error.to_string(),
                    })?;
                fs::write(&path, signed).map_err(io_at(&path))?;
            }
            SignatureState::Ours | SignatureState::Others => {}
            SignatureState::Invalid { why } => {
                return Err(DxmtError::BrokenSignature { file: label, why });
            }
        }
    }
    for lib in payload.unix_libs() {
        let label = lib.strip_prefix(root).unwrap_or(&lib).display().to_string();
        let failed = |why: String| DxmtError::Signing {
            file: label.clone(),
            why,
        };
        signer.sign(&lib, None).map_err(failed)?;
        signer.verify(&lib).map_err(failed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
