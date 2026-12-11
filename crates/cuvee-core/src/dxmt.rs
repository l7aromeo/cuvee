//! A DXMT build made ready to install: its archive unpacked, its files
//! recognised and gathered in one known layout, its NVAPI made to tell
//! each runner kind's card, and signed.
//!
//! A build is the release archive, or the two CI artifacts of a commit.
//! Either way the files Cuvee installs are the 64-bit and 32-bit Windows
//! DLLs and the 64-bit `winemetal.so`; anything else in the archive is
//! left out.

mod error;
pub(crate) mod install;
pub(crate) mod nvapi;
pub(crate) mod payload;
mod sign;
mod unpack;

pub use error::DxmtError;
pub(crate) use error::io_error;
pub use install::{DxmtArmView, DxmtSource, DxmtView};
pub use nvapi::{AS_SHIPPED as NVAPI_AS_SHIPPED, NvapiIdentity};
pub(crate) use payload::DxmtPayload;
pub(crate) use sign::sign;
pub(crate) use unpack::{Archive, unpack};
