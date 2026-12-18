//! Cuvee's frame generator through Apple's D3DMetal, outside Wine, against
//! frames made before by the generator's reference build.
//!
//! It needs D3DMetal and the scenes, neither of which the repository holds:
//! - `CUVEE_D3DMETAL`: the `D3DMetal` library inside
//!   `D3DMetal.framework/Versions/A`, from the Game Porting Toolkit.
//! - `CUVEE_FG_SCENES`: a folder of scenes. Each is a folder holding five
//!   real frames, `hudless_0` to `hudless_4` (RGBA16F), `depth_0` to
//!   `depth_4` (R32F) and `motion_0` to `motion_4` (RG16F, in pixels); a UI
//!   layer, `ui.rgba8`; `size`, its width and height; and `expected_i1.raw`
//!   to `expected_i3.raw`, the 4x phases between frames 3 and 4 (RGBA16F).
//!   The scenes are synthetic, rendered by Cuvee's own test scene.
//!
//! Without either variable the test says so and passes without running.

#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};

use cuvee_ngx::dxgi::format::{R8G8B8A8_UNORM, R16G16_FLOAT, R32_FLOAT};
use cuvee_ngx::generator::GPU_LAG;
use cuvee_ngx_shim::d3d12::state;
use cuvee_ngx_shim::harness::D3dMetal;
use cuvee_ngx_shim::interp::{FrameInputs, Generator};

/// Real frames each scene holds; the phases checked are between the last two.
const REAL_FRAMES: usize = 5;
/// 4x's phases.
const PHASES: [f32; 3] = [0.25, 0.5, 0.75];
/// Bytes per texel of R32F, RG16F and RGBA8.
const FOUR: usize = 4;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// A half-precision float's value.
fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f32::from(bits & 0x3ff);
    sign * match exponent {
        0 => fraction * 2f32.powi(-24),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15),
    }
}

fn halves(raw: &[u8]) -> impl Iterator<Item = f32> + '_ {
    raw.as_chunks::<2>()
        .0
        .iter()
        .map(|b| half(u16::from_le_bytes(*b)))
}

/// RGBA16F texels as RGBA8, as the reference build uploaded the game's
/// colour: clamped to [0, 1], scaled and rounded in single precision.
fn to_rgba8(raw: &[u8]) -> Vec<u8> {
    halves(raw)
        .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        .collect()
}

/// The RGBA8 texels a reference phase was written from. The reference
/// stored each byte b as the half nearest b / 255, and those 256 halves are
/// all different, so this undoes it exactly.
fn reference_rgba8(raw: &[u8]) -> Vec<u8> {
    halves(raw).map(|v| (v * 255.0).round() as u8).collect()
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()).into())
}

/// A generator call's failure.
fn failed(hr: i32) -> Box<dyn std::error::Error> {
    format!("generator failed: 0x{hr:08x}").into()
}

/// A scene's width and height.
fn size(scene: &Path) -> Result<(u32, u32)> {
    let text = String::from_utf8(read(&scene.join("size"))?)?;
    let mut numbers = text.split_whitespace().map(str::parse::<u32>);
    match (numbers.next(), numbers.next()) {
        (Some(width), Some(height)) => Ok((width?, height?)),
        _ => Err(format!("{}: no width and height", scene.display()).into()),
    }
}

/// The 4x phases the generator makes between the scene's last two frames.
fn generate(d3d: &mut D3dMetal, scene: &Path) -> Result<[Vec<u8>; 3]> {
    let (width, height) = size(scene)?;
    let ui = d3d.texture(width, height, R8G8B8A8_UNORM, false)?;
    d3d.upload(ui, &read(&scene.join("ui.rgba8"))?, FOUR)?;
    let output = d3d.texture(width, height, R8G8B8A8_UNORM, true)?;
    let frequency = d3d.timestamp_frequency()?;
    let mut generator: Option<Generator> = None;
    let mut phases: [Vec<u8>; 3] = Default::default();
    for k in 0..REAL_FRAMES {
        let colour = d3d.texture(width, height, R8G8B8A8_UNORM, false)?;
        let depth = d3d.texture(width, height, R32_FLOAT, false)?;
        let motion = d3d.texture(width, height, R16G16_FLOAT, false)?;
        d3d.upload(
            colour,
            &to_rgba8(&read(&scene.join(format!("hudless_{k}")))?),
            FOUR,
        )?;
        d3d.upload(depth, &read(&scene.join(format!("depth_{k}")))?, FOUR)?;
        d3d.upload(motion, &read(&scene.join(format!("motion_{k}")))?, FOUR)?;
        let inputs = FrameInputs {
            colour,
            depth,
            motion,
            ui,
            motion_scale: (1.0, 1.0),
            depth_inverted: false,
            state: state::COMMON,
        };
        // SAFETY: the device and every texture are the harness's and live
        // until it is dropped, after the generator; each list is run and
        // waited for before the next is recorded.
        unsafe {
            let g = match &mut generator {
                Some(g) => g,
                None => generator.insert(Generator::new(d3d.device, &inputs).map_err(failed)?),
            };
            g.set_inputs(&inputs).map_err(failed)?;
            g.generate(d3d.list, &PHASES).map_err(failed)?;
            for (i, phase) in phases.iter_mut().enumerate() {
                if k > 0 {
                    g.copy_out(d3d.list, i, output, state::COMMON)
                        .map_err(failed)?;
                }
                d3d.submit_and_wait()?;
                if i == 0 {
                    // The generate GPU_LAG calls back has run by now.
                    let ms = g.last_gpu_ms(frequency).map_err(failed)?;
                    assert_eq!(ms.is_some(), k as u64 >= GPU_LAG, "frame {k}: {ms:?}");
                    assert!(ms.is_none_or(|ms| ms > 0.0), "frame {k}: {ms:?}");
                }
                if k == REAL_FRAMES - 1 {
                    *phase = d3d.download(output, FOUR)?;
                }
            }
        }
    }
    drop(generator);
    Ok(phases)
}

#[test]
fn phases_match_the_reference_build() {
    let (Some(library), Some(scenes)) = (
        std::env::var_os("CUVEE_D3DMETAL"),
        std::env::var_os("CUVEE_FG_SCENES"),
    ) else {
        eprintln!(
            "skipped: set CUVEE_D3DMETAL and CUVEE_FG_SCENES to run the generator through D3DMetal"
        );
        return;
    };
    let mut scenes: Vec<PathBuf> = std::fs::read_dir(scenes)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("size").is_file())
        .collect();
    scenes.sort();
    assert!(!scenes.is_empty(), "CUVEE_FG_SCENES holds no scene");
    let mut d3d = D3dMetal::open(Path::new(&library)).unwrap();
    let mut differ = Vec::new();
    for scene in &scenes {
        let made = generate(&mut d3d, scene).unwrap();
        for (i, phase) in made.iter().enumerate() {
            let expected =
                reference_rgba8(&read(&scene.join(format!("expected_i{}.raw", i + 1))).unwrap());
            assert_eq!(phase.len(), expected.len(), "{}", scene.display());
            let wrong = phase.iter().zip(&expected).filter(|(a, b)| a != b).count();
            eprintln!(
                "{} phase {}: {wrong} of {} bytes differ",
                scene.display(),
                i + 1,
                expected.len()
            );
            if wrong > 0 {
                differ.push(format!("{} phase {}", scene.display(), i + 1));
            }
        }
    }
    assert!(differ.is_empty(), "differ from the reference: {differ:?}");
}

#[test]
fn reference_bytes_round_trip() {
    // Each byte's half, as the reference build stored it (b / 255 rounded to
    // the nearest half), comes back as that byte.
    for b in 0..=255u8 {
        let v = f32::from(b) / 255.0;
        let bits = nearest_half(v).unwrap();
        assert_eq!(reference_rgba8(&bits.to_le_bytes()), [b]);
    }
}

/// The half nearest `v`, for v in [0, 1], ties to even.
fn nearest_half(v: f32) -> Option<u16> {
    (0..=0x3c00u16).min_by(|&a, &b| {
        let (da, db) = ((half(a) - v).abs(), (half(b) - v).abs());
        da.total_cmp(&db).then_with(|| (a & 1).cmp(&(b & 1)))
    })
}

#[test]
fn rgba8_upload_rounds_as_the_reference() {
    // 1.0, 0.5 (127.5 rounds up), a value past 1 and a negative one.
    let raw: Vec<u8> = [0x3c00u16, 0x3800, 0x4000, 0xbc00]
        .iter()
        .flat_map(|h| h.to_le_bytes())
        .collect();
    assert_eq!(to_rgba8(&raw), [255, 128, 255, 0]);
}
