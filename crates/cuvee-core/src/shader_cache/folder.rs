//! D3DMetal's folder for Metal's shader cache, read from the D3DMetal of
//! each GPTK folder of a runner. Cuvee's library sets it before Metal can
//! fix another (see `cuvee-cpu`'s `shader_cache::Folder`), so the format is
//! taken from D3DMetal's own strings, never written in Cuvee.

use cuvee_cpu::shader_cache::Folder;

use crate::crossover::GptkDir;
use crate::fsx::fs;
use crate::macho;
use crate::ray_tracing::d3dmetal::D3DMETAL;

/// The format every D3DMetal of `gptk` gives, exactly once in each
/// processor's code and the same in all; `None` otherwise, or when there is
/// no D3DMetal.
pub(crate) fn of(gptk: &[GptkDir]) -> Option<String> {
    let mut found: Option<Vec<u8>> = None;
    for dir in gptk {
        let data = match fs::read(dir.dir.join(D3DMETAL)) {
            Ok(data) => data,
            // A GPTK folder without D3DMetal serves no game with it.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        for slice in macho::slices(&data).ok()? {
            let format = only_folder(&data[slice.range])?;
            if found.as_ref().is_some_and(|found| *found != format) {
                return None;
            }
            found = Some(format);
        }
    }
    String::from_utf8(found?).ok()
}

/// The one string of thin `data`'s that is shaped as D3DMetal's folder.
fn only_folder(data: &[u8]) -> Option<Vec<u8>> {
    let image = macho::Image::parse(data).ok()?;
    let strings = &data[image.section("__TEXT", "__cstring")?.file_range()];
    let mut folders = strings
        .split(|&byte| byte == 0)
        .filter(|string| Folder::parse(string).is_some());
    let one = folders.next()?;
    folders.next().is_none().then(|| one.to_vec())
}

#[cfg(test)]
mod tests;
