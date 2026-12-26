//! `xtask fg-scenes`: writes the frame generator's synthetic scenes to a folder,
//! for scoring the frame generator outside the tests.

use std::fs;
use std::path::Path;

use cuvee_d3dmetal::mfg::scenes::{FRAMES, SIZES, Scene};

/// Writes every scene at every size under `folder`, as
/// `<width>x<height>/<scene>/`: `colour_<k>.rgba8`, `depth_<k>.r32f` and
/// `motion_<k>.rg32f` (little-endian floats, row by row) for each real
/// frame k, `ui.rgba8` where the scene has a UI layer, and `size`.
pub(crate) fn write(folder: &Path) -> Result<String, String> {
    let at = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let mut written = 0;
    for (width, height) in SIZES {
        for scene in Scene::ALL {
            let dir = folder.join(format!("{width}x{height}")).join(scene.name());
            fs::create_dir_all(&dir).map_err(|e| at(&dir, e))?;
            let put = |name: String, bytes: Vec<u8>| {
                let path = dir.join(name);
                fs::write(&path, bytes).map_err(|e| at(&path, e))
            };
            put("size".into(), format!("{width} {height}\n").into_bytes())?;
            for k in 0..FRAMES {
                let frame = scene.frame(width, height, k);
                put(format!("colour_{k}.rgba8"), frame.colour.concat())?;
                put(
                    format!("depth_{k}.r32f"),
                    frame.depth.iter().flat_map(|d| d.to_le_bytes()).collect(),
                )?;
                put(
                    format!("motion_{k}.rg32f"),
                    frame
                        .motion
                        .iter()
                        .flatten()
                        .flat_map(|m| m.to_le_bytes())
                        .collect(),
                )?;
            }
            if let Some(ui) = scene.ui(width, height) {
                put("ui.rgba8".into(), ui.concat())?;
            }
            written += 1;
        }
    }
    Ok(format!("wrote {written} scenes under {}", folder.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuvee_core::testing::tempdir;

    #[test]
    fn every_scene_is_written_at_every_size() {
        let dir = tempdir();
        let said = write(dir.path()).unwrap();
        assert_eq!(
            said,
            format!("wrote 12 scenes under {}", dir.path().display())
        );
        let plain = dir.path().join("646x363/plain");
        assert_eq!(fs::read_to_string(plain.join("size")).unwrap(), "646 363\n");
        let frame = Scene::Plain.frame(646, 363, 4);
        assert_eq!(
            fs::read(plain.join("colour_4.rgba8")).unwrap(),
            frame.colour.concat()
        );
        let depth = fs::read(plain.join("depth_4.r32f")).unwrap();
        assert_eq!(depth.len(), 646 * 363 * 4);
        assert_eq!(depth[..4], frame.depth[0].to_le_bytes());
        let motion = fs::read(plain.join("motion_4.rg32f")).unwrap();
        assert_eq!(motion[4..8], frame.motion[0][1].to_le_bytes());
        assert!(plain.join("ui.rgba8").is_file());
        assert!(!dir.path().join("640x360/rain/ui.rgba8").exists());
        assert!(dir.path().join("640x360/banner/colour_0.rgba8").is_file());
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_said() {
        let dir = tempdir();
        let file = dir.path().join("taken");
        fs::write(&file, "").unwrap();
        let error = write(&file).unwrap_err();
        assert!(
            error.starts_with(&file.join("640x360").join("plain").display().to_string()),
            "{error}"
        );
    }
}
