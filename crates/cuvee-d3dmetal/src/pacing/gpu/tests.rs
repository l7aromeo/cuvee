use super::*;

/// Commits `count` buffers, returning their sequences.
fn commit(commits: &Commits, count: usize) -> Vec<u64> {
    (0..count).map(|_| commits.take()).collect()
}

#[test]
fn a_commit_is_pending_until_it_completes() {
    let commits = Commits::new();
    let sequence = commits.take();
    assert_eq!(commits.buffer(sequence), Buffer::Pending);
    commits.completed(sequence, 1.0, 1.5);
    assert_eq!(
        commits.buffer(sequence),
        Buffer::Done {
            start: 1.0,
            end: 1.5
        }
    );
}

#[test]
fn sequences_follow_the_commits() {
    let commits = Commits::new();
    assert_eq!(commit(&commits, 3), vec![0, 1, 2]);
    assert_eq!(commits.next(), 3);
}

#[test]
fn a_slot_taken_by_a_later_commit_is_gone() {
    let commits = Commits::new();
    let first = commits.take();
    commit(&commits, SLOTS);
    assert_eq!(commits.buffer(first), Buffer::Gone);
}

#[test]
fn a_completion_after_its_slot_was_taken_is_dropped() {
    let commits = Commits::new();
    let first = commits.take();
    let later = commit(&commits, SLOTS);
    commits.completed(first, 1.0, 2.0);
    let Some(&reuser) = later.last() else {
        panic!("no commits");
    };
    assert_eq!(reuser % SLOTS as u64, first % SLOTS as u64);
    assert_eq!(commits.buffer(reuser), Buffer::Pending);
}

#[test]
fn a_frame_ends_at_the_latest_end_of_its_buffers_and_counts_overlaps_once() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let s = commit(&commits, 3);
    frames.presented(7, commits.next());
    // Two queues: 1.0-1.4 and 1.2-1.5 overlap, 1.6-1.65 runs alone.
    commits.completed(s[0], 1.0, 1.4);
    commits.completed(s[1], 1.2, 1.5);
    commits.completed(s[2], 1.6, 1.65);
    frames.finish(&commits);
    let Some(gpu) = frames.gpu(7) else {
        panic!("frame 7 not finished");
    };
    assert_eq!(gpu.start, 1.0);
    assert_eq!(gpu.end, 1.65);
    assert!((gpu.active - 0.55).abs() < 1e-9, "{}", gpu.active);
    assert_eq!(gpu.frame_time, None);
}

#[test]
fn a_buffer_that_ends_earlier_than_one_before_it_keeps_the_later_end() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let s = commit(&commits, 2);
    frames.presented(1, commits.next());
    commits.completed(s[0], 1.0, 2.0);
    commits.completed(s[1], 1.1, 1.2);
    frames.finish(&commits);
    let gpu = frames.gpu(1);
    assert_eq!(gpu.map(|g| (g.end, g.active)), Some((2.0, 1.0)));
}

#[test]
fn a_frame_owns_the_buffers_since_the_last_real_present() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let a = commit(&commits, 1);
    frames.presented(1, commits.next());
    let b = commit(&commits, 2);
    frames.presented(2, commits.next());
    commits.completed(a[0], 1.0, 1.01);
    commits.completed(b[0], 1.02, 1.03);
    commits.completed(b[1], 1.04, 1.05);
    frames.finish(&commits);
    assert_eq!(frames.gpu(2).map(|g| g.start), Some(1.02));
    let Some(time) = frames.gpu(2).and_then(|g| g.frame_time) else {
        panic!("no frame time");
    };
    assert!((time - 0.04).abs() < 1e-9, "{time}");
}

#[test]
fn a_frame_waits_for_its_last_buffer() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let s = commit(&commits, 2);
    frames.presented(1, commits.next());
    commits.completed(s[0], 1.0, 1.1);
    frames.finish(&commits);
    assert_eq!(frames.gpu(1), None);
    assert!(frames.waiting(1));
    commits.completed(s[1], 1.1, 1.2);
    frames.finish(&commits);
    assert_eq!(frames.gpu(1).map(|g| g.end), Some(1.2));
    assert!(!frames.waiting(1));
}

#[test]
fn a_frame_never_presented_does_not_wait() {
    let frames = Frames::default();
    assert!(!frames.waiting(3));
}

#[test]
fn a_frame_with_a_buffer_gone_does_not_wait() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let _ = commit(&commits, 1);
    frames.presented(1, commits.next());
    commit(&commits, SLOTS);
    frames.finish(&commits);
    assert!(!frames.waiting(1));
}

#[test]
fn a_later_frame_waits_for_an_earlier_one() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let a = commit(&commits, 1);
    frames.presented(1, commits.next());
    let b = commit(&commits, 1);
    frames.presented(2, commits.next());
    commits.completed(b[0], 2.0, 2.1);
    frames.finish(&commits);
    assert_eq!(frames.gpu(2), None);
    commits.completed(a[0], 1.0, 1.1);
    frames.finish(&commits);
    let Some(time) = frames.gpu(2).and_then(|g| g.frame_time) else {
        panic!("no frame time");
    };
    assert!((time - 1.0).abs() < 1e-9, "{time}");
}

#[test]
fn a_frame_with_no_buffers_has_no_gpu_times_and_breaks_the_frame_time() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let a = commit(&commits, 1);
    frames.presented(1, commits.next());
    frames.presented(2, commits.next());
    let c = commit(&commits, 1);
    frames.presented(3, commits.next());
    commits.completed(a[0], 1.0, 1.1);
    commits.completed(c[0], 1.2, 1.3);
    frames.finish(&commits);
    assert_eq!(frames.gpu(2), None);
    assert_eq!(frames.gpu(3).map(|g| g.frame_time), Some(None));
}

#[test]
fn a_frame_after_an_unknown_one_times_from_the_next_known() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    frames.presented(1, commits.next());
    let b = commit(&commits, 1);
    frames.presented(2, commits.next());
    commits.completed(b[0], 1.0, 1.1);
    frames.finish(&commits);
    let c = commit(&commits, 1);
    frames.presented(3, commits.next());
    commits.completed(c[0], 1.2, 1.3);
    frames.finish(&commits);
    let Some(time) = frames.gpu(3).and_then(|g| g.frame_time) else {
        panic!("no frame time");
    };
    assert!((time - 0.2).abs() < 1e-9, "{time}");
}

#[test]
fn a_frame_with_a_buffer_gone_from_the_ring_has_no_gpu_times() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let _ = commit(&commits, 1);
    frames.presented(1, commits.next());
    commit(&commits, SLOTS);
    frames.finish(&commits);
    assert_eq!(frames.gpu(1), None);
}

#[test]
fn old_frames_are_let_go() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    for frame in 0..MOST_FRAMES as u64 + 1 {
        let s = commits.take();
        commits.completed(s, frame as f64, frame as f64 + 0.5);
        frames.presented(frame, commits.next());
    }
    frames.finish(&commits);
    assert_eq!(frames.gpu(0), None);
    assert!(frames.gpu(1).is_some());
}

#[test]
fn commits_are_timed_only_while_the_game_uses_reflex() {
    assert!(!timed(false, false));
    assert!(timed(true, false));
    assert!(timed(false, true));
}

#[test]
fn a_switch_leaves_the_frame_across_it_and_the_next_without_gpu_times() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    let a = commit(&commits, 1);
    frames.presented(1, commits.next());
    frames.switched();
    let mut taken = vec![a[0]];
    for frame in 2..=5 {
        taken.extend(commit(&commits, 1));
        frames.presented(frame, commits.next());
    }
    for (n, &sequence) in taken.iter().enumerate() {
        let start = 1.0 + 0.2 * n as f64;
        commits.completed(sequence, start, start + 0.1);
    }
    frames.finish(&commits);
    assert!(frames.gpu(1).is_some());
    assert_eq!(frames.gpu(2), None);
    assert_eq!(frames.gpu(3), None);
    assert!(!frames.waiting(3));
    // No frame time across the switch; the one after has it again.
    assert_eq!(frames.gpu(4).map(|g| g.frame_time), Some(None));
    let time = frames.gpu(5).and_then(|g| g.frame_time);
    assert!(time.is_some_and(|t| (t - 0.2).abs() < 1e-9), "{time:?}");
}

#[test]
fn a_second_switch_starts_its_frames_again() {
    let commits = Commits::new();
    let mut frames = Frames::default();
    frames.switched();
    let a = commit(&commits, 1);
    frames.presented(1, commits.next());
    frames.switched();
    let mut taken = vec![a[0]];
    for frame in 2..=3 {
        taken.extend(commit(&commits, 1));
        frames.presented(frame, commits.next());
    }
    for (n, &sequence) in taken.iter().enumerate() {
        commits.completed(sequence, 1.0 + n as f64, 1.1 + n as f64);
    }
    frames.finish(&commits);
    assert_eq!(frames.gpu(2), None);
    assert_eq!(frames.gpu(3), None);
}
