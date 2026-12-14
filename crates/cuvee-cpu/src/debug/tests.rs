use super::*;

/// Dr7 enabling breakpoint `index` locally with R/W `rw` and LEN `len`.
fn enable(index: usize, rw: u64, len: u64) -> u64 {
    1 << (2 * index) | (rw | len << 2) << (16 + 4 * index)
}

fn registers(addresses: [u64; 4], dr7: u64) -> DebugRegisters {
    DebugRegisters {
        slots: [
            addresses[0],
            addresses[1],
            addresses[2],
            addresses[3],
            0,
            dr7,
        ],
    }
}

fn read(start: u64, len: u64) -> Access {
    Access {
        start,
        len,
        write: false,
    }
}

fn write(start: u64, len: u64) -> Access {
    Access {
        start,
        len,
        write: true,
    }
}

#[test]
fn a_disabled_breakpoint_is_none() {
    let r = registers([0x1000; 4], 0xffff_0000);
    assert_eq!(r.breakpoints().count(), 0);
}

#[test]
fn local_or_global_enable() {
    let local = registers([0x1000, 0, 0, 0], 0b01);
    let global = registers([0x1000, 0, 0, 0], 0b10);
    let expected = Breakpoint {
        index: 0,
        kind: Kind::Execute,
        start: 0x1000,
        len: 1,
    };
    assert_eq!(local.breakpoint(0), Some(expected));
    assert_eq!(global.breakpoint(0), Some(expected));
}

#[test]
fn each_index_reads_its_own_fields() {
    let r = registers(
        [0x10, 0x20, 0x30, 0x40],
        enable(3, 0b01, 0b11) | enable(1, 0b11, 0b01),
    );
    assert_eq!(r.breakpoint(0), None);
    assert_eq!(
        r.breakpoint(1),
        Some(Breakpoint {
            index: 1,
            kind: Kind::ReadWrite,
            start: 0x20,
            len: 2
        })
    );
    assert_eq!(r.breakpoint(2), None);
    assert_eq!(
        r.breakpoint(3),
        Some(Breakpoint {
            index: 3,
            kind: Kind::Write,
            start: 0x40,
            len: 4
        })
    );
    assert_eq!(r.breakpoint(4), None);
}

#[test]
fn lengths_and_alignment() {
    for (len_bits, len) in [(0b00, 1), (0b01, 2), (0b10, 8), (0b11, 4)] {
        let r = registers([0x1007, 0, 0, 0], enable(0, 0b01, len_bits));
        let b = r.breakpoint(0).expect("enabled");
        assert_eq!(b.len, len);
        assert_eq!(b.start, 0x1007 & !(len - 1));
    }
}

#[test]
fn an_instruction_breakpoint_ignores_len() {
    let r = registers([0x1007, 0, 0, 0], enable(0, 0b00, 0b11));
    assert_eq!(
        r.breakpoint(0),
        Some(Breakpoint {
            index: 0,
            kind: Kind::Execute,
            start: 0x1007,
            len: 1
        })
    );
}

#[test]
fn an_io_breakpoint_is_none() {
    let r = registers([0x1000, 0, 0, 0], enable(0, 0b10, 0));
    assert_eq!(r.breakpoint(0), None);
}

#[test]
fn removal_per_kind_and_page() {
    let r = registers(
        [0x1010, 0x1ff8, 0x5000, 0x1020],
        enable(0, 0b00, 0) | enable(1, 0b01, 0b10) | enable(2, 0b11, 0),
    );
    assert_eq!(
        r.removal_on(0x1000),
        Protection::EXECUTE.with(Protection::WRITE)
    );
    assert_eq!(r.removal_on(0x5000), Protection::ALL);
    assert_eq!(r.removal_on(0x2000), Protection::NONE);
    assert_eq!(r.breakpoint(1).map(|b| b.page()), Some(0x1000));
}

#[test]
fn execute_hit_is_the_lowest_index_at_rip() {
    let r = registers(
        [0x1000, 0x1010, 0x1010, 0x1010],
        enable(0, 0, 0) | enable(2, 0, 0) | enable(3, 0, 0),
    );
    assert_eq!(r.execute_hit(0x1010), Some(2));
    assert_eq!(r.execute_hit(0x1000), Some(0));
    assert_eq!(r.execute_hit(0x1001), None);
}

#[test]
fn a_data_breakpoint_is_no_execute_hit() {
    let r = registers([0x1000, 0, 0, 0], enable(0, 0b11, 0));
    assert_eq!(r.execute_hit(0x1000), None);
}

#[test]
fn a_write_breakpoint_takes_only_writes() {
    let r = registers([0x2000, 0, 0, 0], enable(0, 0b01, 0b11));
    assert_eq!(r.data_hits(&[read(0x2000, 4)]), 0);
    assert_eq!(r.data_hits(&[write(0x2003, 1)]), 0b1);
}

#[test]
fn a_read_write_breakpoint_takes_both() {
    let r = registers([0, 0x2000, 0, 0], enable(1, 0b11, 0b11));
    assert_eq!(r.data_hits(&[read(0x2002, 2)]), 0b10);
    assert_eq!(r.data_hits(&[write(0x1ffc, 8)]), 0b10);
}

#[test]
fn a_data_hit_needs_an_overlap() {
    let r = registers([0x2000, 0, 0, 0], enable(0, 0b11, 0b11));
    assert_eq!(r.data_hits(&[write(0x1ffc, 4), read(0x2004, 4)]), 0);
}

#[test]
fn every_hit_breakpoint_is_reported() {
    let r = registers(
        [0x2000, 0x3000, 0x2000, 0x2000],
        enable(0, 0b01, 0) | enable(1, 0b01, 0) | enable(2, 0b00, 0) | enable(3, 0b11, 0),
    );
    assert_eq!(r.data_hits(&[write(0x2000, 1), read(0x3000, 1)]), 0b1001);
}

#[test]
fn dr6_slot() {
    let mut r = DebugRegisters::default();
    r.set_dr6(0xffff_0ff1);
    assert_eq!(r.dr6(), 0xffff_0ff1);
    assert_eq!(r.slots[4], 0xffff_0ff1);
}

#[test]
fn pages_keep_one_of_each_until_full() {
    let mut pages = Pages::default();
    assert!(pages.add(0x1000));
    assert!(pages.add(0x1000));
    assert_eq!(pages.as_slice(), [0x1000]);
    for page in 1..MAX_OPEN_PAGES as u64 {
        assert!(pages.add(0x1000 + page * 0x1000));
    }
    assert!(!pages.add(0x9_9000));
    assert!(pages.add(0x1000));
    assert_eq!(pages.as_slice().len(), MAX_OPEN_PAGES);
}

const RIP: u64 = 0x1010;

fn faulting<'a>(accesses: &'a [Access], rflags: u64) -> Faulting<'a> {
    Faulting {
        rip: RIP,
        rflags,
        accesses,
        pushed_flags: None,
    }
}

fn fetch(address: u64) -> PageFault {
    PageFault {
        address,
        fetch: true,
        armed: true,
    }
}

fn data(address: u64) -> PageFault {
    PageFault {
        address,
        fetch: false,
        armed: true,
    }
}

/// A thread with an instruction breakpoint at `RIP` and a write breakpoint
/// at 0x2000.
fn thread() -> Thread {
    Thread {
        registers: registers(
            [RIP, 0x2000, 0, 0],
            enable(0, 0b00, 0) | enable(1, 0b01, 0b11),
        ),
        ..Thread::default()
    }
}

fn pages(list: &[u64]) -> Pages {
    let mut p = Pages::default();
    for &page in list {
        p.add(page);
    }
    p
}

#[test]
fn a_fault_on_an_unwatched_page_goes_to_wine() {
    let mut t = thread();
    let got = t.on_fault(
        PageFault {
            address: 0x9000,
            fetch: false,
            armed: false,
        },
        &faulting(&[], 0),
    );
    assert_eq!(got, Outcome::only(Action::Pass));
}

#[test]
fn an_instruction_breakpoint_hit_is_reported_before_it_runs() {
    let mut t = thread();
    let got = t.on_fault(fetch(RIP), &faulting(&[], 0));
    assert_eq!(
        got,
        Outcome {
            dr6: Some(0xffff_0ff1),
            ..Outcome::only(Action::Report)
        }
    );
    assert!(!t.is_stepping());
}

#[test]
fn a_miss_on_a_watched_page_steps_one_instruction() {
    let mut t = thread();
    let got = t.on_fault(
        fetch(0x1020),
        &Faulting {
            rip: 0x1020,
            ..faulting(&[], 0)
        },
    );
    assert_eq!(
        got,
        Outcome {
            open: Some(0x1000),
            trap_flag: Some(true),
            ..Outcome::only(Action::Resume)
        }
    );
    assert!(t.is_stepping());
}

#[test]
fn a_fetch_into_a_watched_page_mid_instruction_steps() {
    let mut t = thread();
    let got = t.on_fault(
        fetch(0x1000),
        &Faulting {
            rip: 0xffe,
            ..faulting(&[], 0)
        },
    );
    assert_eq!(got.open, Some(0x1000));
    assert_eq!(got.action, Action::Resume);
}

#[test]
fn the_resume_flag_skips_the_breakpoint_once() {
    let mut t = thread();
    t.on_continue(None, RESUME_FLAG, RIP);
    let got = t.on_fault(fetch(RIP), &faulting(&[], 0));
    assert_eq!(got.action, Action::Resume);
    assert_eq!(got.open, Some(0x1000));
    t.on_trap(1);
    let again = t.on_fault(fetch(RIP), &faulting(&[], 0));
    assert_eq!(again.action, Action::Report);
}

#[test]
fn a_skip_is_spent_by_a_fetch_elsewhere() {
    let mut t = thread();
    t.on_continue(None, RESUME_FLAG, RIP);
    let _ = t.on_fault(
        fetch(0x1020),
        &Faulting {
            rip: 0x1020,
            ..faulting(&[], 0)
        },
    );
    t.on_trap(1);
    assert_eq!(
        t.on_fault(fetch(RIP), &faulting(&[], 0)).action,
        Action::Report
    );
}

#[test]
fn the_resume_flag_without_a_breakpoint_there_skips_nothing() {
    let mut t = thread();
    t.on_continue(None, RESUME_FLAG, 0x1020);
    assert_eq!(
        t.on_fault(fetch(RIP), &faulting(&[], 0)).action,
        Action::Report
    );
}

#[test]
fn continuing_without_the_resume_flag_clears_a_skip() {
    let mut t = thread();
    t.on_continue(None, RESUME_FLAG, RIP);
    t.on_continue(None, 0, RIP);
    assert_eq!(
        t.on_fault(fetch(RIP), &faulting(&[], 0)).action,
        Action::Report
    );
}

#[test]
fn continuing_with_registers_replaces_them() {
    let mut t = thread();
    t.on_continue(Some(DebugRegisters::default()), 0, RIP);
    assert_eq!(t.registers, DebugRegisters::default());
    let mut t = thread();
    t.on_continue(None, 0, RIP);
    assert_eq!(t.registers, thread().registers);
}

#[test]
fn a_data_hit_is_reported_after_the_instruction() {
    let mut t = thread();
    let accesses = [write(0x2000, 4)];
    let got = t.on_fault(data(0x2000), &faulting(&accesses, 0));
    assert_eq!(
        got,
        Outcome {
            open: Some(0x2000),
            trap_flag: Some(true),
            ..Outcome::only(Action::Resume)
        }
    );
    let got = t.on_trap(1);
    assert_eq!(
        got,
        Outcome {
            dr6: Some(0xffff_0ff2),
            close: pages(&[0x2000]),
            trap_flag: Some(false),
            ..Outcome::only(Action::Report)
        }
    );
    assert!(!t.is_stepping());
}

#[test]
fn a_data_miss_resumes_quietly() {
    let mut t = thread();
    let accesses = [read(0x2000, 4)];
    let _ = t.on_fault(data(0x2000), &faulting(&accesses, 0));
    let got = t.on_trap(1);
    assert_eq!(
        got,
        Outcome {
            close: pages(&[0x2000]),
            trap_flag: Some(false),
            ..Outcome::only(Action::Resume)
        }
    );
}

#[test]
fn a_fetch_fault_records_no_data_hit() {
    let mut t = thread();
    let accesses = [write(0x2000, 4)];
    let _ = t.on_fault(
        fetch(0x1020),
        &Faulting {
            rip: 0x1020,
            ..faulting(&accesses, 0)
        },
    );
    assert_eq!(t.on_trap(1).action, Action::Resume);
}

#[test]
fn faults_while_stepping_open_more_pages() {
    let mut t = thread();
    let accesses = [write(0x2000, 4)];
    let _ = t.on_fault(
        fetch(0x1020),
        &Faulting {
            rip: 0x1020,
            ..faulting(&[], 0)
        },
    );
    let got = t.on_fault(
        data(0x2000),
        &Faulting {
            rip: 0x1020,
            ..faulting(&accesses, 0)
        },
    );
    assert_eq!(got.open, Some(0x2000));
    let got = t.on_trap(1);
    assert_eq!(got.close, pages(&[0x1000, 0x2000]));
    assert_eq!(got.dr6, Some(0xffff_0ff2));
}

#[test]
fn a_fetch_at_rip_while_stepping_is_no_hit() {
    let mut t = thread();
    let _ = t.on_fault(data(0x2000), &faulting(&[], 0));
    let got = t.on_fault(fetch(RIP), &faulting(&[], 0));
    assert_eq!(got.action, Action::Resume);
    assert_eq!(got.open, Some(0x1000));
}

#[test]
fn the_programs_own_trap_flag_is_kept_and_reported() {
    let mut t = thread();
    let _ = t.on_fault(
        fetch(0x1020),
        &Faulting {
            rip: 0x1020,
            ..faulting(&[], TRAP_FLAG)
        },
    );
    let got = t.on_trap(1);
    assert_eq!(
        got,
        Outcome {
            dr6: Some(0xffff_4ff0),
            close: pages(&[0x1000]),
            ..Outcome::only(Action::Report)
        }
    );
}

#[test]
fn a_pushed_trap_flag_is_cleared() {
    let mut t = thread();
    let f = Faulting {
        rip: 0x1020,
        pushed_flags: Some(0x6ff8),
        ..faulting(&[], 0)
    };
    let _ = t.on_fault(fetch(0x1020), &f);
    assert_eq!(t.on_trap(1).clear_pushed_trap, Some(0x6ff8));
}

#[test]
fn a_pushed_trap_flag_the_program_set_stays() {
    let mut t = thread();
    let f = Faulting {
        rip: 0x1020,
        pushed_flags: Some(0x6ff8),
        ..faulting(&[], TRAP_FLAG)
    };
    let _ = t.on_fault(fetch(0x1020), &f);
    assert_eq!(t.on_trap(1).clear_pushed_trap, None);
}

#[test]
fn a_trap_outside_a_step_goes_to_wine() {
    let mut t = thread();
    assert_eq!(t.on_trap(1), Outcome::only(Action::Pass));
}

#[test]
fn another_trap_during_a_step_ends_it() {
    let mut t = thread();
    let accesses = [write(0x2000, 4)];
    let _ = t.on_fault(data(0x2000), &faulting(&accesses, 0));
    let got = t.on_trap(3);
    assert_eq!(
        got,
        Outcome {
            close: pages(&[0x2000]),
            trap_flag: Some(false),
            ..Outcome::only(Action::Pass)
        }
    );
    assert!(!t.is_stepping());
    assert_eq!(t.on_trap(1).action, Action::Pass);
}

#[test]
fn an_unwatched_fault_during_a_step_ends_it() {
    let mut t = thread();
    let accesses = [write(0x2000, 4)];
    let _ = t.on_fault(data(0x2000), &faulting(&accesses, 0));
    let got = t.on_fault(
        PageFault {
            address: 0x9000,
            fetch: false,
            armed: false,
        },
        &faulting(&[], 0),
    );
    assert_eq!(
        got,
        Outcome {
            close: pages(&[0x2000]),
            trap_flag: Some(false),
            ..Outcome::only(Action::Pass)
        }
    );
    let _ = t.on_fault(data(0x2000), &faulting(&[read(0x2000, 4)], 0));
    assert_eq!(
        t.on_trap(1).dr6,
        None,
        "the abandoned hit is not reported later"
    );
}

#[test]
fn another_signal_during_a_step_ends_it_keeping_the_programs_trap_flag() {
    let mut t = thread();
    let _ = t.on_fault(
        fetch(0x1020),
        &Faulting {
            rip: 0x1020,
            ..faulting(&[], TRAP_FLAG)
        },
    );
    let got = t.on_other_signal();
    assert_eq!(
        got,
        Outcome {
            close: pages(&[0x1000]),
            ..Outcome::only(Action::Pass)
        }
    );
    assert!(!t.is_stepping());
}

#[test]
fn another_signal_outside_a_step_changes_nothing() {
    let mut t = thread();
    assert_eq!(t.on_other_signal(), Outcome::only(Action::Pass));
}

#[test]
fn too_many_pages_end_the_step() {
    let mut t = thread();
    for page in 0..MAX_OPEN_PAGES as u64 {
        let got = t.on_fault(data(0x10_0000 + page * 0x1000), &faulting(&[], 0));
        assert_eq!(got.action, Action::Resume);
    }
    let got = t.on_fault(data(0x20_0000), &faulting(&[], 0));
    assert_eq!(got.action, Action::Pass);
    assert_eq!(got.close.as_slice().len(), MAX_OPEN_PAGES);
    assert!(!t.is_stepping());
}

#[test]
fn a_thread_holds_something_while_it_has_breakpoints_a_skip_or_a_step() {
    assert!(Thread::default().holds_nothing());
    assert!(!thread().holds_nothing());
    let mut skipping = thread();
    skipping.on_continue(None, RESUME_FLAG, RIP);
    skipping.registers = DebugRegisters::default();
    assert!(!skipping.holds_nothing());
    let mut stepping = Thread::default();
    let _ = stepping.on_fault(data(0x2000), &faulting(&[], 0));
    assert!(!stepping.holds_nothing());
    stepping.on_trap(1);
    assert!(stepping.holds_nothing());
}

#[test]
fn an_instruction_breakpoint_hit_sets_its_own_bit() {
    let mut t = Thread {
        registers: registers([0, 0, RIP, 0], enable(2, 0b00, 0)),
        ..Thread::default()
    };
    let got = t.on_fault(fetch(RIP), &faulting(&[], 0));
    assert_eq!(got.dr6, Some(0xffff_0ff4));
}

#[test]
fn pending_registers_read_back_for_their_thread_only() {
    let mut pending = Pending::new();
    let armed = registers([0x1000, 0, 0, 0], 1);
    assert!(pending.set(7, armed));
    assert_eq!(pending.get(7), Some(armed));
    assert_eq!(pending.get(8), None);
}

#[test]
fn pending_registers_set_again_replace_the_first() {
    let mut pending = Pending::new();
    for thread in 1..PENDING_THREADS as u64 {
        assert!(pending.set(thread, registers([thread, 0, 0, 0], 1)));
    }
    let last = PENDING_THREADS as u64;
    assert!(pending.set(last, registers([1, 0, 0, 0], 1)));
    // A second set takes no new entry, so it fits even with the table full.
    assert!(pending.set(last, registers([2, 0, 0, 0], 1)));
    assert_eq!(pending.get(last), Some(registers([2, 0, 0, 0], 1)));
}

#[test]
fn pending_registers_refuse_a_new_thread_when_full() {
    let mut pending = Pending::new();
    for thread in 1..=PENDING_THREADS as u64 {
        assert!(pending.set(thread, registers([thread, 0, 0, 0], 1)));
    }
    assert!(!pending.set(PENDING_THREADS as u64 + 1, registers([1, 0, 0, 0], 1)));
    assert_eq!(pending.get(PENDING_THREADS as u64 + 1), None);
}

#[test]
fn pending_registers_ignore_thread_id_zero() {
    let mut pending = Pending::default();
    assert!(!pending.set(0, registers([0x1000, 0, 0, 0], 1)));
    // Free entries hold id 0, which must not read as a thread's.
    assert_eq!(pending.get(0), None);
    assert_eq!(pending.take(0), None);
}

#[test]
fn taken_pending_registers_are_gone_and_free_their_entry() {
    let mut pending = Pending::new();
    for thread in 1..=PENDING_THREADS as u64 {
        assert!(pending.set(thread, registers([thread, 0, 0, 0], 1)));
    }
    assert_eq!(pending.take(3), Some(registers([3, 0, 0, 0], 1)));
    assert_eq!(pending.take(3), None);
    assert_eq!(pending.get(3), None);
    assert!(pending.set(99, registers([99, 0, 0, 0], 1)));
    assert_eq!(pending.get(99), Some(registers([99, 0, 0, 0], 1)));
}

#[test]
fn a_fault_on_a_page_the_step_opened_is_passed_and_ends_the_step() {
    let mut t = thread();
    // The instruction's fetch opens its page; its write to the same page
    // then faults although the page is open, so the page itself refuses it.
    let opened = t.on_fault(
        fetch(0x1020),
        &Faulting {
            rip: 0x1020,
            ..faulting(&[], 0)
        },
    );
    assert_eq!(opened.action, Action::Resume);
    let accesses = [write(0x1800, 4)];
    let got = t.on_fault(
        data(0x1800),
        &Faulting {
            rip: 0x1020,
            ..faulting(&accesses, 0)
        },
    );
    assert_eq!(got.action, Action::Pass);
    assert_eq!(got.close.as_slice(), &[0x1000]);
    assert_eq!(got.trap_flag, Some(false));
    assert!(!t.is_stepping());
}
