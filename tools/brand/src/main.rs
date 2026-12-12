//! Draws Cuvee's artwork with meo-canvas. Run through `just brand`, which
//! writes it to `assets/brand`; `assets/brand/README.md` says what each file
//! is.

mod banner;
mod icon;

use std::path::Path;
use std::process::ExitCode;

use meo_canvas::{EncodeOptions, Format, Renderer, Root};

use icon::{MASTER, Motion};

const USAGE: &str = "usage: cuvee-brand <folder>";

/// The master's path in the folder: inside the Icon Composer document the
/// app icon is compiled from, under the name its `icon.json` refers to.
const ICON_IMAGE: &str = "AppIcon.icon/Assets/icon.png";
const ICON_JSON_PATH: &str = "AppIcon.icon/icon.json";
/// One full-bleed layer on a field of the art's darkest graphite, which
/// shows only if the layer ever fails to cover it.
const ICON_JSON: &str = r#"{
  "fill" : {
    "solid" : "srgb:0.06275,0.07059,0.09412,1.00000"
  },
  "groups" : [
    {
      "layers" : [
        {
          "image-name" : "icon.png",
          "name" : "bubble"
        }
      ]
    }
  ],
  "supported-platforms" : {
    "squares" : [
      "macOS"
    ]
  }
}
"#;

/// The animated icon's side: the largest it is shown at in a page.
const LOOP_SIZE: f32 = 256.0;
/// Frames per second for the loops: smooth for motion this slow.
const FPS: f32 = 25.0;
/// Frames in one loop: 2.4 s at [`FPS`], one unhurried breath.
const FRAMES: u32 = 60;
/// Lossy WebP quality: no banding visible in the icon's glow at this
/// setting.
const WEBP_QUALITY: f32 = 0.9;

/// The fonts the banner sets its text in, each in a folder beside its
/// licence. Bundled, so every machine draws the same pixels.
const FONTS: [(&str, &str); 1] = [(
    banner::TEXT_FONT,
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fonts/dmsans/DMSans[opsz,wght].ttf"
    ),
)];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// What the command does with its arguments.
fn run(args: &[String]) -> Result<(), String> {
    match args {
        [folder] => write_all(Path::new(folder)),
        _ => Err(USAGE.to_owned()),
    }
}

fn write_all(folder: &Path) -> Result<(), String> {
    for (file, bytes) in artwork(&renderer()?)? {
        write(&folder.join(file), &bytes)?;
    }
    Ok(())
}

/// A renderer that knows the banner's fonts.
fn renderer() -> Result<Renderer, String> {
    let mut renderer = Renderer::new();
    for (family, file) in FONTS {
        renderer
            .register_font(family, file)
            .map_err(|e| format!("{file}: {e}"))?;
    }
    Ok(renderer)
}

/// Every file `just brand` writes, by its path in the folder.
fn artwork(renderer: &Renderer) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let master = render_png(renderer, icon::draw(MASTER, false, Motion::REST))?;
    let icon_loop = Root::new(LOOP_SIZE)
        .height(LOOP_SIZE)
        .pages(FRAMES)
        .page_builder(|page| icon::square(LOOP_SIZE, true, Motion::at(page.cycle)));
    Ok(vec![
        (ICON_IMAGE, master),
        (ICON_JSON_PATH, ICON_JSON.as_bytes().to_vec()),
        ("icon-loop.webp", webp(renderer, icon_loop)?),
        (
            "banner-dark.webp",
            webp(renderer, banner::draw(banner::DARK, FRAMES))?,
        ),
        (
            "banner-light.webp",
            webp(renderer, banner::draw(banner::LIGHT, FRAMES))?,
        ),
        (
            "banner.webp",
            webp(renderer, banner::draw(banner::NEUTRAL, FRAMES))?,
        ),
        (
            "banner.png",
            render_png(renderer, banner::draw(banner::NEUTRAL, 1))?,
        ),
    ])
}

/// Renders a picture and encodes it as PNG.
pub(crate) fn render_png(renderer: &Renderer, root: Root) -> Result<Vec<u8>, String> {
    root.render(renderer)
        .and_then(|mut canvas| canvas.to_buffer(Format::Png))
        .map_err(|e| e.to_string())
}

/// Renders a sequence and encodes it as an endless lossy WebP at [`FPS`].
fn webp(renderer: &Renderer, root: Root) -> Result<Vec<u8>, String> {
    let options = EncodeOptions {
        fps: Some(FPS),
        quality: Some(WEBP_QUALITY),
        ..EncodeOptions::default()
    };
    root.render(renderer)
        .and_then(|mut canvas| canvas.to_buffer_with(Format::Webp, &options))
        .map_err(|e| e.to_string())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("{} could not be created: {e}", parent.display()))?;
    }
    std::fs::write(path, bytes)
        .map_err(|e| format!("{} could not be written: {e}", path.display()))?;
    println!("{} {} KiB", path.display(), bytes.len().div_ceil(1024));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where `just brand` writes, from this crate.
    const COMMITTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/brand");
    /// The folder in the system's temporary folder that holds every test's
    /// scratch folder, as `cuvee_core::testing::tempdir` names it.
    const TEST_ROOT: &str = "cuvee-tests";

    /// A scratch folder, `$TMPDIR/cuvee-tests/<pid>-brand`. This crate is
    /// outside the workspace and cannot use `cuvee_core::testing::tempdir`,
    /// so it names its folder the same way: what a stopped run leaves is
    /// removed by the next workspace test run's sweep.
    fn scratch() -> std::path::PathBuf {
        #[expect(
            clippy::disallowed_methods,
            reason = "names the folder as cuvee_core::testing::tempdir does"
        )]
        let root = std::env::temp_dir().join(TEST_ROOT);
        root.join(format!("{}-brand", std::process::id()))
    }

    /// Every file is compared byte for byte: the fonts are bundled and the
    /// encoders are deterministic, so a change to the drawing fails here
    /// until it is looked at and redrawn with `just brand`.
    #[test]
    fn the_committed_artwork_is_what_the_code_draws() {
        for (file, drawn) in artwork(&renderer().unwrap()).unwrap() {
            let committed = std::fs::read(Path::new(COMMITTED).join(file)).unwrap();
            assert!(
                drawn == committed,
                "{file} differs from the committed one: run `just brand`"
            );
        }
    }

    #[test]
    fn writes_every_file_into_the_folder_it_is_given() {
        let folder = scratch();
        run(&[folder.display().to_string()]).unwrap();
        let mut written: Vec<String> = walk(&folder)
            .iter()
            .map(|path| path.strip_prefix(&folder).unwrap().display().to_string())
            .collect();
        written.sort();
        let json = std::fs::read(folder.join(ICON_JSON_PATH)).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(
            written,
            [
                ICON_IMAGE,
                ICON_JSON_PATH,
                "banner-dark.webp",
                "banner-light.webp",
                "banner.png",
                "banner.webp",
                "icon-loop.webp",
            ]
        );
        assert_eq!(json, ICON_JSON.as_bytes());
    }

    fn walk(folder: &Path) -> Vec<std::path::PathBuf> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(walk(&path));
            } else {
                files.push(path);
            }
        }
        files
    }

    #[test]
    fn refuses_anything_but_one_folder() {
        assert_eq!(run(&[]), Err(USAGE.to_owned()));
        assert_eq!(
            run(&["a".to_owned(), "b".to_owned()]),
            Err(USAGE.to_owned())
        );
    }

    #[test]
    fn the_icon_document_names_the_image_written_into_it() {
        let name = Path::new(ICON_IMAGE).file_name().unwrap().to_str().unwrap();
        assert!(ICON_JSON.contains(&format!("\"image-name\" : \"{name}\"")));
    }
}
