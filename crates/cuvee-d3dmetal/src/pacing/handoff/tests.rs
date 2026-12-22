use super::*;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// How long the threaded test may go without progress before it fails,
/// rather than spin for ever on a broken queue.
const STALL: Duration = Duration::from_secs(2);

/// The batch of start `start`, with a number and a time of its own.
fn begins(start: u64, generated: u32) -> Batch {
    Batch::Begins {
        number: start + 1000,
        start,
        generated,
        ready: 497_595.883_870_5 + start as f64,
    }
}

#[test]
fn batches_come_out_in_the_order_they_went_in() {
    let h = Handoff::new();
    assert_eq!(h.take(), None);
    assert!(h.push(begins(7, 3)));
    assert!(h.push(Batch::Encoded));
    assert!(h.push(Batch::Drained));
    assert!(h.push(Batch::Refilled));
    assert!(h.push(Batch::CalledOff));
    assert!(h.push(Batch::Ended));
    assert!(h.push(begins(8, 1)));
    assert_eq!(h.take(), Some(begins(7, 3)));
    assert_eq!(h.take(), Some(Batch::Encoded));
    assert_eq!(h.take(), Some(Batch::Drained));
    assert_eq!(h.take(), Some(Batch::Refilled));
    assert_eq!(h.take(), Some(Batch::CalledOff));
    assert_eq!(h.take(), Some(Batch::Ended));
    assert_eq!(h.take(), Some(begins(8, 1)));
    assert_eq!(h.take(), None);
    assert_eq!(h.refused(), 0);
}

#[test]
fn a_full_queue_refuses_and_counts_without_waiting() {
    let h = Handoff::new();
    for frame in 0..SLOTS as u64 {
        assert!(h.push(begins(frame, 2)), "{frame}");
    }
    assert!(!h.push(begins(99, 2)));
    assert!(!h.push(Batch::Ended));
    assert_eq!(h.refused(), 2);
    assert_eq!(h.refused(), 0, "counted once");
    assert_eq!(h.take(), Some(begins(0, 2)));
    assert!(h.push(begins(100, 2)), "room again after a take");
    let rest: Vec<Batch> = std::iter::from_fn(|| h.take()).collect();
    assert_eq!(rest.len(), SLOTS);
    assert_eq!(rest.last(), Some(&begins(100, 2)));
}

#[test]
fn a_batch_that_does_not_fit_a_word_is_refused() {
    let h = Handoff::new();
    assert!(!h.push(begins(1, 255)), "the count of Ended");
    assert!(!h.push(begins(1, 254)), "the count of Encoded");
    assert!(!h.push(begins(1, 253)), "the count of Drained");
    assert!(!h.push(begins(1, 252)), "the count of CalledOff");
    assert!(!h.push(begins(1, 251)), "the count of Refilled");
    assert!(!h.push(begins(1 << 56, 3)), "a start past 56 bits");
    assert!(h.push(begins((1 << 56) - 1, 250)), "the largest that fit");
    assert_eq!(h.refused(), 6);
    assert_eq!(h.take(), Some(begins((1 << 56) - 1, 250)));
}

#[test]
fn the_queue_goes_round_many_times() {
    let h = Handoff::new();
    for frame in 0..10 * SLOTS as u64 {
        assert!(h.push(begins(frame, (frame % 4) as u32)));
        assert!(h.push(Batch::Ended));
        assert_eq!(h.take(), Some(begins(frame, (frame % 4) as u32)));
        assert_eq!(h.take(), Some(Batch::Ended));
    }
    assert_eq!(h.take(), None);
}

#[test]
fn threads_pushing_at_once_lose_nothing_and_keep_their_own_order() {
    // Four threads push 5000 batches each while one takes: every batch a
    // push accepted comes out once, each thread's in its order.
    const THREADS: u64 = 4;
    const EACH: u64 = 5000;
    let h = Arc::new(Handoff::new());
    let pushers: Vec<_> = (0..THREADS)
        .map(|t| {
            let h = Arc::clone(&h);
            thread::spawn(move || {
                let mut accepted = 0;
                for k in 0..EACH {
                    let since = Instant::now();
                    while !h.push(begins(t * EACH + k, t as u32)) {
                        if since.elapsed() > STALL {
                            return accepted;
                        }
                        thread::yield_now();
                    }
                    accepted += 1;
                }
                accepted
            })
        })
        .collect();
    let mut next = vec![0u64; THREADS as usize];
    let mut seen = 0;
    let mut since = Instant::now();
    while seen < THREADS * EACH {
        assert!(since.elapsed() < STALL, "stalled after {seen}");
        match h.take() {
            Some(
                batch @ Batch::Begins {
                    start, generated, ..
                },
            ) => {
                let t = u64::from(generated);
                assert_eq!(start, t * EACH + next[t as usize]);
                // Its own number and time, not those of a batch pushed since.
                assert_eq!(batch, begins(start, generated));
                next[t as usize] += 1;
                seen += 1;
                since = Instant::now();
            }
            Some(other) => panic!("nothing pushed {other:?}"),
            None => thread::yield_now(),
        }
    }
    let accepted: u64 = pushers.into_iter().map(|p| p.join().unwrap()).sum();
    assert_eq!(accepted, THREADS * EACH);
    assert_eq!(h.take(), None);
}

#[test]
fn the_first_evaluation_of_a_real_frame_begins_its_batch() {
    assert_eq!(batch_of(Some(3), Some(1)), Some(3));
    assert_eq!(batch_of(Some(2), Some(1)), Some(2));
    assert_eq!(batch_of(Some(1), Some(1)), Some(1));
}

#[test]
fn later_evaluations_of_a_real_frame_begin_none() {
    assert_eq!(batch_of(Some(3), Some(2)), None);
    assert_eq!(batch_of(Some(3), Some(3)), None);
}

#[test]
fn a_game_that_sets_neither_runs_two_x() {
    assert_eq!(batch_of(None, None), Some(1));
    assert_eq!(batch_of(None, Some(1)), Some(1));
    assert_eq!(batch_of(Some(2), None), Some(2));
}

#[test]
fn a_count_of_zero_begins_none() {
    assert_eq!(batch_of(Some(0), Some(1)), None);
}

#[test]
fn later_evaluations_up_to_the_count_continue_the_batch() {
    assert!(continues(Some(3), Some(2)));
    assert!(continues(Some(3), Some(3)));
    assert!(continues(Some(2), Some(2)));
}

#[test]
fn a_first_evaluation_or_one_past_the_count_continues_none() {
    assert!(!continues(Some(3), Some(1)));
    assert!(!continues(Some(3), Some(4)));
    assert!(!continues(Some(1), Some(2)));
    assert!(!continues(None, Some(2)));
    assert!(!continues(Some(3), None));
}
