//! NGX's names and numbers the library uses, from NVIDIA's public NGX
//! headers (`nvsdk_ngx.h`, `nvsdk_ngx_defs.h`), and the evaluations waiting
//! for the interpolator encodes D3DMetal makes for them ([`Waiting`]).

use std::collections::VecDeque;

use super::layer::Call;

/// `NVSDK_NGX_Result_Success`.
pub const SUCCESS: u32 = 1;

/// Whether an NGX result is a success: NGX sets the high bits on failures.
pub fn succeeded(result: u32) -> bool {
    /// `NVSDK_NGX_Result_FAIL_Flag`, which every failure carries.
    const FAIL_FLAG: u32 = 0xBAD0_0000;
    result & FAIL_FLAG != FAIL_FLAG
}

/// `NVSDK_NGX_Feature_FrameGeneration`: the kind of feature DLSS frame
/// generation is.
pub const FRAME_GENERATION: u32 = 11;

/// The `DLSSG.*` parameters the library reads or answers, as the C strings
/// NGX's parameter object takes.
pub mod key {
    use std::ffi::CStr;

    /// Most frames generated per real frame; D3DMetal does not answer it,
    /// so Streamline offers 2x only until the library does.
    pub const MULTI_FRAME_COUNT_MAX: &CStr = c"DLSSG.MultiFrameCountMax";
    pub const MULTI_FRAME_COUNT: &CStr = c"DLSSG.MultiFrameCount";
    pub const MULTI_FRAME_INDEX: &CStr = c"DLSSG.MultiFrameIndex";
    pub const JITTER_OFFSET_X: &CStr = c"DLSSG.JitterOffsetX";
    pub const JITTER_OFFSET_Y: &CStr = c"DLSSG.JitterOffsetY";
    pub const MVEC_JITTERED: &CStr = c"DLSSG.MvecJittered";
    pub const RESET: &CStr = c"DLSSG.Reset";
}

/// Evaluations whose encodes may be waiting at once: Streamline keeps three
/// real frames in flight, of three evaluations each at 4x, so more means
/// the encodes no longer follow the evaluations.
pub const MAX_WAITING: usize = 16;

/// The frame generation evaluations whose interpolator encodes have not
/// come yet, oldest first.
///
/// D3DMetal encodes its interpolator once per evaluation, in the same
/// order, but on its own thread once the command list holding the
/// evaluation runs, after `EvaluateFeature` has returned. So each
/// evaluation's values wait here, and each encode takes the oldest of its
/// own frame.
///
/// Whose frame an encode is of, the camera's jitter says, which D3DMetal
/// hands on as given: a game that upscales or smooths edges over time has
/// another one each frame. Should an evaluation ever get no encode, every
/// encode after it would otherwise take the values meant for the one
/// before. Without jitter, only their order tells them apart.
///
/// Whose an evaluation is, only its feature's handle says. Its values do
/// not: Streamline has one parameter object for all its features, so an
/// upscaler's evaluation still holds the count and index of the generated
/// frame evaluated before it.
#[derive(Debug, Default)]
pub struct Waiting {
    /// The handles that stand for frame generation features.
    features: Vec<usize>,
    calls: VecDeque<Evaluation>,
    next: u64,
    /// Only the order of the encodes counts: one had a jitter that no
    /// evaluation waiting has, and none since had the oldest's. So
    /// D3DMetal may hand jitter on changed, say with the other sign.
    by_order: bool,
}

/// An evaluation waiting for its encode.
#[derive(Debug)]
struct Evaluation {
    ticket: Ticket,
    jitter: Option<Jitter>,
    call: Call,
}

/// How far the camera of a frame is moved within a pixel, in x and y:
/// `DLSSG.JitterOffset` of an evaluation, `jitterOffset` of an encode.
pub type Jitter = (f32, f32);

/// Which queued evaluation, to take it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);

/// What an encode took.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Taken {
    pub call: Call,
    /// How many older evaluations of other frames were forgotten: no
    /// encode came for them.
    pub passed: usize,
}

/// What queueing an evaluation did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Queued {
    pub ticket: Ticket,
    /// MAX_WAITING evaluations were waiting already, so the encodes had
    /// stopped following them: they were forgotten, and the queue starts
    /// again with this one.
    pub restarted: bool,
}

impl Waiting {
    pub const fn new() -> Self {
        Self {
            features: Vec::new(),
            calls: VecDeque::new(),
            next: 0,
            by_order: false,
        }
    }

    /// NGX made a feature of kind `kind` and gave `handle` for it. A handle
    /// stands for the last feature NGX gave it for, since a released
    /// feature's may be given again.
    pub fn made(&mut self, kind: u32, handle: usize) {
        self.features.retain(|&known| known != handle);
        if kind == FRAME_GENERATION {
            self.features.push(handle);
        }
    }

    /// Queues the values of an evaluation of the feature `handle` for its
    /// encode, with its frame's jitter, None when unset. Only frame
    /// generation's evaluations lead to an interpolator encode; any other
    /// feature's is not queued.
    pub fn queue(&mut self, handle: usize, jitter: Option<Jitter>, call: Call) -> Option<Queued> {
        if !self.features.contains(&handle) {
            return None;
        }
        let ticket = Ticket(self.next);
        self.next = self.next.wrapping_add(1);
        let restarted = self.calls.len() >= MAX_WAITING;
        if restarted {
            self.calls.clear();
        }
        self.calls.push_back(Evaluation {
            ticket,
            jitter,
            call,
        });
        Some(Queued { ticket, restarted })
    }

    /// Takes back an evaluation D3DMetal refused, so no encode will come
    /// for it; nothing when its encode has come already.
    pub fn withdraw(&mut self, ticket: Ticket) {
        self.calls.retain(|waiting| waiting.ticket != ticket);
    }

    /// The values for the encode at hand, of a frame with `jitter`: those of
    /// the oldest evaluation waiting with it. Where jitter does not tell, as
    /// in a game that gives none, those of the oldest of all.
    pub fn take(&mut self, jitter: Jitter) -> Option<Taken> {
        let own = self
            .calls
            .iter()
            .position(|waiting| waiting.jitter == Some(jitter));
        self.by_order = match own {
            Some(0) => false,
            Some(_) => self.by_order,
            None => true,
        };
        let passed = own.filter(|_| !self.by_order).unwrap_or(0);
        self.calls.drain(..passed);
        let call = self.calls.pop_front()?.call;
        Some(Taken { call, passed })
    }

    /// The game lets the feature `handle` go. Whether frame generation goes
    /// with it, and with that every evaluation waiting.
    pub fn release(&mut self, handle: usize) -> bool {
        let generates = self.features.contains(&handle);
        if generates {
            self.forget();
        }
        generates
    }

    /// Forgets every waiting evaluation: frame generation goes.
    pub fn forget(&mut self) {
        self.calls.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `NVSDK_NGX_Feature_SuperSampling`: the kind of feature DLSS's
    /// upscaler is.
    const SUPER_SAMPLING: u32 = 1;
    /// The handles NGX gave for the two features of [`waiting`].
    const GENERATOR: usize = 0x1000;
    const UPSCALER: usize = 0x2000;

    /// The jitters of a frame and of the ones after it. The second is the
    /// first with the other sign, as games' patterns of jitter hold too.
    const FRAME: Jitter = (0.0625, -0.1875);
    const NEXT: Jitter = (-0.0625, 0.1875);
    const LATER: Jitter = (0.3125, 0.0625);

    /// Nothing waiting, in a game with an upscaler and frame generation.
    fn waiting() -> Waiting {
        let mut waiting = Waiting::new();
        waiting.made(SUPER_SAMPLING, UPSCALER);
        waiting.made(FRAME_GENERATION, GENERATOR);
        waiting
    }

    fn call(index: u32) -> Call {
        Call {
            count: Some(3),
            index: Some(index),
            mvec_jittered: None,
            reset: false,
            seen: crate::pacing::reflex::Seen::default(),
            ask: crate::pacing::drain::Ask::Nothing,
        }
    }

    /// Queues the evaluations of a whole frame at 4x.
    fn frame(waiting: &mut Waiting, jitter: Option<Jitter>) {
        for index in 1..=3 {
            waiting.queue(GENERATOR, jitter, call(index));
        }
    }

    /// The values the encode of a frame with `jitter` takes, when no older
    /// evaluation is passed over for them.
    fn take(waiting: &mut Waiting, jitter: Jitter) -> Option<Call> {
        let Taken { call, passed } = waiting.take(jitter)?;
        assert_eq!(passed, 0);
        Some(call)
    }

    #[test]
    fn encodes_take_the_evaluations_in_order() {
        let mut waiting = waiting();
        for index in 1..=3 {
            assert!(
                !waiting
                    .queue(GENERATOR, Some(FRAME), call(index))
                    .unwrap()
                    .restarted
            );
        }
        assert_eq!(take(&mut waiting, FRAME), Some(call(1)));
        waiting.queue(GENERATOR, Some(FRAME), call(1));
        assert_eq!(take(&mut waiting, FRAME), Some(call(2)));
        assert_eq!(take(&mut waiting, FRAME), Some(call(3)));
        assert_eq!(take(&mut waiting, FRAME), Some(call(1)));
        assert_eq!(take(&mut waiting, FRAME), None);
    }

    #[test]
    fn frames_that_wait_together_are_taken_in_order() {
        let mut waiting = waiting();
        frame(&mut waiting, Some(FRAME));
        frame(&mut waiting, Some(NEXT));
        for jitter in [FRAME, NEXT] {
            for index in 1..=3 {
                assert_eq!(take(&mut waiting, jitter), Some(call(index)));
            }
        }
        assert_eq!(take(&mut waiting, LATER), None);
    }

    #[test]
    fn an_evaluation_that_got_no_encode_costs_the_next_frame_nothing() {
        let mut waiting = waiting();
        frame(&mut waiting, Some(FRAME));
        assert_eq!(take(&mut waiting, FRAME), Some(call(1)));
        assert_eq!(take(&mut waiting, FRAME), Some(call(2)));
        frame(&mut waiting, Some(NEXT));
        let first = Taken {
            call: call(1),
            passed: 1,
        };
        assert_eq!(waiting.take(NEXT), Some(first));
        assert_eq!(take(&mut waiting, NEXT), Some(call(2)));
        assert_eq!(take(&mut waiting, NEXT), Some(call(3)));
        assert_eq!(take(&mut waiting, LATER), None);
    }

    #[test]
    fn frames_that_got_no_encode_at_all_are_passed_over() {
        let mut waiting = waiting();
        frame(&mut waiting, Some(FRAME));
        frame(&mut waiting, Some(NEXT));
        frame(&mut waiting, Some(LATER));
        let first = Taken {
            call: call(1),
            passed: 6,
        };
        assert_eq!(waiting.take(LATER), Some(first));
    }

    #[test]
    fn an_encode_no_evaluation_shares_the_jitter_of_takes_the_oldest() {
        for given in [None, Some(FRAME)] {
            let mut waiting = waiting();
            frame(&mut waiting, given);
            for index in 1..=3 {
                assert_eq!(take(&mut waiting, NEXT), Some(call(index)));
            }
        }
    }

    #[test]
    fn a_jitter_handed_on_with_the_other_sign_leaves_it_to_the_order() {
        let mut waiting = waiting();
        frame(&mut waiting, Some(LATER));
        for index in 1..=3 {
            assert_eq!(take(&mut waiting, (-LATER.0, -LATER.1)), Some(call(index)));
        }
        frame(&mut waiting, Some(FRAME));
        frame(&mut waiting, Some(NEXT));
        for jitter in [NEXT, FRAME] {
            for index in 1..=3 {
                assert_eq!(take(&mut waiting, jitter), Some(call(index)));
            }
        }
    }

    #[test]
    fn jitter_counts_again_once_it_is_the_oldest_evaluations() {
        let mut waiting = waiting();
        frame(&mut waiting, Some(FRAME));
        for index in 1..=3 {
            assert_eq!(take(&mut waiting, LATER), Some(call(index)));
        }
        frame(&mut waiting, Some(FRAME));
        assert_eq!(take(&mut waiting, FRAME), Some(call(1)));
        frame(&mut waiting, Some(NEXT));
        let first = Taken {
            call: call(1),
            passed: 2,
        };
        assert_eq!(waiting.take(NEXT), Some(first));
    }

    #[test]
    fn an_upscalers_evaluation_is_not_queued_though_it_carries_a_count() {
        let mut waiting = waiting();
        for index in 1..=3 {
            waiting.queue(GENERATOR, Some(FRAME), call(index));
            assert_eq!(waiting.queue(UPSCALER, Some(FRAME), call(index)), None);
        }
        for index in 1..=3 {
            assert_eq!(take(&mut waiting, FRAME), Some(call(index)));
        }
        assert_eq!(take(&mut waiting, FRAME), None);
    }

    #[test]
    fn frame_generation_that_sets_no_count_is_queued() {
        let mut waiting = waiting();
        let unset = Call {
            count: None,
            index: None,
            ..call(1)
        };
        assert!(waiting.queue(GENERATOR, Some(FRAME), unset).is_some());
        assert_eq!(take(&mut waiting, FRAME), Some(unset));
    }

    #[test]
    fn a_handle_given_again_stands_for_its_new_feature() {
        let mut waiting = waiting();
        waiting.made(SUPER_SAMPLING, GENERATOR);
        assert_eq!(waiting.queue(GENERATOR, Some(FRAME), call(1)), None);
        waiting.made(FRAME_GENERATION, UPSCALER);
        assert!(waiting.queue(UPSCALER, Some(FRAME), call(1)).is_some());
    }

    #[test]
    fn frame_generation_goes_with_its_own_feature_only() {
        let mut waiting = waiting();
        waiting.queue(GENERATOR, Some(FRAME), call(1));
        assert!(!waiting.release(UPSCALER));
        assert_eq!(take(&mut waiting, FRAME), Some(call(1)));
        waiting.queue(GENERATOR, Some(FRAME), call(2));
        assert!(waiting.release(GENERATOR));
        assert_eq!(take(&mut waiting, FRAME), None);
    }

    #[test]
    fn a_refused_evaluation_is_taken_back() {
        let mut waiting = waiting();
        waiting.queue(GENERATOR, Some(FRAME), call(1));
        let refused = waiting
            .queue(GENERATOR, Some(FRAME), call(2))
            .unwrap()
            .ticket;
        waiting.queue(GENERATOR, Some(FRAME), call(3));
        waiting.withdraw(refused);
        assert_eq!(take(&mut waiting, FRAME), Some(call(1)));
        assert_eq!(take(&mut waiting, FRAME), Some(call(3)));
        // Its encode came already: nothing else goes.
        let taken = waiting
            .queue(GENERATOR, Some(FRAME), call(1))
            .unwrap()
            .ticket;
        waiting.queue(GENERATOR, Some(FRAME), call(2));
        assert_eq!(take(&mut waiting, FRAME), Some(call(1)));
        waiting.withdraw(taken);
        assert_eq!(take(&mut waiting, FRAME), Some(call(2)));
    }

    #[test]
    fn encodes_that_stop_following_start_the_queue_again() {
        let mut waiting = waiting();
        for _ in 0..MAX_WAITING {
            assert!(
                !waiting
                    .queue(GENERATOR, Some(FRAME), call(1))
                    .unwrap()
                    .restarted
            );
        }
        assert!(
            waiting
                .queue(GENERATOR, Some(FRAME), call(2))
                .unwrap()
                .restarted
        );
        assert_eq!(take(&mut waiting, FRAME), Some(call(2)));
        assert_eq!(take(&mut waiting, FRAME), None);
    }

    #[test]
    fn a_feature_that_goes_forgets_its_evaluations() {
        let mut waiting = waiting();
        waiting.queue(GENERATOR, Some(FRAME), call(1));
        waiting.queue(GENERATOR, Some(FRAME), call(2));
        waiting.forget();
        assert_eq!(take(&mut waiting, FRAME), None);
    }

    #[test]
    fn failures_carry_the_fail_flag() {
        assert!(succeeded(SUCCESS));
        assert!(!succeeded(0xBAD0_0000));
        assert!(!succeeded(0xBAD0_0005));
        assert!(succeeded(0));
    }
}
