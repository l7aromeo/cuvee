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
#[derive(Debug, Default)]
pub struct Waiting {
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
            calls: VecDeque::new(),
            next: 0,
        }
    }

    /// Queues an evaluation's values for its encode. Only frame
    /// generation's evaluations carry a count, and only they lead to an
    /// interpolator encode; any other is not queued.
    pub fn queue(&mut self, call: Call) -> Option<Queued> {
        call.count?;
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

    /// Forgets every waiting evaluation: the feature goes.
    pub fn forget(&mut self) {
        self.calls.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut waiting = Waiting::new();
        for index in 1..=3 {
            assert!(!waiting.queue(call(index)).unwrap().restarted);
        }
        assert_eq!(waiting.take(), Some(call(1)));
        waiting.queue(call(1));
        assert_eq!(waiting.take(), Some(call(2)));
        assert_eq!(waiting.take(), Some(call(3)));
        assert_eq!(waiting.take(), Some(call(1)));
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn an_evaluation_without_a_count_is_not_frame_generation() {
        let mut waiting = Waiting::new();
        let other = Call {
            count: None,
            ..call(1)
        };
        assert_eq!(waiting.queue(other), None);
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn a_refused_evaluation_is_taken_back() {
        let mut waiting = Waiting::new();
        waiting.queue(call(1));
        let refused = waiting.queue(call(2)).unwrap().ticket;
        waiting.queue(call(3));
        waiting.withdraw(refused);
        assert_eq!(waiting.take(), Some(call(1)));
        assert_eq!(waiting.take(), Some(call(3)));
        // Its encode came already: nothing else goes.
        let taken = waiting.queue(call(1)).unwrap().ticket;
        waiting.queue(call(2));
        assert_eq!(waiting.take(), Some(call(1)));
        waiting.withdraw(taken);
        assert_eq!(waiting.take(), Some(call(2)));
    }

    #[test]
    fn encodes_that_stop_following_start_the_queue_again() {
        let mut waiting = Waiting::new();
        for _ in 0..MAX_WAITING {
            assert!(!waiting.queue(call(1)).unwrap().restarted);
        }
        assert!(waiting.queue(call(2)).unwrap().restarted);
        assert_eq!(waiting.take(), Some(call(2)));
        assert_eq!(waiting.take(), None);
    }

    #[test]
    fn a_feature_that_goes_forgets_its_evaluations() {
        let mut waiting = Waiting::new();
        waiting.queue(call(1));
        waiting.queue(call(2));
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
