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
/// evaluation's values wait here, and each encode takes the oldest.
///
/// Whose an evaluation is, only its feature's handle says. Its values do
/// not: Streamline has one parameter object for all its features, so an
/// upscaler's evaluation still holds the count and index of the generated
/// frame evaluated before it.
#[derive(Debug, Default)]
pub struct Waiting {
    /// The handles that stand for frame generation features.
    features: Vec<usize>,
    calls: VecDeque<(Ticket, Call)>,
    next: u64,
}

/// Which queued evaluation, to take it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);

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
    /// encode. Only frame generation's evaluations lead to an interpolator
    /// encode; any other feature's is not queued.
    pub fn queue(&mut self, handle: usize, call: Call) -> Option<Queued> {
        if !self.features.contains(&handle) {
            return None;
        }
        let ticket = Ticket(self.next);
        self.next = self.next.wrapping_add(1);
        let restarted = self.calls.len() >= MAX_WAITING;
        if restarted {
            self.calls.clear();
        }
        self.calls.push_back((ticket, call));
        Some(Queued { ticket, restarted })
    }

    /// Takes back an evaluation D3DMetal refused, so no encode will come
    /// for it; nothing when its encode has come already.
    pub fn withdraw(&mut self, ticket: Ticket) {
        self.calls.retain(|(queued, _)| *queued != ticket);
    }

    /// The values of the oldest evaluation whose encode has not come, for
    /// the encode at hand.
    pub fn take(&mut self) -> Option<Call> {
        self.calls.pop_front().map(|(_, call)| call)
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

    #[test]
    fn encodes_take_the_evaluations_in_order() {
        let mut waiting = waiting();
        for index in 1..=3 {
            assert!(!waiting.queue(GENERATOR, call(index)).unwrap().restarted);
        }
        assert_eq!(waiting.take(), Some(call(1)));
        waiting.queue(GENERATOR, call(1));
        assert_eq!(waiting.take(), Some(call(2)));
        assert_eq!(waiting.take(), Some(call(3)));
        assert_eq!(waiting.take(), Some(call(1)));
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn an_upscalers_evaluation_is_not_queued_though_it_carries_a_count() {
        let mut waiting = waiting();
        for index in 1..=3 {
            waiting.queue(GENERATOR, call(index));
            assert_eq!(waiting.queue(UPSCALER, call(index)), None);
        }
        for index in 1..=3 {
            assert_eq!(waiting.take(), Some(call(index)));
        }
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn frame_generation_that_sets_no_count_is_queued() {
        let mut waiting = waiting();
        let unset = Call {
            count: None,
            index: None,
            ..call(1)
        };
        assert!(waiting.queue(GENERATOR, unset).is_some());
        assert_eq!(waiting.take(), Some(unset));
    }

    #[test]
    fn a_handle_given_again_stands_for_its_new_feature() {
        let mut waiting = waiting();
        waiting.made(SUPER_SAMPLING, GENERATOR);
        assert_eq!(waiting.queue(GENERATOR, call(1)), None);
        waiting.made(FRAME_GENERATION, UPSCALER);
        assert!(waiting.queue(UPSCALER, call(1)).is_some());
    }

    #[test]
    fn frame_generation_goes_with_its_own_feature_only() {
        let mut waiting = waiting();
        waiting.queue(GENERATOR, call(1));
        assert!(!waiting.release(UPSCALER));
        assert_eq!(waiting.take(), Some(call(1)));
        waiting.queue(GENERATOR, call(2));
        assert!(waiting.release(GENERATOR));
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn a_refused_evaluation_is_taken_back() {
        let mut waiting = waiting();
        waiting.queue(GENERATOR, call(1));
        let refused = waiting.queue(GENERATOR, call(2)).unwrap().ticket;
        waiting.queue(GENERATOR, call(3));
        waiting.withdraw(refused);
        assert_eq!(waiting.take(), Some(call(1)));
        assert_eq!(waiting.take(), Some(call(3)));
        // Its encode came already: nothing else goes.
        let taken = waiting.queue(GENERATOR, call(1)).unwrap().ticket;
        waiting.queue(GENERATOR, call(2));
        assert_eq!(waiting.take(), Some(call(1)));
        waiting.withdraw(taken);
        assert_eq!(waiting.take(), Some(call(2)));
    }

    #[test]
    fn encodes_that_stop_following_start_the_queue_again() {
        let mut waiting = waiting();
        for _ in 0..MAX_WAITING {
            assert!(!waiting.queue(GENERATOR, call(1)).unwrap().restarted);
        }
        assert!(waiting.queue(GENERATOR, call(2)).unwrap().restarted);
        assert_eq!(waiting.take(), Some(call(2)));
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn a_feature_that_goes_forgets_its_evaluations() {
        let mut waiting = waiting();
        waiting.queue(GENERATOR, call(1));
        waiting.queue(GENERATOR, call(2));
        waiting.forget();
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn failures_carry_the_fail_flag() {
        assert!(succeeded(SUCCESS));
        assert!(!succeeded(0xBAD0_0000));
        assert!(!succeeded(0xBAD0_0005));
        assert!(succeeded(0));
    }
}
