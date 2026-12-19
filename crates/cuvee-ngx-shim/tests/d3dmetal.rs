//! Cuvee's frame generator through Apple's D3DMetal, outside Wine, checked
//! against the CPU model of its passes on the synthetic scenes.
//!
//! It needs D3DMetal, which the repository does not hold: set
//! `CUVEE_D3DMETAL` to the `D3DMetal` library inside
//! `D3DMetal.framework/Versions/A`, from the Game Porting Toolkit. Without
//! it the test says so and passes without running.
//!
//! A GPU may round a division or a conversion to 8 bits differently from
//! the CPU, so a byte may differ from the model's by one; any more is a
//! defect in the generator or the model, and the test names the pixel, the
//! phase and the pass that decided it.

#![cfg(target_os = "macos")]

use std::fmt::Write as _;
use std::path::Path;

use cuvee_ngx::dxgi::format::{R8G8B8A8_UNORM, R32_FLOAT, R32G32_FLOAT};
use cuvee_ngx::generator::{DEPTH_TOLERANCE, GPU_LAG};
use cuvee_ngx::model::{self, Args, Frame, Phase};
use cuvee_ngx::scenes::{FRAMES, SIZES, Scene};
use cuvee_ngx_shim::d3d12::state;
use cuvee_ngx_shim::harness::D3dMetal;
use cuvee_ngx_shim::interp::{FrameInputs, Generator};

/// 4x's phases.
const FOUR_X: [f32; 3] = [0.25, 0.5, 0.75];
/// 3x's phases. No landing in the scenes falls near a half pixel at these,
/// so a GPU that fuses multiply and add lands every sample where the CPU does.
const THREE_X: [f32; 2] = [1.0 / 3.0, 2.0 / 3.0];
/// 2x's phase.
const TWO_X: [f32; 1] = [0.5];
/// Bytes per texel of RGBA8 and R32F.
const FOUR: usize = 4;
/// Bytes per texel of RG32F.
const EIGHT: usize = 8;
/// How far a GPU byte may be from the model's.
const TOLERANCE: u8 = 1;
/// Pixels past the tolerance named per phase; the rest are counted.
const NAMED: usize = 8;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// One run of the generator over a scene's frames.
struct Case {
    scene: Scene,
    size: (u32, u32),
    phases: &'static [f32],
    /// Hands the generator depth stored larger-nearer (1 - depth).
    inverted: bool,
    /// Hands it vectors in units of this many pixels (divided by it).
    motion_scale: f32,
}

impl Case {
    fn name(&self) -> String {
        let (w, h) = self.size;
        let mut name = format!("{} {w}x{h} {}x", self.scene.name(), self.phases.len() + 1);
        if self.inverted {
            name.push_str(" inverted depth");
        }
        if self.motion_scale != 1.0 {
            let _ = write!(name, " motion scale {}", self.motion_scale);
        }
        name
    }

    /// Real frame k as the game would hand it over.
    fn frame(&self, k: u32) -> Frame {
        let mut frame = self.scene.frame(self.size.0, self.size.1, k);
        if self.inverted {
            frame.depth.iter_mut().for_each(|d| *d = 1.0 - *d);
        }
        for m in &mut frame.motion {
            *m = m.map(|v| v / self.motion_scale);
        }
        frame
    }

    fn args(&self) -> Args<'static> {
        Args {
            width: self.size.0,
            height: self.size.1,
            t: self.phases,
            depth_tolerance: DEPTH_TOLERANCE,
            motion_scale: [self.motion_scale; 2],
            depth_inverted: self.inverted,
        }
    }
}

/// Every scene at every size at 4x, then the other phase counts, inverted
/// depth and scaled vectors on one scene each.
fn cases() -> Vec<Case> {
    let mut cases: Vec<Case> = SIZES
        .iter()
        .flat_map(|&size| {
            Scene::ALL.map(|scene| Case {
                scene,
                size,
                phases: &FOUR_X,
                inverted: false,
                motion_scale: 1.0,
            })
        })
        .collect();
    cases.push(Case {
        scene: Scene::Plain,
        size: SIZES[1],
        phases: &THREE_X,
        inverted: true,
        // Halves of the scenes' vectors: still whole multiples of a half pixel.
        motion_scale: 2.0,
    });
    cases.push(Case {
        scene: Scene::Hard,
        size: SIZES[0],
        phases: &TWO_X,
        inverted: false,
        motion_scale: 1.0,
    });
    cases
}

fn floats(values: impl Iterator<Item = f32>) -> Vec<u8> {
    values.flat_map(f32::to_le_bytes).collect()
}

/// A generator call's failure.
fn failed(hr: i32) -> Box<dyn std::error::Error> {
    format!("generator failed: 0x{hr:08x}").into()
}

/// Runs the case's frames through the generator, and returns what it made
/// between each pair of frames, by phase, as RGBA8 bytes.
fn generate(d3d: &mut D3dMetal, case: &Case) -> Result<Vec<Vec<Vec<u8>>>> {
    let (width, height) = case.size;
    let ui = match case.scene.ui(width, height) {
        Some(texels) => {
            let ui = d3d.texture(width, height, R8G8B8A8_UNORM, false)?;
            d3d.upload(ui, &texels.concat(), FOUR)?;
            ui
        }
        None => std::ptr::null_mut(),
    };
    let output = d3d.texture(width, height, R8G8B8A8_UNORM, true)?;
    let frequency = d3d.timestamp_frequency()?;
    let mut generator: Option<Generator> = None;
    let mut made = Vec::new();
    for k in 0..FRAMES {
        let frame = case.frame(k);
        let colour = d3d.texture(width, height, R8G8B8A8_UNORM, false)?;
        let depth = d3d.texture(width, height, R32_FLOAT, false)?;
        let motion = d3d.texture(width, height, R32G32_FLOAT, false)?;
        d3d.upload(colour, &frame.colour.concat(), FOUR)?;
        d3d.upload(depth, &floats(frame.depth.iter().copied()), FOUR)?;
        d3d.upload(
            motion,
            &floats(frame.motion.iter().flatten().copied()),
            EIGHT,
        )?;
        let inputs = FrameInputs {
            colour,
            depth,
            motion,
            ui,
            motion_scale: (case.motion_scale, case.motion_scale),
            depth_inverted: case.inverted,
            state: state::COMMON,
        };
        let mut phases = Vec::new();
        // SAFETY: the device and every texture are the harness's and live
        // until it is dropped, after the generator; each list is run and
        // waited for before the next is recorded.
        unsafe {
            let g = match &mut generator {
                Some(g) => g,
                None => generator.insert(Generator::new(d3d.device, &inputs).map_err(failed)?),
            };
            g.set_inputs(&inputs).map_err(failed)?;
            g.generate(d3d.list, case.phases).map_err(failed)?;
            for i in 0..case.phases.len() {
                if k > 0 {
                    g.copy_out(d3d.list, i, output, state::COMMON)
                        .map_err(failed)?;
                }
                d3d.submit_and_wait()?;
                if i == 0 {
                    // The generate GPU_LAG calls back has run by now.
                    let ms = g.last_gpu_ms(frequency).map_err(failed)?;
                    assert_eq!(ms.is_some(), u64::from(k) >= GPU_LAG, "frame {k}: {ms:?}");
                    assert!(ms.is_none_or(|ms| ms > 0.0), "frame {k}: {ms:?}");
                }
                if k > 0 {
                    phases.push(d3d.download(output, FOUR)?);
                }
            }
        }
        if k > 0 {
            made.push(phases);
        }
    }
    drop(generator);
    Ok(made)
}

/// How many pixels of `made` are more than TOLERANCE from the model's
/// phase, and the first few, each named with the pass that decided it in
/// the model.
fn compare(made: &[u8], expected: &Phase, width: u32) -> (usize, Vec<String>) {
    let mut count = 0;
    let mut named = Vec::new();
    let texels = made.as_chunks::<FOUR>().0;
    for (i, (got, want)) in texels.iter().zip(&expected.texels).enumerate() {
        if got
            .iter()
            .zip(want)
            .all(|(a, b)| a.abs_diff(*b) <= TOLERANCE)
        {
            continue;
        }
        count += 1;
        if named.len() < NAMED {
            let (x, y) = (i as u32 % width, i as u32 / width);
            let under = if expected.under_ui[i] {
                ", under the UI"
            } else {
                ""
            };
            named.push(format!(
                "({x}, {y}): {got:?}, model {want:?} from {:?}{under}",
                expected.source[i]
            ));
        }
    }
    (count, named)
}

#[test]
fn phases_match_the_cpu_model() {
    let Some(library) = std::env::var_os("CUVEE_D3DMETAL") else {
        eprintln!("skipped: set CUVEE_D3DMETAL to run the generator through D3DMetal");
        return;
    };
    let mut d3d = D3dMetal::open(Path::new(&library)).unwrap();
    let mut report = String::new();
    for case in cases() {
        let made = generate(&mut d3d, &case).unwrap();
        assert_eq!(made.len(), FRAMES as usize - 1, "{}", case.name());
        let ui = case.scene.ui(case.size.0, case.size.1);
        for (k, phases) in (1..).zip(&made) {
            let expected = model::generate(
                &case.frame(k - 1),
                &case.frame(k),
                ui.as_deref(),
                &case.args(),
            );
            assert_eq!(phases.len(), expected.len(), "{}", case.name());
            for (i, (phase, want)) in phases.iter().zip(&expected).enumerate() {
                let (count, named) = compare(phase, want, case.size.0);
                let at = format!("{}, frames {} to {k}, phase {}", case.name(), k - 1, i + 1);
                eprintln!("{at}: {count} pixels past ±{TOLERANCE}");
                if count > 0 {
                    let _ = writeln!(report, "{at}: {count} pixels past ±{TOLERANCE}");
                    for n in named {
                        let _ = writeln!(report, "  {n}");
                    }
                }
            }
        }
    }
    assert!(
        report.is_empty(),
        "the generator differs from the CPU model:\n{report}"
    );
}

#[test]
fn bytes_within_one_match_and_others_are_named() {
    let phase = Phase {
        texels: vec![[10, 20, 30, 255], [100, 100, 100, 255]],
        source: vec![model::Source::Blend, model::Source::Fill],
        under_ui: vec![false, true],
    };
    let (count, named) = compare(&[11, 19, 30, 255, 100, 102, 100, 255], &phase, 1);
    assert_eq!(count, 1);
    assert_eq!(
        named,
        ["(0, 1): [100, 102, 100, 255], model [100, 100, 100, 255] from Fill, under the UI"]
    );
}

#[test]
fn every_scene_and_size_is_checked() {
    let cases = cases();
    for scene in Scene::ALL {
        for size in SIZES {
            assert!(cases.iter().any(|c| c.scene == scene && c.size == size));
        }
    }
    assert!(cases.iter().any(|c| c.inverted && c.motion_scale != 1.0));
    for count in 1..=3 {
        assert!(cases.iter().any(|c| c.phases.len() == count), "{count}");
    }
    assert_eq!(
        cases[12].name(),
        "plain 646x363 3x inverted depth motion scale 2"
    );
}

#[test]
fn a_case_hands_over_the_frames_as_asked() {
    let case = &cases()[12];
    let scene = case.scene.frame(case.size.0, case.size.1, 2);
    let handed = case.frame(2);
    assert_eq!(handed.depth[0], 1.0 - scene.depth[0]);
    let moving = scene.motion.iter().position(|m| m[0] != 0.0).unwrap();
    assert_eq!(handed.motion[moving][0] * 2.0, scene.motion[moving][0]);
    assert_eq!(handed.colour, scene.colour);
}
