//! What the library does with each of D3DMetal's MetalFX interpolator
//! encodes: which ones Cuvee's generator answers and which go to MetalFX,
//! and when a generator is made, replaced and destroyed.
//!
//! D3DMetal encodes its interpolator once per `EvaluateFeature`, in the
//! same order, so each encode carries that call's `DLSSG.*` values
//! ([`Call`]). The Metal work is the [`Backend`]'s: the shim implements it
//! on D3DMetal's command buffer, and the tests on a fake. Everything that
//! decides is here.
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
//! A batch pacing drains ([`crate::pacing::drain`]) shows one generated
//! frame fewer: its generated frames split the gap one fewer ways (3x: ½,
//! 4x: ⅓ and ⅔), and its last index, which pacing does not show, is the
//! real frame's time, so it shows that frame's look should it be shown.
//! A batch pacing refills shows one more: its generated frames split the
//! gap one more way (3x: quarters, 4x: fifths), and the phase past its last
//! index is copied into the extra frame Cuvee presents ([`Backend::copy_extra`]).
//!
//! Apple's MetalFX makes 2x frames, as D3DMetal has it. At 3x and 4x Cuvee
//! makes every in-between frame, so one generator's look runs through the
//! frame. Index 1 encodes all of a real frame's phases; each index then
//! copies its own phase out. An index that arrives out of order, an unknown
//! count or a missing index goes to MetalFX unchanged.
//!
//! The first real frame a generator sees, and the first after a reset, has
//! nothing to generate from: the generator keeps it, and that frame's
//! indexes go to MetalFX. When the generator fails within a real frame, the
//! rest of that frame goes to MetalFX, and later frames with the same
//! inputs too, until their sizes or formats change. Inputs that change size
//! get one new generator.
//!
//! # Lifetimes
//!
//! A generator that no call of Cuvee's has come to for [`IDLE_RETIRE`] is
//! retired: the game is at 2x, which MetalFX makes, or has frame generation
//! off while Streamline keeps its resources, so that no call comes at all.
//! The first case is seen at the next call, the second by [`Layer::idle`],
//! which the library calls at each of the game's frames. A return to 3x or
//! 4x makes a new generator, as on first use.
//!
//! Metal 4 command buffers do not keep what they use alive, so a replaced
//! generator is destroyed only once the GPU is past its last use. After
//! each step that has the GPU use a generator, the layer has the backend
//! write the next value of a marker at that point of D3DMetal's command
//! buffer; a generator goes once the marker has reached its last use's
//! value. With no marker it waits [`RETIRE_AFTER_EVALUATIONS`] evaluations
//! instead. When the feature is released or NGX shuts down, there is no
//! command buffer to write in: the layer waits for the marker to reach the
//! generators' last uses, at most [`DRAIN_TIMEOUT`]. Past that, or with a
//! use it could not mark, it leaves every generator undestroyed: a leak is
//! bounded and harmless, while freeing resources that running GPU work
//! still reads or writes can hang or crash the game.

use std::time::Duration;

use super::Unsupported;
use super::trace::{Event, Mode, Step};
use crate::pacing::drain::Ask;

/// 3x's phases, between the previous real frame (0) and the newest (1).
pub const THREE_X: [f32; 2] = [1.0 / 3.0, 2.0 / 3.0];
/// 4x's phases.
pub const FOUR_X: [f32; 3] = [0.25, 0.5, 0.75];
/// A drained batch's phases at 3x: its last is not shown.
pub const DRAINED_THREE_X: [f32; 2] = [0.5, 1.0];
/// A drained batch's phases at 4x: its last is not shown.
pub const DRAINED_FOUR_X: [f32; 3] = [1.0 / 3.0, 2.0 / 3.0, 1.0];
/// A refilled batch's phases at 3x: its last is the extra frame's.
pub const REFILLED_THREE_X: [f32; 3] = [0.25, 0.5, 0.75];
/// A refilled batch's phases at 4x: its last is the extra frame's.
pub const REFILLED_FOUR_X: [f32; 4] = [0.2, 0.4, 0.6, 0.8];
/// Without a marker, a replaced generator is kept for this many
/// evaluations instead: well past the three frames Streamline keeps in
/// flight.
pub const RETIRE_AFTER_EVALUATIONS: u64 = 60;
/// How long a generator may go without a call of Cuvee's before it is
/// retired: far longer than one real frame, even a 10 fps hitch, so that a
/// stall or a quick switch through 2x never pays for a new generator, and
/// short enough that a game at 2x or with frame generation off gives its
/// memory back within about a second.
pub const IDLE_RETIRE: Duration = Duration::from_secs(1);
/// How long releasing the feature or shutting NGX down waits for the GPU
/// before destroying generators. Past it they are left undestroyed, a leak,
/// rather than freed under work still running.
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

/// What one `EvaluateFeature` carries that routing reads, as its encode
/// finds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// `DLSSG.MultiFrameCount`: frames generated per real frame, or None
    /// when the game did not set it.
    pub count: Option<u32>,
    /// `DLSSG.MultiFrameIndex`: which of them this call asks for, from 1.
    pub index: Option<u32>,
    /// `DLSSG.MvecJittered`: whether the game's vectors include the camera
    /// jitter's change between frames, or None when unset. Read for the
    /// trace and the render-size upsample.
    pub mvec_jittered: Option<bool>,
    /// `DLSSG.Reset`: the game says the previous frame does not lead to
    /// this one (a camera cut).
    pub reset: bool,
    /// The number of the game's last `PRESENT_START` when it asked, as
    /// NGX evaluates inside the game's present; None before any. Pacing
    /// names the call's batch by it ([`crate::pacing::reflex::batch_start`]).
    pub start: Option<u64>,
    /// What pacing asked of the call's batch, drained or refilled: set at
    /// its encode, not by NGX (see the module's doc).
    pub ask: Ask,
}

/// What the shim does with the encode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Encode MetalFX's interpolator, as D3DMetal asked.
    Forward,
    /// Cuvee's generator wrote the frame into the interpolator's output.
    Generated,
}

/// Why the backend could not do a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The generator cannot take these inputs; says what.
    Unsupported(Unsupported),
    /// The inputs changed size or format since the generator was made.
    Changed,
    /// Anything else: a Metal object that could not be made, a missing
    /// input.
    Failed,
}

/// The Metal work the layer asks for, on the encode at hand.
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
    /// Encodes every phase between the previous real frame and this one
    /// into the encode's command buffer, and keeps this frame. False when
    /// there was no previous frame: this one is only kept.
    fn generate(
        &mut self,
        generator: &mut Self::Generator,
        phases: &[f32],
    ) -> Result<bool, Failure>;
    /// Encodes the copy of one phase into the interpolator's output.
    fn copy_out(&mut self, generator: &mut Self::Generator, phase: usize) -> Result<(), Failure>;
    /// Encodes a copy of phase `phase` of the last generate into a refilled
    /// batch's extra frame.
    fn copy_extra(&mut self, generator: &mut Self::Generator, phase: usize) -> Result<(), Failure>;
    /// Has the GPU write `value` to the layer's marker once the work encoded
    /// so far in this encode is done; false when there is no marker.
    fn signal(&mut self, value: u64) -> bool;
    /// The marker's value, or None when there is no marker.
    fn completed(&mut self) -> Option<u64>;
    /// Waits until the marker reaches `value` or `timeout` passes; true when
    /// it reached it.
    fn wait(&mut self, value: u64, timeout: Duration) -> bool;
    /// Hears what the layer did, for the trace ([`super::trace`]).
    fn note(&mut self, event: Event);
    /// The time since a fixed start, for [`IDLE_RETIRE`].
    fn clock(&mut self) -> Duration;
}

/// A generator's last use by the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// The GPU never used it.
    Never,
    /// The marker reaches this value once the GPU is past it.
    Marked(u64),
    /// The use could not be marked.
    Unmarked,
}

/// A replaced generator, kept until the GPU is done with it.
struct Retired<G> {
    generator: G,
    last: Use,
    /// The evaluation it may go at when its last use is unmarked.
    due: u64,
}

/// How [`Layer::drain`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drained {
    /// No generator was alive.
    Nothing,
    /// The GPU finished; every generator was destroyed.
    Destroyed,
    /// The GPU did not finish in time, or a use was not marked; every
    /// generator was left undestroyed.
    Leaked,
}

/// The layer's state across calls: its generators `G`, and the key `K` of
/// inputs it refused. Each call brings its own [`Backend`] on these types.
pub struct Layer<G, K> {
    generator: Option<G>,
    retired: Vec<Retired<G>>,
    /// Inputs refused: frames with them go to MetalFX until they change.
    refused: Option<K>,
    /// The refusal was of inputs the generator does not take, rather than
    /// a failure.
    unsupported: bool,
    /// The phases of this real frame's generate, when it made them, and the
    /// phase the next call of Cuvee's must ask for to be given it. None
    /// sends the rest of the frame to MetalFX: no phases yet, or the
    /// generator failed within the frame.
    generated: Option<(&'static [f32], usize)>,
    /// The generator kept the real frame just before this one, so it need
    /// not be reset.
    continues: bool,
    /// The generator's last use.
    last: Use,
    /// The [`Backend::clock`] of the last call of Cuvee's.
    last_cuvee: Duration,
    evaluations: u64,
    /// The marker's last value written.
    marker: u64,
}

impl<G, K> Default for Layer<G, K> {
    fn default() -> Self {
        Self {
            generator: None,
            retired: Vec::new(),
            refused: None,
            unsupported: false,
            generated: None,
            continues: false,
            last: Use::Never,
            last_cuvee: Duration::ZERO,
            evaluations: 0,
            marker: 0,
        }
    }
}

/// Who makes the frame one call asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Route {
    /// Apple's MetalFX: the encode goes to it unchanged.
    Apple,
    /// Cuvee's generator: every phase of the real frame is `phases`, and
    /// this call's frame is `phases[phase]`.
    Cuvee {
        phases: &'static [f32],
        phase: usize,
    },
}

/// The routing table (see the module's doc): who makes the frame of index
/// `index` when the game asks for `count` per real frame, in a batch pacing
/// asks `ask` of.
pub fn route(count: Option<u32>, index: Option<u32>, ask: Ask) -> Route {
    let (Some(count), Some(index)) = (count, index) else {
        return Route::Apple;
    };
    let phases: &'static [f32] = match (count, ask) {
        (2, Ask::Nothing) => &THREE_X,
        (3, Ask::Nothing) => &FOUR_X,
        (2, Ask::Drain) => &DRAINED_THREE_X,
        (3, Ask::Drain) => &DRAINED_FOUR_X,
        (2, Ask::Refill) => &REFILLED_THREE_X,
        (3, Ask::Refill) => &REFILLED_FOUR_X,
        _ => return Route::Apple,
    };
    // The game's indexes: a refill's extra phase has none.
    match (index as usize).checked_sub(1) {
        Some(phase) if phase < count as usize => Route::Cuvee { phases, phase },
        _ => Route::Apple,
    }
}

impl<G, K: PartialEq + Copy> Layer<G, K> {
    /// Decides one encode, having Cuvee's frame encoded through the backend
    /// when it is Cuvee's to make.
    pub fn evaluate<B: Backend<Generator = G, Key = K>>(
        &mut self,
        backend: &mut B,
        call: Call,
    ) -> Answer {
        self.evaluations += 1;
        // Index 1, or none, starts a real frame.
        let first = call.index.is_none_or(|i| i <= 1);
        // Whether the generator kept the real frame before this one; it keeps
        // this one only if Cuvee takes its index 1.
        let continues = first && std::mem::take(&mut self.continues);
        if first {
            self.generated = None;
            let cuvee = matches!(
                route(call.count, Some(1), Ask::Nothing),
                Route::Cuvee { .. }
            );
            backend.note(Event::Frame(Mode {
                count: call.count,
                cuvee,
            }));
        }
        self.collect(backend);
        let routed = route(call.count, call.index, call.ask);
        let now = backend.clock();
        if matches!(routed, Route::Cuvee { .. }) {
            self.last_cuvee = now;
        } else {
            self.retire_idle(backend, now);
        }
        let answer = match routed {
            Route::Cuvee { phases, phase } => {
                let made = if phase == 0 {
                    self.start(backend, call, phases, continues)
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
                    // The game's last index brings the extra frame's phase.
                    if phase + 2 == phases.len() && call.ask == Ask::Refill {
                        self.copy_extra(backend, phase + 1);
                    }
                    Answer::Generated
                } else {
                    Answer::Forward
                }
            }
            Route::Apple => Answer::Forward,
        };
        let cuvee = matches!(routed, Route::Cuvee { .. });
        if cuvee && answer == Answer::Forward && self.refused.is_some() && self.unsupported {
            backend.note(Event::InputsRefused);
        }
        backend.note(Event::Answered { cuvee, answer });
        answer
    }

    /// At a real frame's first index: hands the inputs to the generator,
    /// making one when needed, and encodes every phase. False when MetalFX
    /// must make this frame. `continues`: the generator kept the real frame
    /// just before.
    fn start<B: Backend<Generator = G, Key = K>>(
        &mut self,
        backend: &mut B,
        call: Call,
        phases: &'static [f32],
        mut continues: bool,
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
                        continues = false;
                        self.generator.insert(made)
                    }
                    Err(failure) => return self.refuse(backend, key, Step::Create, failure),
                },
            };
            if !continues || call.reset {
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
        let generated = backend.generate(generator, phases);
        self.used(backend);
        match generated {
            Ok(made) => {
                self.continues = true;
                if !made {
                    backend.note(Event::Kept);
                }
                made
            }
            Err(failure) => self.refuse(backend, key, Step::Generate, failure),
        }
    }

    fn copy_out<B: Backend<Generator = G, Key = K>>(
        &mut self,
        backend: &mut B,
        phase: usize,
    ) -> bool {
        let Some(generator) = &mut self.generator else {
            return false;
        };
        let copied = backend.copy_out(generator, phase);
        self.used(backend);
        let Err(failure) = copied else {
            return true;
        };
        let key = backend.key();
        self.refuse(backend, key, Step::CopyOut, failure)
    }

    /// Copies a refilled batch's extra phase out. A failure leaves the
    /// generator as it is: the backend calls the refill off.
    fn copy_extra<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B, phase: usize) {
        let Some(generator) = &mut self.generator else {
            return;
        };
        let copied = backend.copy_extra(generator, phase);
        self.used(backend);
        if copied.is_err() {
            backend.note(Event::ExtraRefused);
        }
    }

    /// Stops the generator for these inputs: it is retired, and frames with
    /// the same inputs go to MetalFX until they change. Always false.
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
        self.unsupported = matches!(failure, Failure::Unsupported(_));
        self.generated = None;
        false
    }

    /// Marks the generator's use just encoded: the marker's next value once
    /// the GPU is past it.
    fn used<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B) {
        let value = self.marker + 1;
        self.last = if backend.signal(value) {
            self.marker = value;
            Use::Marked(value)
        } else {
            Use::Unmarked
        };
    }

    fn retire<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B) {
        let last = std::mem::replace(&mut self.last, Use::Never);
        if let Some(generator) = self.generator.take() {
            backend.note(Event::Retired);
            self.retired.push(Retired {
                generator,
                last,
                due: self.evaluations + RETIRE_AFTER_EVALUATIONS,
            });
        }
    }

    /// Between calls, at each of the game's frames: retires a generator no
    /// call of Cuvee's has used for [`IDLE_RETIRE`], and destroys the
    /// replaced ones the GPU is done with. Never waits.
    pub fn idle<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B) {
        let now = backend.clock();
        self.retire_idle(backend, now);
        self.collect(backend);
    }

    fn retire_idle<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B, now: Duration) {
        if self.generator.is_some() && now.saturating_sub(self.last_cuvee) >= IDLE_RETIRE {
            backend.note(Event::Idle);
            self.retire(backend);
        }
    }

    /// Destroys the replaced generators the GPU is done with; never waits.
    fn collect<B: Backend<Generator = G, Key = K>>(&mut self, backend: &mut B) {
        let completed = backend.completed();
        let evaluations = self.evaluations;
        let before = self.retired.len();
        self.retired.retain(|r| match r.last {
            Use::Never => false,
            Use::Marked(value) => completed.is_none_or(|done| done < value),
            Use::Unmarked => r.due > evaluations,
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
        let uses = std::iter::once(self.last).chain(self.retired.iter().map(|r| r.last));
        let (mut unmarked, mut needed) = (false, None);
        for last in uses {
            match last {
                Use::Never => {}
                Use::Marked(value) => needed = needed.max(Some(value)),
                Use::Unmarked => unmarked = true,
            }
        }
        let done = !unmarked
            && needed.is_none_or(|value| {
                backend.completed().is_some_and(|c| c >= value)
                    || backend.wait(value, DRAIN_TIMEOUT)
            });
        self.last = Use::Never;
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
    use crate::mfg::{Input, format};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A fake generator: its number, whether it holds a previous frame, and
    /// a log of drops shared with the test.
    struct Fake {
        id: u32,
        previous: bool,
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
        /// The generator makes no phases from its first frame after it was
        /// made or reset, as the real one.
        keeps_first: bool,
        fail_copy: bool,
        fail_extra: bool,
        /// None: no marker.
        marker: Option<u64>,
        signals_fail: bool,
        wait_reaches: bool,
        /// What the layer told the trace, apart from the log.
        notes: Vec<Event>,
        /// The phases of each generate.
        phases: Vec<Vec<f32>>,
        /// What `clock` answers.
        clock: Duration,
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
                previous: false,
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
            g.previous = false;
        }
        fn generate(&mut self, g: &mut Fake, phases: &[f32]) -> Result<bool, Failure> {
            self.log
                .push(format!("generate {} x{}", g.id, phases.len()));
            self.phases.push(phases.to_vec());
            if self.fail_generate {
                Err(Failure::Failed)
            } else {
                // Only a generator as the real one is, with keeps_first, makes
                // nothing from a first frame; the others test routing alone.
                let made = g.previous || !self.keeps_first;
                g.previous = true;
                Ok(made)
            }
        }
        fn copy_out(&mut self, g: &mut Fake, phase: usize) -> Result<(), Failure> {
            self.log.push(format!("copy {} {phase}", g.id));
            if self.fail_copy {
                Err(Failure::Failed)
            } else {
                Ok(())
            }
        }
        fn copy_extra(&mut self, g: &mut Fake, phase: usize) -> Result<(), Failure> {
            self.log.push(format!("extra {} {phase}", g.id));
            if self.fail_extra {
                Err(Failure::Failed)
            } else {
                Ok(())
            }
        }
        fn signal(&mut self, value: u64) -> bool {
            if self.marker.is_none() || self.signals_fail {
                return false;
            }
            self.log.push(format!("signal {value}"));
            true
        }
        fn completed(&mut self) -> Option<u64> {
            self.marker
        }
        fn wait(&mut self, value: u64, timeout: Duration) -> bool {
            self.log
                .push(format!("wait {value} {}ms", timeout.as_millis()));
            self.wait_reaches
        }
        fn note(&mut self, event: Event) {
            self.notes.push(event);
        }
        fn clock(&mut self) -> Duration {
            self.clock
        }
    }

    fn call(count: u32, index: u32) -> Call {
        Call {
            count: Some(count),
            index: Some(index),
            mvec_jittered: None,
            reset: false,
            start: None,
            ask: Ask::Nothing,
        }
    }

    /// One real frame at `count`: every index, in order.
    fn frame(layer: &mut Layer<Fake, u32>, b: &mut Script, count: u32) -> Vec<Answer> {
        let n = match route(Some(count), Some(1), Ask::Nothing) {
            Route::Cuvee { phases, .. } => phases.len() as u32,
            Route::Apple => 1,
        };
        (1..=n).map(|i| layer.evaluate(b, call(count, i))).collect()
    }

    use Answer::{Forward, Generated};

    #[test]
    fn a_first_frame_is_kept_and_goes_to_metalfx() {
        let mut b = Script {
            keeps_first: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert_eq!(frame(&mut layer, &mut b, 3), [Generated; 3]);
        assert_eq!(
            b.log,
            [
                "create 1",
                "reset 1",
                "set 1",
                "generate 1 x3",
                "set 1",
                "generate 1 x3",
                "copy 1 0",
                "copy 1 1",
                "copy 1 2"
            ]
        );
        assert!(b.notes.contains(&Event::Kept));
        // Keeping is not a refusal: the inputs are not held back.
        assert!(!b.notes.iter().any(|n| matches!(n, Event::Refused { .. })));
    }

    #[test]
    fn after_a_reset_one_frame_goes_to_metalfx() {
        let mut b = Script {
            keeps_first: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 2);
        assert_eq!(frame(&mut layer, &mut b, 2), [Generated; 2]);
        let reset = Call {
            reset: true,
            ..call(2, 1)
        };
        assert_eq!(layer.evaluate(&mut b, reset), Forward);
        assert_eq!(layer.evaluate(&mut b, call(2, 2)), Forward);
        assert_eq!(frame(&mut layer, &mut b, 2), [Generated; 2]);
        // A frame MetalFX made in between leaves a gap: kept again.
        frame(&mut layer, &mut b, 1);
        assert_eq!(frame(&mut layer, &mut b, 2), [Forward; 2]);
        assert_eq!(frame(&mut layer, &mut b, 2), [Generated; 2]);
        assert_eq!(b.made, 1);
    }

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
                mvec_jittered: None,
                reset: false,
                start: None,
                ask: Ask::Nothing,
            },
            Call {
                count: Some(3),
                index: None,
                mvec_jittered: None,
                reset: false,
                start: None,
                ask: Ask::Nothing,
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

    /// Depth in a format no Apple GPU has.
    const DEPTH_24: Failure = Failure::Unsupported(Unsupported::Format {
        input: Input::Depth,
        format: format::DEPTH24_UNORM_STENCIL8,
    });

    #[test]
    fn unsupported_inputs_go_to_apple_until_they_change() {
        let mut b = Script {
            fail_create: Some(DEPTH_24),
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
        assert_eq!(layer.evaluate(&mut b, call(3, 1)), Forward);
        assert!(!layer.has_generator());
        assert_eq!(layer.retired(), 2);
        assert_eq!(layer.evaluate(&mut b, call(3, 2)), Forward);
        assert_eq!(layer.evaluate(&mut b, call(3, 3)), Forward);
        // Refused, not merely dropped: the same inputs stay with Apple even
        // though setting them would now succeed.
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert_eq!(b.made, 2);
    }

    #[test]
    fn a_failed_set_or_generate_refuses() {
        for b in [
            Script {
                fail_set: vec![Failure::Failed],
                ..Script::default()
            },
            Script {
                fail_generate: true,
                ..Script::default()
            },
        ] {
            let mut b = b;
            let mut layer = Layer::default();
            assert_eq!(layer.evaluate(&mut b, call(3, 1)), Forward);
            assert!(!layer.has_generator());
            assert_eq!(layer.retired(), 1);
            assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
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

    /// The marker value of each use the layer had signalled, in order.
    fn signals(b: &Script) -> Vec<u64> {
        b.log
            .iter()
            .filter_map(|l| l.strip_prefix("signal ")?.parse().ok())
            .collect()
    }

    #[test]
    fn every_use_of_a_generator_is_marked_once_encoded() {
        let mut b = Script {
            marker: Some(0),
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        // The generate, then each copy, each after its own step.
        assert_eq!(signals(&b), [1, 2, 3, 4]);
        assert_eq!(
            b.log[b.log.len() - 2..],
            ["copy 1 2".to_string(), "signal 4".to_string()]
        );
        b.log.clear();
        // MetalFX's frames use no generator.
        frame(&mut layer, &mut b, 1);
        assert!(signals(&b).is_empty());
    }

    #[test]
    fn a_replaced_generator_goes_once_the_marker_passes_its_last_use() {
        let mut b = Script {
            marker: Some(0),
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.retired(), 1);
        // Generator 1's last use was marked 4.
        b.marker = Some(3);
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.retired(), 1, "not until the GPU is past it");
        b.marker = Some(4);
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.retired(), 0);
        assert_eq!(*b.dropped.borrow(), [1]);
    }

    #[test]
    fn a_generator_the_gpu_never_used_goes_at_once() {
        let mut b = Script {
            fail_set: vec![Failure::Changed],
            marker: Some(0),
            ..Script::default()
        };
        let mut layer = Layer::default();
        layer.evaluate(&mut b, call(3, 1));
        assert_eq!(layer.retired(), 1);
        layer.evaluate(&mut b, call(3, 2));
        assert_eq!(layer.retired(), 0);
        assert_eq!(*b.dropped.borrow(), [1]);
    }

    /// Evaluates index 1 until the layer has made `n` evaluations, as many
    /// times as that takes counted beforehand, so that a layer that does not
    /// count them fails rather than loops.
    fn until_evaluation(layer: &mut Layer<Fake, u32>, b: &mut Script, n: u64) {
        for _ in layer.evaluations..n {
            layer.evaluate(b, call(1, 1));
        }
        assert_eq!(layer.evaluations, n);
    }

    #[test]
    fn an_unmarked_use_waits_its_evaluations() {
        let mut b = Script {
            marker: Some(0),
            signals_fail: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        b.signals_fail = false;
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.retired(), 1);
        b.marker = Some(u64::MAX);
        until_evaluation(&mut layer, &mut b, 3 + RETIRE_AFTER_EVALUATIONS);
        assert_eq!(layer.retired(), 1);
        layer.evaluate(&mut b, call(1, 1));
        assert_eq!(layer.retired(), 0);
    }

    #[test]
    fn without_a_marker_a_replaced_generator_goes_after_its_evaluations() {
        let mut b = Script::default();
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        layer.evaluate(&mut b, call(3, 1));
        // Retired at evaluation 4, due at 4 + RETIRE_AFTER_EVALUATIONS.
        until_evaluation(&mut layer, &mut b, 3 + RETIRE_AFTER_EVALUATIONS);
        assert_eq!(layer.retired(), 1);
        layer.evaluate(&mut b, call(1, 1));
        assert_eq!(layer.retired(), 0);
    }

    /// Just short of the idle time.
    const NEARLY_IDLE: Duration = IDLE_RETIRE.saturating_sub(Duration::from_nanos(1));

    /// A backend with a marker the GPU has not passed, the generator's first
    /// frame kept as the real one does.
    fn marked() -> Script {
        Script {
            marker: Some(0),
            keeps_first: true,
            ..Script::default()
        }
    }

    #[test]
    fn a_game_at_2x_for_the_idle_time_retires_the_generator() {
        let (mut layer, mut b) = (Layer::default(), marked());
        frame(&mut layer, &mut b, 3);
        b.clock = NEARLY_IDLE;
        frame(&mut layer, &mut b, 1);
        assert!(layer.has_generator());
        // A 3x or 4x call starts the idle time again.
        frame(&mut layer, &mut b, 3);
        b.clock = NEARLY_IDLE * 2;
        frame(&mut layer, &mut b, 1);
        assert!(layer.has_generator());
        b.clock = NEARLY_IDLE + IDLE_RETIRE;
        frame(&mut layer, &mut b, 1);
        assert!(!layer.has_generator());
        assert!(b.notes.contains(&Event::Idle));
        // Freed only once the GPU is past its last use.
        assert_eq!((layer.retired(), b.dropped.borrow().len()), (1, 0));
        b.marker = Some(u64::MAX);
        frame(&mut layer, &mut b, 1);
        assert_eq!((layer.retired(), b.dropped.borrow().clone()), (0, vec![1]));
    }

    #[test]
    fn with_no_call_at_all_idle_retires_the_generator() {
        let (mut layer, mut b) = (Layer::default(), marked());
        frame(&mut layer, &mut b, 3);
        b.clock = NEARLY_IDLE;
        layer.idle(&mut b);
        assert!(layer.has_generator());
        assert!(!b.notes.contains(&Event::Idle));
        b.clock = IDLE_RETIRE;
        layer.idle(&mut b);
        assert!(!layer.has_generator());
        assert!(b.notes.contains(&Event::Idle));
        assert!(b.dropped.borrow().is_empty());
        b.marker = Some(u64::MAX);
        layer.idle(&mut b);
        assert_eq!(*b.dropped.borrow(), [1]);
    }

    #[test]
    fn idle_with_no_generator_does_nothing() {
        let (mut layer, mut b) = (Layer::default(), marked());
        b.clock = IDLE_RETIRE * 2;
        layer.idle(&mut b);
        frame(&mut layer, &mut b, 1);
        assert!(
            b.notes
                .iter()
                .all(|n| !matches!(n, Event::Idle | Event::Retired))
        );
    }

    #[test]
    fn a_return_to_4x_after_an_idle_retire_makes_a_new_generator() {
        let (mut layer, mut b) = (Layer::default(), marked());
        frame(&mut layer, &mut b, 3);
        assert_eq!(frame(&mut layer, &mut b, 3), [Generated; 3]);
        b.clock = IDLE_RETIRE;
        frame(&mut layer, &mut b, 1);
        // The new generator has nothing to generate from: MetalFX makes the
        // frame, as on first use.
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert_eq!(frame(&mut layer, &mut b, 3), [Generated; 3]);
        assert_eq!(b.made, 2);
    }

    #[test]
    fn a_loading_screen_retires_and_the_next_4x_frame_starts_afresh() {
        let (mut layer, mut b) = (Layer::default(), marked());
        frame(&mut layer, &mut b, 3);
        frame(&mut layer, &mut b, 3);
        // No evaluation while the game's frames go on, each ticking idle.
        let tick = IDLE_RETIRE / 4;
        for n in 1..=8 {
            b.clock = tick * n;
            layer.idle(&mut b);
            assert_eq!(layer.has_generator(), n < 4, "tick {n}");
        }
        b.log.clear();
        assert_eq!(frame(&mut layer, &mut b, 3), [Forward; 3]);
        assert_eq!(b.log[..3], ["create 2", "reset 2", "set 2"]);
    }

    #[test]
    fn idle_and_a_4x_call_at_once_never_use_a_retired_generator() {
        // Idle first: the call makes a new generator; the old one waits.
        let (mut layer, mut b) = (Layer::default(), marked());
        frame(&mut layer, &mut b, 3);
        b.clock = IDLE_RETIRE;
        layer.idle(&mut b);
        b.log.clear();
        frame(&mut layer, &mut b, 3);
        assert!(
            b.log
                .iter()
                .all(|l| !l.ends_with(" 1") && !l.contains(" 1 "))
        );
        assert_eq!(b.made, 2);
        assert!(b.dropped.borrow().is_empty());
        // The call first: it keeps the generator alive, so idle leaves it.
        let (mut layer, mut b) = (Layer::default(), marked());
        frame(&mut layer, &mut b, 3);
        b.clock = IDLE_RETIRE;
        frame(&mut layer, &mut b, 3);
        layer.idle(&mut b);
        assert!(layer.has_generator());
        assert_eq!(b.made, 1);
    }

    #[test]
    fn draining_with_nothing_alive_does_nothing() {
        let (mut layer, mut b) = (
            Layer::<Fake, u32>::default(),
            Script {
                marker: Some(0),
                ..Script::default()
            },
        );
        assert_eq!(layer.drain(&mut b), Drained::Nothing);
        assert!(b.log.is_empty());
    }

    #[test]
    fn draining_destroys_every_generator_once_the_gpu_is_done() {
        let mut b = Script {
            marker: Some(0),
            wait_reaches: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        frame(&mut layer, &mut b, 3);
        assert_eq!(layer.retired(), 1);
        b.log.clear();
        assert_eq!(layer.drain(&mut b), Drained::Destroyed);
        // No command buffer to write in: it waits for the last use's value.
        assert_eq!(b.log, ["wait 8 2000ms"]);
        let mut dropped = b.dropped.borrow().clone();
        dropped.sort_unstable();
        assert_eq!(dropped, [1, 2]);
        assert!(!layer.has_generator());
        assert_eq!(layer.retired(), 0);
    }

    #[test]
    fn draining_skips_the_wait_when_the_marker_is_already_past() {
        // The marker already past the frame's last use, 4.
        let mut b = Script {
            marker: Some(4),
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
                marker: Some(0),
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
            marker: Some(0),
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
                    route(Some(count), Some(phase as u32 + 1), Ask::Nothing),
                    Route::Cuvee { phases, phase }
                );
            }
            assert_eq!(
                route(Some(count), Some(phases.len() as u32 + 1), Ask::Nothing),
                Route::Apple
            );
            assert_eq!(route(Some(count), Some(0), Ask::Nothing), Route::Apple);
            assert_eq!(route(Some(count), None, Ask::Nothing), Route::Apple);
        }
        for count in [0, 1, 4] {
            assert_eq!(route(Some(count), Some(1), Ask::Nothing), Route::Apple);
            assert_eq!(route(Some(count), Some(1), Ask::Drain), Route::Apple);
        }
        assert_eq!(route(None, Some(1), Ask::Nothing), Route::Apple);
    }

    #[test]
    fn a_drained_batch_splits_the_gap_one_fewer_ways_and_ends_at_the_real_frame() {
        for (count, phases) in [(2, &DRAINED_THREE_X[..]), (3, &DRAINED_FOUR_X[..])] {
            let n = phases.len();
            for (phase, &t) in phases.iter().enumerate() {
                assert_eq!(
                    route(Some(count), Some(phase as u32 + 1), Ask::Drain),
                    Route::Cuvee { phases, phase }
                );
                // The shown phases and the dropped one split the gap n
                // ways: the dropped one is the real frame's time.
                assert_eq!(t, (phase + 1) as f32 / n as f32);
            }
            assert_eq!(
                route(Some(count), Some(n as u32 + 1), Ask::Drain),
                Route::Apple
            );
        }
    }

    #[test]
    fn a_drained_frame_generates_its_own_phases() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        let drained = |index| Call {
            ask: Ask::Drain,
            ..call(3, index)
        };
        for index in 1..=3 {
            assert_eq!(layer.evaluate(&mut b, drained(index)), Generated);
        }
        assert_eq!(b.phases.last(), Some(&DRAINED_FOUR_X.to_vec()));
    }

    #[test]
    fn a_refilled_batch_splits_the_gap_one_more_way_its_last_phase_extra() {
        for (count, phases) in [(2, &REFILLED_THREE_X[..]), (3, &REFILLED_FOUR_X[..])] {
            let n = phases.len();
            assert_eq!(n, count as usize + 1);
            for (phase, &t) in phases.iter().enumerate() {
                // The phases and the real frame split the gap n + 1 ways.
                assert!((t - (phase + 1) as f32 / (n + 1) as f32).abs() < 1e-6);
                let routed = route(Some(count), Some(phase as u32 + 1), Ask::Refill);
                if phase < count as usize {
                    assert_eq!(routed, Route::Cuvee { phases, phase });
                } else {
                    assert_eq!(routed, Route::Apple, "the extra phase has no index");
                }
            }
        }
    }

    #[test]
    fn a_refilled_frame_copies_its_extra_phase_with_its_last_index() {
        for (count, phases, expected) in [
            (
                2,
                &REFILLED_THREE_X[..],
                &["copy 1 0", "copy 1 1", "extra 1 2"][..],
            ),
            (
                3,
                &REFILLED_FOUR_X[..],
                &["copy 1 0", "copy 1 1", "copy 1 2", "extra 1 3"][..],
            ),
        ] {
            let (mut layer, mut b) = (Layer::default(), Script::default());
            frame(&mut layer, &mut b, count);
            let refilled = |index| Call {
                ask: Ask::Refill,
                ..call(count, index)
            };
            b.log.clear();
            for index in 1..=count {
                assert_eq!(layer.evaluate(&mut b, refilled(index)), Generated);
            }
            assert_eq!(b.phases.last(), Some(&phases.to_vec()));
            let copies: Vec<&str> = b
                .log
                .iter()
                .map(String::as_str)
                .filter(|l| l.starts_with("copy") || l.starts_with("extra"))
                .collect();
            assert_eq!(copies, expected, "{count} generated");
        }
    }

    #[test]
    fn a_failed_extra_copy_keeps_the_generator() {
        let (mut layer, mut b) = (Layer::default(), Script::default());
        frame(&mut layer, &mut b, 3);
        b.fail_extra = true;
        for index in 1..=3 {
            let call = Call {
                ask: Ask::Refill,
                ..call(3, index)
            };
            assert_eq!(layer.evaluate(&mut b, call), Generated);
        }
        assert!(b.notes.contains(&Event::ExtraRefused));
        assert_eq!(frame(&mut layer, &mut b, 3), [Generated; 3]);
    }

    use crate::mfg::trace::{Event as E, Mode, Step};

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
                    failure: Failure::Failed
                },
                E::Retired,
                fell_back,
                fell_back,
                fell_back,
            ]
        );
    }

    #[test]
    fn frames_given_up_for_unsupported_inputs_are_told_apart() {
        let mut b = Script {
            fail_create: Some(DEPTH_24),
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        frame(&mut layer, &mut b, 3);
        let given_up = b.notes.iter().filter(|n| **n == E::InputsRefused).count();
        assert_eq!(given_up, 6);
        // MetalFX's own frames, and a failure that is not of the inputs, are
        // not counted.
        let mut b = Script {
            fail_generate: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        frame(&mut layer, &mut b, 1);
        assert!(!b.notes.contains(&E::InputsRefused), "{:?}", b.notes);
    }

    #[test]
    fn each_failing_step_is_named() {
        let cases = [
            (
                Script {
                    fail_create: Some(DEPTH_24),
                    ..Script::default()
                },
                Step::Create,
                DEPTH_24,
            ),
            (
                Script {
                    fail_set: vec![Failure::Failed],
                    ..Script::default()
                },
                Step::SetInputs,
                Failure::Failed,
            ),
            (
                Script {
                    fail_copy: true,
                    ..Script::default()
                },
                Step::CopyOut,
                Failure::Failed,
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
            marker: Some(0),
            wait_reaches: true,
            ..Script::default()
        };
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        frame(&mut layer, &mut b, 3);
        b.marker = Some(4);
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
        let mut b = Script::default();
        let mut layer = Layer::default();
        frame(&mut layer, &mut b, 3);
        b.fail_set = vec![Failure::Changed];
        layer.evaluate(&mut b, call(3, 1));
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
