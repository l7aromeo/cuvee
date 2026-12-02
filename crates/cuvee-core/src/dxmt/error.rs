//! Why a DXMT build could not be made ready. Each message names the file
//! or folder at fault.

/// Why a DXMT build was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DxmtError {
    #[error("{archive} could not be unpacked: {why}.")]
    Unpack { archive: String, why: String },
    /// The archive held something other than files and folders, such as a
    /// link, which could point outside the folder it was unpacked into.
    #[error("The build holds {path}, which is not a plain file or folder.")]
    UnsafeEntry { path: String },
    #[error("The build has no {file}.")]
    Missing { file: String },
    #[error("The build has more than one {folder} folder.")]
    Ambiguous { folder: String },
    #[error("{file} is not the file DXMT ships: {why}.")]
    WrongFile { file: String, why: String },
    #[error("{file} carries a signature that does not hold: {why}.")]
    BrokenSignature { file: String, why: String },
    #[error("{file} could not be signed: {why}.")]
    Signing { file: String, why: String },
    /// Direct3D 12 was asked for, but the build has no `d3d12.dll`.
    #[error("DXMT {build} has no Direct3D 12, so it was not installed.")]
    NoD3d12 { build: String },
    /// Bottles take DXMT only once Cuvee can put it into them.
    #[error("DXMT cannot go into bottles yet. Pick runners only.")]
    BottlesNotYet,
    #[error("{path} could not be read or written: {why}.")]
    Io { path: String, why: String },
    #[error(transparent)]
    Download(#[from] crate::github::GithubError),
}

pub(crate) fn io_at(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> DxmtError + '_ {
    move |error| io_error(path, error)
}

pub(crate) fn io_error(path: &std::path::Path, error: std::io::Error) -> DxmtError {
    DxmtError::Io {
        path: path.display().to_string(),
        why: error.to_string(),
    }
}
