use super::*;
use crate::mfg::format::RGBA16_FLOAT;

const QHD: Shape = Shape {
    width: 2560,
    height: 1440,
    format: BGRA8_UNORM,
};

fn need(frames_per_batch: u32) -> Need {
    Need {
        frames_per_batch,
        present_interval: 0,
        frame_latency: 3,
    }
}

fn vsync(frames_per_batch: u32, frame_latency: u32) -> Need {
    Need {
        frames_per_batch,
        present_interval: 1,
        frame_latency,
    }
}

/// A ring fitted to `frames_per_batch` at 1440p at time 0.
fn built(frames_per_batch: u32) -> Ring {
    let mut r = Ring::default();
    assert!(r.is_empty());
    assert_eq!(
        r.fit(QHD, need(frames_per_batch), 0.0),
        Ok(Change::Rebuilt {
            slots: need(frames_per_batch).slots() + need(frames_per_batch).extra()
        })
    );
    r
}

#[test]
fn a_batch_takes_its_frames_plus_one_slot_and_never_fewer_than_two() {
    assert_eq!(need(0).slots(), FEWEST_SLOTS);
    assert_eq!(need(1).slots(), 2);
    assert_eq!(need(2).slots(), 3);
    assert_eq!(need(4).slots(), 5);
    assert_eq!(need(8).slots(), MOST_SLOTS);
}

#[test]
fn a_batch_that_can_be_refilled_gets_a_slot_for_the_extra_frame() {
    for (frames, slots) in [(0, 2), (1, 2), (2, 3), (3, 5), (4, 6), (7, 9)] {
        let mut r = Ring::default();
        assert_eq!(
            r.fit(QHD, need(frames), 0.0),
            Ok(Change::Rebuilt { slots }),
            "{frames} frames a batch"
        );
    }
}

#[test]
fn the_extra_frames_slot_is_left_out_where_the_limits_have_no_room() {
    // 8x takes the most slots by itself.
    let mut r = Ring::default();
    assert_eq!(r.fit(QHD, need(8), 0.0), Ok(Change::Rebuilt { slots: 9 }));
    // Five slots of a 5K HDR screen fit the memory limit, six do not.
    let wide = Shape {
        width: 5120,
        height: 2880,
        format: RGBA16_FLOAT,
    };
    assert!(wide.slot_bytes() * 5 <= MOST_RING_BYTES);
    assert!(wide.slot_bytes() * 6 > MOST_RING_BYTES);
    let mut r = Ring::default();
    assert_eq!(r.fit(wide, need(4), 0.0), Ok(Change::Rebuilt { slots: 5 }));
}

#[test]
fn vsync_adds_the_latencys_queued_presents_within_the_most() {
    assert_eq!(vsync(2, 3).slots(), 4);
    assert_eq!(vsync(4, 1).slots(), 5, "the batch still sets the floor");
    assert_eq!(
        vsync(1, 16).slots(),
        MOST_SLOTS,
        "the queue is held to the most"
    );
    // Without vsync the latency counts for nothing.
    assert_eq!(need(2).slots(), 3);
}

#[test]
fn a_need_past_the_most_slots_is_refused() {
    let mut r = Ring::default();
    assert_eq!(
        r.fit(QHD, need(9), 0.0).map_err(|e| e.why),
        Err(Why::TooMany { slots: 10 })
    );
    assert!(r.is_empty(), "nothing is allocated");
    assert_eq!(
        r.fit(QHD, need(u32::MAX), 0.0).map_err(|e| e.why),
        Err(Why::TooMany {
            slots: u32::MAX as usize + 1
        })
    );
}

#[test]
fn eight_x_at_4k_hdr_fits_the_memory_limit_and_a_larger_screen_does_not() {
    let uhd_hdr = Shape {
        width: 3840,
        height: 2160,
        format: RGBA16_FLOAT,
    };
    let mut r = Ring::default();
    assert_eq!(
        r.fit(uhd_hdr, need(8), 0.0),
        Ok(Change::Rebuilt { slots: 9 })
    );
    assert_eq!(uhd_hdr.slot_bytes() * 9, MOST_RING_BYTES);
    // About 600 MB, as the docs say.
    assert!((590_000_000..600_000_000).contains(&MOST_RING_BYTES));
    let wider = Shape {
        width: 5120,
        height: 2880,
        format: RGBA16_FLOAT,
    };
    let bytes = wider.slot_bytes() * 9;
    assert_eq!(
        r.fit(wider, need(8), 1.0).map_err(|e| e.why),
        Err(Why::TooLarge { slots: 9, bytes })
    );
    assert_eq!(r.shape(), Some(uhd_hdr), "the ring is kept for its frames");
    // At 2x the same screen fits.
    assert_eq!(r.fit(wider, need(2), 2.0), Ok(Change::Rebuilt { slots: 3 }));
}

#[test]
fn pixel_sizes_follow_the_format_and_an_unknown_one_counts_as_the_widest() {
    for format in [
        BGRA8_UNORM,
        BGRA8_UNORM_SRGB,
        RGB10A2_UNORM,
        BGR10A2_UNORM,
        BGR10_XR,
        BGR10_XR_SRGB,
    ] {
        assert_eq!(pixel_bytes(format), 4, "{format}");
    }
    for format in [RGBA16_FLOAT, BGRA10_XR, BGRA10_XR_SRGB, 0, 999] {
        assert_eq!(pixel_bytes(format), 8, "{format}");
    }
    assert_eq!(QHD.slot_bytes(), 2560 * 1440 * 4);
}

#[test]
fn the_same_need_and_shape_change_nothing() {
    let mut r = built(3);
    assert!(!r.is_empty());
    assert_eq!(r.fit(QHD, need(3), 1.0), Ok(Change::Same));
    assert_eq!(r.len(), 5);
    assert_eq!(r.generation(), 1);
}

#[test]
fn a_new_size_or_format_rebuilds_every_slot() {
    let mut r = built(3);
    let used = r.take();
    let bigger = Shape { width: 3840, ..QHD };
    assert_eq!(
        r.fit(bigger, need(3), 1.0),
        Ok(Change::Rebuilt { slots: 5 })
    );
    assert_eq!(r.generation(), 2);
    assert_eq!(r.in_use(), 0, "the new slots are free");
    let hdr = Shape {
        format: RGBA16_FLOAT,
        ..bigger
    };
    assert_eq!(r.fit(hdr, need(3), 2.0), Ok(Change::Rebuilt { slots: 5 }));
    assert_eq!(r.generation(), 3);
    // A use of an old generation changes nothing in the new ring.
    let Some(used) = used else {
        panic!("a slot was free");
    };
    let fresh = r.take();
    assert!(!r.presented(used));
    r.free(used);
    assert_eq!(r.in_use(), 1, "the new ring's slot stays in use");
    assert_eq!(fresh.map(|u| u.slot), Some(0));
}

#[test]
fn a_larger_need_grows_the_ring_at_once_keeping_its_slots() {
    let mut r = built(1);
    let Some(held) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(
        r.fit(QHD, need(3), 0.1),
        Ok(Change::Grown { from: 2, to: 5 })
    );
    assert_eq!(r.generation(), 1, "the kept slots are the same ones");
    assert_eq!(r.state(held.slot), Some(State::Rendering));
    assert!(r.presented(held));
}

#[test]
fn a_smaller_need_shrinks_the_ring_after_it_has_held() {
    let mut r = built(4);
    assert_eq!(r.fit(QHD, need(1), 10.0), Ok(Change::Same));
    assert_eq!(
        r.fit(QHD, need(1), 10.0 + SHRINK_HOLD - 0.01),
        Ok(Change::Same)
    );
    assert_eq!(r.len(), 6, "not before the hold");
    assert_eq!(
        r.fit(QHD, need(1), 10.0 + SHRINK_HOLD),
        Ok(Change::Shrunk { from: 6, to: 2 })
    );
    assert_eq!(r.len(), 2);
    assert_eq!(r.generation(), 1, "the kept slots are the same ones");
}

#[test]
fn a_shrink_goes_to_the_largest_need_seen_during_the_hold() {
    let mut r = built(4);
    r.fit(QHD, need(1), 0.0).ok();
    r.fit(QHD, need(2), 1.0).ok();
    r.fit(QHD, need(1), 2.0).ok();
    assert_eq!(
        r.fit(QHD, need(1), SHRINK_HOLD),
        Ok(Change::Shrunk { from: 6, to: 3 })
    );
}

#[test]
fn a_need_back_at_the_rings_size_restarts_the_hold() {
    let mut r = built(4);
    r.fit(QHD, need(1), 0.0).ok();
    assert_eq!(r.fit(QHD, need(4), 4.0), Ok(Change::Same));
    assert_eq!(r.fit(QHD, need(1), 4.5), Ok(Change::Same));
    assert_eq!(
        r.fit(QHD, need(1), SHRINK_HOLD + 1.0),
        Ok(Change::Same),
        "held 4.5 s only since"
    );
    assert_eq!(
        r.fit(QHD, need(1), 4.5 + SHRINK_HOLD),
        Ok(Change::Shrunk { from: 6, to: 2 })
    );
}

#[test]
fn a_larger_need_during_the_hold_grows_and_restarts_it() {
    let mut r = built(2);
    r.fit(QHD, need(1), 0.0).ok();
    assert_eq!(
        r.fit(QHD, need(4), 1.0),
        Ok(Change::Grown { from: 3, to: 6 })
    );
    assert_eq!(r.fit(QHD, need(1), 2.0), Ok(Change::Same));
    assert_eq!(r.fit(QHD, need(1), SHRINK_HOLD + 1.0), Ok(Change::Same));
    assert_eq!(
        r.fit(QHD, need(1), SHRINK_HOLD + 2.0),
        Ok(Change::Shrunk { from: 6, to: 2 })
    );
}

#[test]
fn dynamic_counts_that_keep_returning_to_the_top_never_shrink_the_ring() {
    let pattern = [4, 4, 3, 4, 2, 4, 4, 4, 3, 3, 4, 2];
    let mut r = built(4);
    let mut changes = 0;
    for batch in 0..2000 {
        let t = batch as f64 / 36.0;
        if r.fit(QHD, need(pattern[batch % pattern.len()]), t) != Ok(Change::Same) {
            changes += 1;
        }
    }
    assert_eq!(changes, 0);
    assert_eq!(r.len(), 6);
}

#[test]
fn the_ring_shrinks_only_once_its_last_slots_hold_no_frame() {
    let mut r = built(4);
    let uses: Vec<Use> = (0..5).filter_map(|_| r.take()).collect();
    assert_eq!(uses.len(), 5);
    r.free(uses[0]);
    r.free(uses[1]);
    r.free(uses[2]);
    r.fit(QHD, need(1), 0.0).ok();
    // Slot 4 is still being rendered, slot 3 waits for its copy-out.
    assert!(r.presented(uses[3]));
    assert_eq!(r.fit(QHD, need(1), SHRINK_HOLD), Ok(Change::Same));
    r.free(uses[4]);
    assert_eq!(r.fit(QHD, need(1), SHRINK_HOLD + 1.0), Ok(Change::Same));
    r.free(uses[3]);
    assert_eq!(
        r.fit(QHD, need(1), SHRINK_HOLD + 2.0),
        Ok(Change::Shrunk { from: 6, to: 2 })
    );
}

#[test]
fn a_frame_in_a_kept_slot_does_not_hold_the_shrink_back() {
    let mut r = built(4);
    let Some(first) = r.take() else {
        panic!("a slot was free");
    };
    r.fit(QHD, need(1), 0.0).ok();
    assert_eq!(
        r.fit(QHD, need(1), SHRINK_HOLD),
        Ok(Change::Shrunk { from: 6, to: 2 })
    );
    assert!(r.presented(first), "slot 0 kept its frame");
}

#[test]
fn slots_go_out_lowest_first_and_a_full_ring_hands_out_none() {
    let mut r = built(1);
    let a = r.take();
    let b = r.take();
    assert_eq!(a.map(|u| u.slot), Some(0));
    assert_eq!(b.map(|u| u.slot), Some(1));
    assert_eq!(r.take(), None);
    assert_eq!(r.in_use(), 2);
    if let Some(a) = a {
        r.free(a);
    }
    assert_eq!(r.take().map(|u| (u.slot, u.number)), Some((0, 1)));
}

#[test]
fn each_use_of_a_slot_moves_its_event_values_on_by_two() {
    let mut r = built(0);
    let Some(first) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(
        (first.render_after(), first.rendered(), first.copied()),
        (0, 1, 2)
    );
    r.free(first);
    let Some(second) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(second.slot, first.slot);
    assert_eq!(
        (second.render_after(), second.rendered(), second.copied()),
        (2, 3, 4)
    );
    assert_eq!(
        second.render_after(),
        first.copied(),
        "each use starts where the last copy-out ends"
    );
}

#[test]
fn a_slot_goes_rendering_waiting_free() {
    let mut r = built(1);
    let Some(used) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(r.state(used.slot), Some(State::Rendering));
    assert!(r.presented(used));
    assert_eq!(r.state(used.slot), Some(State::Waiting));
    assert!(
        !r.presented(used),
        "a second present of the same drawable is refused"
    );
    r.free(used);
    assert_eq!(r.state(used.slot), Some(State::Free));
    assert_eq!(r.state(9), None);
}

#[test]
fn an_old_use_of_a_slot_reused_since_frees_nothing() {
    let mut r = built(0);
    let Some(old) = r.take() else {
        panic!("a slot was free");
    };
    r.free(old);
    let Some(new) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(new.slot, old.slot);
    r.free(old);
    assert_eq!(
        r.state(new.slot),
        Some(State::Rendering),
        "the newer use keeps the slot"
    );
    assert!(!r.presented(old));
    assert!(r.presented(new));
}

#[test]
fn a_use_given_back_unused_leaves_the_next_to_start_where_the_last_copy_out_ends() {
    let mut r = built(0);
    let Some(first) = r.take() else {
        panic!("a slot was free");
    };
    r.free(first);
    let Some(unused) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(unused.slot, first.slot);
    assert!(r.give_back(unused));
    assert_eq!(r.state(unused.slot), Some(State::Free));
    let Some(next) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(next.slot, first.slot);
    assert_eq!(
        next.render_after(),
        first.copied(),
        "the next use waits for what the committed copy-out signals"
    );
    assert_eq!(next, unused, "the given-back use is handed out again");
}

#[test]
fn only_the_latest_use_still_rendering_is_given_back() {
    let mut r = built(0);
    let Some(old) = r.take() else {
        panic!("a slot was free");
    };
    r.free(old);
    let Some(presented) = r.take() else {
        panic!("a slot was free");
    };
    assert!(!r.give_back(old), "a use reused since is not taken back");
    assert!(r.presented(presented));
    assert!(
        !r.give_back(presented),
        "a presented frame awaits its copy-out"
    );
    assert_eq!(r.state(presented.slot), Some(State::Waiting));
    r.free(presented);
    assert_eq!(
        r.take().map(|u| u.render_after()),
        Some(presented.copied()),
        "the refused give-backs changed nothing"
    );
}

#[test]
fn a_use_of_a_ring_rebuilt_since_is_not_given_back() {
    let mut r = built(1);
    let Some(old) = r.take() else {
        panic!("a slot was free");
    };
    let wide = Shape { width: 3840, ..QHD };
    assert!(matches!(
        r.fit(wide, need(1), 0.0),
        Ok(Change::Rebuilt { .. })
    ));
    let Some(new) = r.take() else {
        panic!("a slot was free");
    };
    assert_eq!(new.slot, old.slot);
    assert!(!r.give_back(old));
    assert_eq!(r.state(new.slot), Some(State::Rendering));
}

#[test]
fn a_ready_slot_is_taken_over_an_earlier_busy_one() {
    let mut r = built(1);
    let (Some(a), Some(b)) = (r.take(), r.take()) else {
        panic!("two slots were free");
    };
    r.free(a);
    r.free(b);
    // Slot 0's copy-out still runs on the GPU; slot 1's is done.
    let ready = |u: Use| u.slot == 1;
    let Some(taken) = r.take_where(ready) else {
        panic!("slot 1 was ready");
    };
    assert_eq!((taken.slot, taken.render_after()), (1, b.copied()));
    assert_eq!(r.state(0), Some(State::Free), "the busy slot is left free");
    assert_eq!(
        r.take_where(ready),
        None,
        "no other free slot is ready, and none is taken"
    );
    assert_eq!(r.in_use(), 1);
    assert_eq!(
        r.take().map(|u| (u.slot, u.render_after())),
        Some((0, a.copied())),
        "a slot passed over keeps its next use"
    );
}

#[test]
fn a_frame_of_another_size_or_format_is_stale() {
    assert!(!stale(QHD, QHD));
    assert!(stale(QHD, Shape { width: 1920, ..QHD }));
    assert!(stale(
        QHD,
        Shape {
            height: 1080,
            ..QHD
        }
    ));
    assert!(stale(
        QHD,
        Shape {
            format: RGBA16_FLOAT,
            ..QHD
        }
    ));
}

#[test]
fn a_full_ring_waits_up_to_core_animations_limit_with_vsync_else_one_refresh() {
    assert_eq!(full_wait(true, Some(1.0 / 144.0)), SYNCED_WAIT);
    assert_eq!(full_wait(true, None), SYNCED_WAIT);
    assert_eq!(full_wait(false, Some(1.0 / 144.0)), 1.0 / 144.0);
    assert_eq!(full_wait(false, None), crate::pacing::UNKNOWN_REFRESH);
}

#[test]
fn a_refusal_is_news_once_until_the_ring_fits_again() {
    let wider = Shape {
        width: 5120,
        height: 2880,
        format: RGBA16_FLOAT,
    };
    let mut r = built(1);
    let news = |r: &mut Ring, shape, frames, t| r.fit(shape, need(frames), t).err().map(|e| e.news);
    assert_eq!(news(&mut r, wider, 8, 1.0), Some(true));
    for frame in 0..100 {
        assert_eq!(
            news(&mut r, wider, 8, 1.0 + f64::from(frame) / 144.0),
            Some(false),
            "frame {frame}"
        );
    }
    // Another need or shape refused is news again.
    assert_eq!(news(&mut r, wider, 7, 2.0), Some(true));
    assert_eq!(news(&mut r, QHD, 9, 2.1), Some(true));
    assert_eq!(news(&mut r, QHD, 9, 2.2), Some(false));
    // Once the ring fits, the same refusal is news again.
    assert!(r.fit(QHD, need(1), 3.0).is_ok());
    assert_eq!(news(&mut r, QHD, 9, 3.1), Some(true));
}

#[test]
fn steady_frames_at_a_smaller_need_shrink_the_ring_within_the_hold_and_a_batch() {
    // 4x, then steady 2x at a 72 base: each batch's two frames take the
    // lowest slots, and the frame shown last waits into the next batch.
    let batch = 1.0 / 72.0;
    let mut r = built(4);
    let mut waiting: Vec<Use> = Vec::new();
    let mut shrunk = None;
    for b in 0..1000 {
        let t = f64::from(b) * batch;
        if let Ok(Change::Shrunk { to, .. }) = r.fit(QHD, need(2), t) {
            shrunk = Some((t, to));
            break;
        }
        let frames: Vec<Use> = (0..2).filter_map(|_| r.take()).collect();
        assert_eq!(frames.len(), 2, "batch {b}");
        for f in waiting.drain(..) {
            r.free(f);
        }
        for &f in &frames {
            assert!(r.presented(f));
        }
        r.free(frames[0]);
        waiting.push(frames[1]);
    }
    let Some((t, to)) = shrunk else {
        panic!("steady 2x never shrank a 4x ring");
    };
    assert_eq!(to, need(2).slots());
    assert!(t <= SHRINK_HOLD + batch, "shrank at {t} s");
}
