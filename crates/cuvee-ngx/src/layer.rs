//! What the layer does with each `EvaluateFeature`: which calls Cuvee's
//! generator answers and which pass to Apple's NGX, and when a generator is
//! made, replaced and destroyed.
//!
//! The D3D12 work is the [`Backend`]'s: the shim implements it on the game's
//! objects, and the tests on a fake. Everything that decides is here.
//!
//! # Routing
//!
//! Streamline asks for each generated frame with its own call, numbered from
//! 1 by `DLSSG.MultiFrameIndex`, `DLSSG.MultiFrameCount` calls per real frame.
//! [`route`] holds the table:
//!
//! | Count | Mode | Index 1 | Index 2 | Index 3 |
//! |-------|------|---------|---------|---------|
//! | 1     | 2x   | Apple   |         |         |
//! | 2     | 3x   | Cuvee ⅓ | Cuvee ⅔ |         |
//! | 3     | 4x   | Cuvee ¼ | Cuvee ½ | Cuvee ¾ |
//! | other | –    | Apple   | Apple   | Apple   |
//!
//! Apple's NGX makes 2x frames itself, with MetalFX. At 3x and 4x Cuvee makes
//! every in-between frame, so one generator's look runs through the frame.
//! Index 1 records all of a real frame's phases; each index then copies its
//! own phase out. An index that arrives out of order, an unknown count or a
//! missing index goes to Apple unchanged.
//!
//! When the generator fails within a real frame, the rest of that frame goes
//! to Apple, and later frames with the same inputs too, until their sizes or
//! formats change. Inputs that change size get one new generator.
//!
//! # Lifetimes
//!
//! A replaced generator is destroyed once the GPU is past its last use: the
//! layer signals a fence on the game's queue [`SIGNAL_AFTER_FRAMES`] real
//! frames later, or, with no fence, waits [`RETIRE_AFTER_EVALUATIONS`]
//! evaluations. When the feature is released or NGX shuts down, the layer
//! waits for the GPU at most [`DRAIN_TIMEOUT`]. Past that it leaves every
//! generator undestroyed: a leak is bounded and harmless, while freeing
//! resources that running GPU work still reads or writes can hang or crash
//! the game.

use std::time::Duration;

use crate::trace::{Event, Mode, Step};

/// 3x's phases, between the previous real frame (0) and the newest (1).
pub const THREE_X: [f32; 2] = [1.0 / 3.0, 2.0 / 3.0];
/// 4x's phases.
pub const FOUR_X: [f32; 3] = [0.25, 0.5, 0.75];
/// Real frames after a generator's last use before its fence is signalled on
/// the game's queue. The list holding that last use is executed before the
/// frame's present, so by the second later frame it is on the queue ahead
/// of the signal.
pub const SIGNAL_AFTER_FRAMES: u64 = 2;
/// Without a fence (no queue from the game), a replaced generator is kept
/// for this many evaluations instead: well past the three frames Streamline
/// keeps in flight.
pub const RETIRE_AFTER_EVALUATIONS: u64 = 60;
/// How long releasing the feature or shutting NGX down waits for the GPU
/// before destroying generators. Past it they are left undestroyed, a leak,
/// rather than freed under work still running.
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

/// What one `EvaluateFeature` carries that routing reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// `DLSSG.MultiFrameCount`: frames generated per real frame, or None
    /// when the game did not set it.
    pub count: Option<u32>,
    /// `DLSSG.MultiFrameIndex`: which of them this call asks for, from 1.
    pub index: Option<u32>,
    /// `DLSSG.Reset`: the game says the previous frame does not lead to
    /// this one (a camera cut).
    pub reset: bool,
}

/// How the shim answers the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Pass it to Apple's NGX unchanged.
    Forward,
    /// Cuvee's generator wrote the frame; answer success without passing it.
    Generated,
}

/// Why the backend could not do a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The generator cannot take these inputs (a format, a size).
    Unsupported,
    /// The inputs changed size or format since the generator was made.
    Changed,
    /// Anything else: an HRESULT from D3D12, a missing input.
    Failed(i32),
}

/// The D3D12 work the layer asks for, on the call being evaluated.
pub trait Backend {
    /// A generator: its resources live until it is dropped.
    type Generator;
    /// What identifies the inputs (sizes, formats): inputs refused once are
    /// not tried again until this changes.
    type Key: PartialEq + Copy;

    /// The current call's inputs' key.
    fn key(&mut self) -> Self::Key;
    /// Makes a generator for the current call's inputs.
    fn create(&mut self) -> Result<Self::Generator, Failure>;
    /// Hands the current call's inputs to the generator.
    fn set_inputs(&mut self, generator: &mut Self::Generator) -> Result<(), Failure>;
    /// Makes the generator forget its previous real frame.
    fn reset(&mut self, generator: &mut Self::Generator);
    /// Records every phase between the previous real frame and this one on
    /// the call's command list.
    fn generate(&mut self, generator: &mut Self::Generator, phases: &[f32]) -> Result<(), Failure>;
    /// Records the copy of one phase into the call's output.
    fn copy_out(&mut self, generator: &mut Self::Generator, phase: usize) -> Result<(), Failure>;
    /// Signals the layer's fence to `value` on the game's queue; false when
    /// there is no queue or fence, or the signal failed.
    fn signal(&mut self, value: u64) -> bool;
    /// The fence's completed value, or None when there is no fence.
    fn completed(&mut self) -> Option<u64>;
    /// Waits until the fence reaches `value` or `timeout` passes; true when
    /// it reached it.
    fn wait(&mut self, value: u64, timeout: Duration) -> bool;
    /// Hears what the layer did, for the trace ([`crate::trace`]).
    fn note(&mut self, event: Event);
}

/// A replaced generator, kept until the GPU is done with it.
struct Retired<G> {
    generator: G,
    /// The real frame it was last used in.
    frame: u64,
    /// The fence value signalled after that use; None until signalled.
    signalled: Option<u64>,
    /// The evaluation it may go at when there is no fence.
    due: u64,
}

/// How [`Layer::drain`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drained {
    /// No generator was alive.
    Nothing,
    /// The GPU finished; every generator was destroyed.
    Destroyed,
    /// The GPU did not finish in time, or there was no fence to tell; every
    /// generator was left undestroyed.
    Leaked,
}

/// The layer's state across calls: its generators `G`, and the key `K` of
/// inputs it refused. Each call brings its own [`Backend`] on these types.
pub struct Layer<G, K> {
    generator: Option<G>,
    retired: Vec<Retired<G>>,
    /// Inputs refused: frames with them go to Apple's NGX until they change.
    refused: Option<K>,
    /// The phases of this real frame's generate, when it succeeded, and the
    /// phase the next call of Cuvee's must ask for to be given it. None
    /// sends the rest of the frame to Apple's NGX: no generate yet, or the
    /// generator failed within the frame.
    generated: Option<(&'static [f32], usize)>,
    /// The generator's previous real frame is the one just before this
    /// one, so it need not be reset.
    continues: bool,
    real_frames: u64,
    evaluations: u64,
    fence_value: u64,
}

impl<G, K> Default for Layer<G, K> {
    fn default() -> Self {
        Self {
            generator: None,
            retired: Vec::new(),
            refused: None,
            generated: None,
            continues: false,
            real_frames: 0,
            evaluations: 0,
            fence_value: 0,
        }
    }
}

/// Who makes the frame one call asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Route {
    /// Apple's NGX: the call passes to it unchanged.
    Apple,
    /// Cuvee's generator: every phase of the real frame is `phases`, and
    /// this call's frame is `phases[phase]`.
    Cuvee {
        phases: &'static [f32],
        phase: usize,
    },
}

/// The routing table (see the module's doc): who makes the frame of index
/// `index` when the game asks for `count` per real frame.
pub fn route(count: Option<u32>, index: Option<u32>) -> Route {
    let (Some(count), Some(index)) = (count, index) else {
        return Route::Apple;
    };
    let phases: &'static [f32] = match count {
        2 => &THREE_X,
        3 => &FOUR_X,
        _ => return Route::Apple,
    };
    match (index as usize).checked_sub(1) {
        Some(phase) if phase < phases.len() => Route::Cuvee { phases, phase },
        _ => Route::Apple,
    }
}

impl<G, K: PartialEq + Copy> Layer<G, K> {
    /// Decides one `EvaluateFeature`, recording Cuvee's frame through the
    /// backend when it is Cuvee's to make.
    pub fn evaluate<B: Backend<Generator = G, Key = K>>(
        &mut self,
        backend: &mut B,
        call: Call,
    ) -> Answer {
        self.evaluations += 1;
        // Index 1, or none, starts a real frame.
        let first = call.index.is_none_or(|i| i <= 1);
        if first {
            self.real_frames += 1;
            self.generated = None;
            let cuvee = matches!(route(call.count, Some(1)), Route::Cuvee { .. });
            backend.note(Event::Frame(Mode {
                count: call.count,
                cuvee,
            }));
        }
        self.collect(backend);
        let routed = route(call.count, call.index);
        let answer = match routed {
            Route::Cuvee { phases, phase } => {
                let made = if phase == 0 {
                    self.start(backend, call, phases)
                } else {
                    let in_order = self.generated == Some((phases, phase));
                    if !in_order && self.generated.is_some() {
                        backend.note(Event::OutOfOrder);
                    }
                    in_order
                };
                // A failure has refused the inputs, which clears `generated`.
                if made && self.copy_out(backend, phase) {
                    self.generated = Some((phases, phase + 1));
                    Answer::Generated
                } else {
                    Answer::Forward
                }
            }
            Route::Apple => Answer::Forward,
        };
        let cuvee = matches!(routed, Route::Cuvee { .. });
        backend.note(Event::Answered { cuvee, answer });
        self.continues = answer == Answer::Generated;
        answer
    }

    /// At a real frame's first index: hands the inputs to the generator,
    /// making one when needed, and records every phase. False when Apple's
    /// NGX must make this frame.
    fn start<B: Backend<Generator = G, Key = K>>(
        &mut self,
        backend: &mut B,
        call: Call,
        phases: &'static [f32],
    ) -> bool {
        let key = backend.key();
        if self.refused == Some(key) {
            return false;
        }
        self.refused = None;
        // Twice at most: a generator made for other inputs says so, and is
        // replaced once.
        for attempt in 0..2 {
            let generator = match &mut self.generator {
                Some(generator) => generator,
                None => match backend.create() {
                    Ok(made) => {
                        backend.note(Event::Created);
                        self.continues = false;
                        self.generator.insert(made)
                    }
                    Err(failure) => return self.refuse(backend, key, Step::Create, failure),
                },
            };
            if !self.continues || call.reset {
                backend.reset(generator);
            }
            match backend.set_inputs(generator) {
                Ok(()) => break,
                Err(Failure::Changed) if attempt == 0 => {
                    backend.note(Event::Resized);
                    self.retire(backend);
                }
                Err(failure) => return self.refuse(backend, key, Step::SetInputs, failure),
            }
        }
        // The loop leaves only by `break`, with a generator, or by returning.
        let Some(generator) = &mut self.generator else {
            return false;
        };
        if let Err(failure) = backend.generate(generator, phases) {
            return self.refuse(backend, key, Step::Generate, failure);
        }
        true
    }

    fn copy_out<B: Backend<Generator = G, Key = K>>(
        &mut self,
        backend: &mut B,
        phase: usize,
    ) -> bool {
        let Some(generator) = &mut self.generator else {
            return false;
        };
        let Err(failure) = backend.copy_out(generator, phase) else {
            return true;
        };
        let key = backend.key();
        self.refuse(backend, key, Step::CopyOut, failure)
    }

    /// Stops the generator for these inputs: it is retired, and frames with
    /// the same inputs go to Apple's NGX until they change. Always false.
    fn refuse<B: Backend<Generator = G, Key = K>>(
        &mut self,
        backend: &mut B,
        key: K,
        step: Step,
        failure: Failure,
    ) -> bool {
        backend.note(Event::Refused { step, failure });
        self.retire(backend);
        self.refused = Some(key);
        self.generated = None;
        false
    }

    fn retire<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B) {
        if let Some(generator) = self.generator.take() {
            backend.note(Event::Retired);
            self.retired.push(Retired {
                generator,
                frame: self.real_frames,
                signalled: None,
                due: self.evaluations + RETIRE_AFTER_EVALUATIONS,
            });
        }
    }

    /// Destroys the replaced generators the GPU is done with; never waits.
    fn collect<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B) {
        let fenced = backend.completed();
        let (real_frames, evaluations) = (self.real_frames, self.evaluations);
        for r in &mut self.retired {
            if fenced.is_some()
                && r.signalled.is_none()
                && real_frames >= r.frame + SIGNAL_AFTER_FRAMES
            {
                let value = self.fence_value + 1;
                if backend.signal(value) {
                    self.fence_value = value;
                    r.signalled = Some(value);
                }
            }
        }
        let completed = backend.completed();
        let before = self.retired.len();
        self.retired.retain(|r| match completed {
            Some(done) => r.signalled.is_none_or(|value| done < value),
            None => r.due > evaluations,
        });
        let destroyed = before - self.retired.len();
        if destroyed > 0 {
            backend.note(Event::Destroyed(destroyed));
        }
    }

    /// Before the feature or NGX goes: waits for the GPU, at most
    /// [`DRAIN_TIMEOUT`], then destroys every generator, or leaves them all
    /// undestroyed when it cannot tell the GPU is done (see the module's doc).
    pub fn drain<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B) -> Drained {
        let generators = usize::from(self.generator.is_some()) + self.retired.len();
        if generators == 0 {
            backend.note(Event::Drained {
                result: Drained::Nothing,
                generators,
            });
            return Drained::Nothing;
        }
        let value = self.fence_value + 1;
        let done = backend.signal(value) && {
            self.fence_value = value;
            backend.completed().is_some_and(|c| c >= value) || backend.wait(value, DRAIN_TIMEOUT)
        };
        let all = self
            .generator
            .take()
            .into_iter()
            .chain(self.retired.drain(..).map(|r| r.generator));
        self.continues = false;
        self.generated = None;
        let result = if done {
            all.for_each(drop);
            Drained::Destroyed
        } else {
            all.for_each(std::mem::forget);
            Drained::Leaked
        };
        backend.note(Event::Drained { result, generators });
        result
    }

    /// Generators replaced and not yet destroyed.
    pub fn retired(&self) -> usize {
        self.retired.len()
    }

    /// Whether a generator is in use.
    pub fn has_generator(&self) -> bool {
        self.generator.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A fake generator: its number, and a log of drops shared with the test.
    struct Fake {
        id: u32,
        dropped: Rc<RefCell<Vec<u32>>>,
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.dropped.borrow_mut().push(self.id);
        }
    }

    /// A backend that records what it is asked and fails where told.
    #[derive(Default)]
    struct Script {
        key: u32,
        made: u32,
        log: Vec<String>,
        dropped: Rc<RefCell<Vec<u32>>>,
        fail_create: Option<Failure>,
        fail_set: Vec<Failure>,
        fail_generate: bool,
        fail_copy: bool,
        /// None: no fence.
        fence: Option<u64>,
        signals_fail: bool,
        wait_reaches: bool,
        /// What the layer told the trace, apart from the log.
        notes: Vec<Event>,
    }

    impl Backend for Script {
        type Generator = Fake;
        type Key = u32;

        fn key(&mut self) -> u32 {
            self.key
        }
        fn create(&mut self) -> Result<Fake, Failure> {
            if let Some(f) = self.fail_create {
                self.log.push("create failed".into());
                return Err(f);
            }
            self.made += 1;
            self.log.push(format!("create {}", self.made));
            Ok(Fake {
                id: self.made,
                dropped: self.dropped.clone(),
            })
        }
        fn set_inputs(&mut self, g: &mut Fake) -> Result<(), Failure> {
            self.log.push(format!("set {}", g.id));
            if self.fail_set.is_empty() {
                Ok(())
            } else {
                Err(self.fail_set.remove(0))
            }
        }
        fn reset(&mut self, g: &mut Fake) {
            self.log.push(format!("reset {}", g.id));
        }
        fn generate(&mut self, g: &mut Fake, phases: &[f32]) -> Result<(), Failure> {
            self.log
                .push(format!("generate {} x{}", g.id, phases.len()));
            if self.fail_generate {
                Err(Failure::Failed(-1))
            } else {
                Ok(())
            }
        }
        fn copy_out(&mut self, g: &mut Fake, phase: usize) -> Result<(), Failure> {
            self.log.push(format!("copy {} {phase}", g.id));
            if self.fail_copy {
                Err(Failure::Failed(-1))
            } else {
                Ok(())
            }
        }
        fn signal(&mut self, value: u64) -> bool {
            if self.fence.is_none() || self.signals_fail {
                return false;
            }
            self.log.push(format!("signal {value}"));
            true
        }
        fn completed(&mut self) -> Option<u64> {
            self.fence
        }
        fn wait(&mut self, value: u64, timeout: Duration) -> bool {
            self.log
                .push(format!("wait {value} {}ms", timeout.as_millis()));
            self.wait_reaches
        }
        fn note(&mut self, event: Event) {
            self.notes.push(event);
        }
    }

    fn call(count: u32, index: u32) -> Call {
        Call {
            count: Some(count),
            index: Some(index),
            reset: false,
        }
    }

    /// One real frame at `count`: every index, in order.
    fn frame(layer: &mut Layer<Fake, u32>, b: &mut Script, count: u32) -> Vec<Answer> {
        let n = match route(Some(count), Some(1)) {
            Route::Cuvee { phases, .. } => phases.len() as u32,
            Route::Apple => 1,
        };
        (1..=n).map(|i| layer.evaluate(b, call(count, i))).collect()
    }

    use Answer::{Forward, Generated};

    #[test]
    fn two_x_goes_to_apple_and_makes_nothing() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        assert_eq!(frame(&mut layer, &mut b, 1), [Forward]);
        assert!(b.log.is_empty());
    }

    #[test]
    fn four_x_is_cuvee_s_at_every_index() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        assert_eq!(frame(&mut layer, &mut b, 3), [Generated; 3]);
        assert!(layer.has_generator());
        assert_eq!(
            b.log,
            [
                "create 1",
                "reset 1",
                "set 1",
                "generate 1 x3",
                "copy 1 0",
                "copy 1 1",
                "copy 1 2"
            ]
        );
    }

    #[test]
    fn the_phases_split_the_gap_between_real_frames_evenly() {
        for table in [THREE_X.as_slice(), FOUR_X.as_slice()] {
            let n = table.len() + 1;
            for (i, &t) in table.iter().enumerate() {
                assert_eq!(t, (i + 1) as f32 / n as f32);
            }
        }
    }

    #[test]
    fn three_x_is_cuvee_s_at_its_two_phases() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        assert_eq!(frame(&mut layer, &mut b, 2), [Generated; 2]);
        assert!(b.log.contains(&"generate 1 x2".to_string()));
        assert_eq!(layer.evaluate(&mut b, call(2, 3)), Forward);
    }

    #[test]
    fn the_next_real_frame_continues_without_a_reset() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        b.log.clear();
        frame(&mut layer, &mut b, 3);
        assert_eq!(
            b.log,
            ["set 1", "generate 1 x3", "copy 1 0", "copy 1 1", "copy 1 2"]
        );
    }

    #[test]
    fn a_reset_from_the_game_resets() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        b.log.clear();
        layer.evaluate(
            &mut b,
            Call {
                reset: true,
                ..call(3, 1)
            },
        );
        assert_eq!(b.log[0], "reset 1");
    }

    #[test]
    fn a_frame_apple_made_in_between_resets() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        frame(&mut layer, &mut b, 1);
        b.log.clear();
        frame(&mut layer, &mut b, 3);
        assert_eq!(b.log[0], "reset 1");
    }

    #[test]
    fn unknown_counts_and_indexes_go_to_apple() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        for c in [
            Call {
                count: None,
                index: Some(1),
                reset: false,
            },
            Call {
                count: Some(3),
                index: None,
                reset: false,
            },
            call(0, 1),
            call(4, 1),
            call(3, 0),
            call(3, 4),
        ] {
            assert_eq!(layer.evaluate(&mut b, c), Forward, "{c:?}");
        }
        assert!(b.log.is_empty(), "{:?}", b.log);
    }

    #[test]
    fn a_count_change_within_a_frame_goes_to_apple() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        layer.evaluate(&mut b, call(3, 1));
        assert_eq!(layer.evaluate(&mut b, call(2, 2)), Forward);
    }

    #[test]
    fn indexes_out_of_order_go_to_apple() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        // The next frame's first call is index 2: the last frame's phases
        // are not this frame's.
        assert_eq!(layer.evaluate(&mut b, call(3, 2)), Forward);
        // And within a frame, index 3 straight after 1.
        assert_eq!(layer.evaluate(&mut b, call(3, 1)), Generated);
        assert_eq!(layer.evaluate(&mut b, call(3, 3)), Forward);
    }

    #[test]
    fn unsupported_inputs_go_to_apple_until_they_change() {
        let mut b = Script {
            fail_create: Some(Failure::Unsupported),
            ..Script::default()
        };
        let mut layer = Layer::default();
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert_eq!(
            b.log,
            ["create failed"],
            "refused inputs are not tried again"
        );
        b.fail_create = None;
        b.key = 1;
        assert_eq!(frame(&mut layer, &mut b, 3), [Generated; 3]);
    }

    #[test]
    fn changed_inputs_get_one_new_generator() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        b.log.clear();
        assert_eq!(frame(&mut layer, &mut b, 3), [Generated; 3]);
        assert_eq!(&b.log[..4], ["set 1", "create 2", "reset 2", "set 2"]);
        assert_eq!(layer.retired(), 1);
    }

    #[test]
    fn inputs_that_change_twice_are_refused() {
        let mut b = Script {
            fail_set: vec![Failure::Changed, Failure::Changed],
            ..Script::default()
        };
        let mut layer = Layer::default();
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert!(!layer.has_generator());
        assert_eq!(layer.retired(), 2);
        // Refused, not merely dropped: the same inputs stay with Apple even
        // though setting them would now succeed.
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert_eq!(b.made, 2);
    }

    #[test]
    fn a_failed_set_or_generate_refuses() {
        for b in [
            Script {
                fail_set: vec![Failure::Failed(-5)],
                ..Script::default()
            },
            Script {
                fail_generate: true,
                ..Script::default()
            },
        ] {
            let mut b = b;
            let mut layer = Layer::default();
            assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
            assert!(!layer.has_generator());
            assert_eq!(layer.retired(), 1);
        }
    }

    #[test]
    fn a_failed_copy_sends_the_rest_of_the_frame_to_apple() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        assert_eq!(layer.evaluate(&mut b, call(3, 1)), Generated);
        b.fail_copy = true;
        assert_eq!(layer.evaluate(&mut b, call(3, 2)), Forward);
        b.fail_copy = false;
        b.log.clear();
        assert_eq!(layer.evaluate(&mut b, call(3, 3)), Forward);
        assert!(b.log.is_empty());
        // The inputs stay refused in later frames.
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
    }

    #[test]
    fn a_replaced_generator_goes_once_its_fence_completes() {
        let mut b = Script {
            fail_set: vec![Failure::Changed],
            fence: Some(0),
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.retired(), 1);
        // Signalled only SIGNAL_AFTER_FRAMES real frames after its last use.
        frame(&mut layer, &mut b, 3);
        assert!(!b.log.iter().any(|l| l.starts_with("signal")));
        frame(&mut layer, &mut b, 3);
        assert!(b.log.contains(&"signal 1".to_string()));
        assert_eq!(layer.retired(), 1, "not until the GPU is past it");
        b.fence = Some(1);
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.retired(), 0);
        assert_eq!(*b.dropped.borrow(), [1]);
    }

    #[test]
    fn a_failed_signal_is_tried_again() {
        let mut b = Script {
            fail_set: vec![Failure::Changed],
            fence: Some(0),
            signals_fail: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        for _ in 0..4 {
            frame(&mut layer, &mut b, 3);
        }
        assert_eq!(layer.retired(), 1);
        b.signals_fail = false;
        frame(&mut layer, &mut b, 3);
        assert!(b.log.contains(&"signal 1".to_string()));
    }

    #[test]
    fn without_a_fence_a_replaced_generator_goes_after_its_evaluations() {
        let mut b = Script {
            fail_set: vec![Failure::Changed],
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        // Retired at evaluation 1, due at 1 + RETIRE_AFTER_EVALUATIONS.
        while layer.evaluations < RETIRE_AFTER_EVALUATIONS {
            layer.evaluate(&mut b, call(1, 1));
        }
        assert_eq!(layer.retired(), 1);
        layer.evaluate(&mut b, call(1, 1));
        assert_eq!(layer.retired(), 0);
    }

    #[test]
    fn draining_with_nothing_alive_does_nothing() {
        let (mut layer, mut b) = (
            Layer::<Fake, u32>::default(),
            Script {
                fence: Some(0),
                ..Script::default()
            },
        );
        assert_eq!(layer.drain(&mut b), Drained::Nothing);
        assert!(b.log.is_empty());
    }

    #[test]
    fn draining_destroys_every_generator_once_the_gpu_is_done() {
        let mut b = Script {
            fail_set: vec![Failure::Changed],
            fence: Some(0),
            wait_reaches: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.drain(&mut b), Drained::Destroyed);
        assert!(
            b.log
                .ends_with(&["signal 1".into(), "wait 1 2000ms".into()])
        );
        let mut dropped = b.dropped.borrow().clone();
        dropped.sort_unstable();
        assert_eq!(dropped, [1, 2]);
        assert!(!layer.has_generator());
        assert_eq!(layer.retired(), 0);
    }

    #[test]
    fn draining_skips_the_wait_when_the_fence_is_already_past() {
        // The fence already at the value the drain signals.
        let mut b = Script {
            fence: Some(1),
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.drain(&mut b), Drained::Destroyed);
        assert!(!b.log.iter().any(|l| l.starts_with("wait")));
    }

    #[test]
    fn draining_leaks_rather_than_free_under_running_work() {
        for b in [
            Script {
                fence: Some(0),
                wait_reaches: false,
                ..Script::default()
            },
            Script::default(),
        ] {
            let mut b = b;
            let mut layer = Layer::default();
            frame(&mut layer, &mut b, 3);
            assert_eq!(layer.drain(&mut b), Drained::Leaked);
            assert!(b.dropped.borrow().is_empty());
            assert!(!layer.has_generator());
        }
    }

    #[test]
    fn after_a_drain_the_next_frame_starts_a_new_generator() {
        let mut b = Script {
            fence: Some(0),
            wait_reaches: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        layer.drain(&mut b);
        b.log.clear();
        frame(&mut layer, &mut b, 3);
        assert_eq!(&b.log[..2], ["create 2", "reset 2"]);
    }

    #[test]
    fn the_table_gives_3x_and_4x_to_cuvee_at_every_index() {
        for (count, phases) in [(2, &THREE_X[..]), (3, &FOUR_X[..])] {
            for phase in 0..phases.len() {
                assert_eq!(
                    route(Some(count), Some(phase as u32 + 1)),
                    Route::Cuvee { phases, phase }
                );
            }
            assert_eq!(
                route(Some(count), Some(phases.len() as u32 + 1)),
                Route::Apple
            );
            assert_eq!(route(Some(count), Some(0)), Route::Apple);
            assert_eq!(route(Some(count), None), Route::Apple);
        }
        for count in [0, 1, 4] {
            assert_eq!(route(Some(count), Some(1)), Route::Apple);
        }
        assert_eq!(route(None, Some(1)), Route::Apple);
    }

    use crate::trace::{Event as E, Mode, Step};

    const CUVEE_4X: Mode = Mode {
        count: Some(3),
        cuvee: true,
    };
    const MADE: E = E::Answered {
        cuvee: true,
        answer: Generated,
    };

    #[test]
    fn a_4x_frame_tells_the_trace_its_mode_the_new_generator_and_answers() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        assert_eq!(b.notes, [E::Frame(CUVEE_4X), E::Created, MADE, MADE, MADE]);
        b.notes.clear();
        frame(&mut layer, &mut b, 1);
        assert_eq!(
            b.notes,
            [
                E::Frame(Mode {
                    count: Some(1),
                    cuvee: false
                }),
                E::Answered {
                    cuvee: false,
                    answer: Forward
                }
            ]
        );
    }

    #[test]
    fn a_refusal_tells_the_trace_its_step_and_reason_then_falls_back() {
        let mut b = Script {
            fail_generate: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        let fell_back = E::Answered {
            cuvee: true,
            answer: Forward,
        };
        assert_eq!(
            b.notes,
            [
                E::Frame(CUVEE_4X),
                E::Created,
                E::Refused {
                    step: Step::Generate,
                    failure: Failure::Failed(-1)
                },
                E::Retired,
                fell_back,
                fell_back,
                fell_back,
            ]
        );
    }

    #[test]
    fn each_failing_step_is_named() {
        let cases = [
            (
                Script {
                    fail_create: Some(Failure::Unsupported),
                    ..Script::default()
                },
                Step::Create,
                Failure::Unsupported,
            ),
            (
                Script {
                    fail_set: vec![Failure::Failed(-5)],
                    ..Script::default()
                },
                Step::SetInputs,
                Failure::Failed(-5),
            ),
            (
                Script {
                    fail_copy: true,
                    ..Script::default()
                },
                Step::CopyOut,
                Failure::Failed(-1),
            ),
        ];
        for (mut b, step, failure) in cases {
            let mut layer = Layer::default();
            frame(&mut layer, &mut b, 3);
            assert!(
                b.notes.contains(&E::Refused { step, failure }),
                "{step:?}: {:?}",
                b.notes
            );
        }
    }

    #[test]
    fn a_resize_tells_the_trace_before_the_new_generator() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        b.notes.clear();
        frame(&mut layer, &mut b, 3);
        assert_eq!(
            &b.notes[..4],
            [E::Frame(CUVEE_4X), E::Resized, E::Retired, E::Created]
        );
    }

    #[test]
    fn an_out_of_order_index_is_told_once_it_breaks_a_frame() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        layer.evaluate(&mut b, call(3, 1));
        b.notes.clear();
        layer.evaluate(&mut b, call(3, 3));
        assert_eq!(
            b.notes,
            [
                E::OutOfOrder,
                E::Answered {
                    cuvee: true,
                    answer: Forward
                }
            ]
        );
        // A frame with no generate (refused, or index 1 never came) is not
        // out of order: nothing was made to be out of order with.
        b.notes.clear();
        let mut fresh = Layer::default();
        fresh.evaluate(&mut b, call(3, 2));
        assert!(!b.notes.contains(&E::OutOfOrder), "{:?}", b.notes);
    }

    #[test]
    fn destroyed_and_drained_generators_are_told() {
        let mut b = Script {
            fail_set: vec![Failure::Changed],
            fence: Some(0),
            wait_reaches: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        for _ in 0..3 {
            frame(&mut layer, &mut b, 3);
        }
        b.fence = Some(1);
        frame(&mut layer, &mut b, 3);
        assert!(b.notes.contains(&E::Destroyed(1)), "{:?}", b.notes);
        assert!(!b.notes.iter().any(|n| matches!(n, E::Destroyed(0))));
        b.notes.clear();
        layer.drain(&mut b);
        assert_eq!(
            b.notes,
            [E::Drained {
                result: Drained::Destroyed,
                generators: 1
            }]
        );
        b.notes.clear();
        layer.drain(&mut b);
        assert_eq!(
            b.notes,
            [E::Drained {
                result: Drained::Nothing,
                generators: 0
            }]
        );
    }

    #[test]
    fn a_leaking_drain_counts_every_generator() {
        let mut b = Script {
            fail_set: vec![Failure::Changed],
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        b.notes.clear();
        assert_eq!(layer.drain(&mut b), Drained::Leaked);
        assert_eq!(
            b.notes,
            [E::Drained {
                result: Drained::Leaked,
                generators: 2
            }]
        );
    }
}
