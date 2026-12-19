//! The layer's trace: what it decided, as lines of text, for finding out
//! why a game behaves as it does. The shim writes it only when
//! `CUVEE_NGX_TRACE` names a file, and appends what [`Trace`] gives it.
//!
//! Decisions, not frames: a line when the mode changes, a generator is
//! made, replaced, retired or destroyed, inputs are refused, or the layer
//! drains, and a count summary every [`SUMMARY_EVERY`] and at the end. An
//! hour at 144 frames a second stays a few hundred lines. Nothing in it
//! names a path or a program.

use std::fmt::Write;
use std::time::Duration;

use crate::layer::{Answer, Drained, Failure};
use crate::ngx::EXPORTS;

/// How often the counts are written while frames come.
pub const SUMMARY_EVERY: Duration = Duration::from_secs(60);

/// The step of the generator's work that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Create,
    SetInputs,
    Generate,
    CopyOut,
}

/// Who makes a real frame's generated frames, as the game asks for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    /// `DLSSG.MultiFrameCount`, None when unset.
    pub count: Option<u32>,
    /// Cuvee's generator by the routing table; Apple's NGX otherwise.
    pub cuvee: bool,
}

/// What the layer did, as it tells the trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A real frame began; its mode by the routing table.
    Frame(Mode),
    /// One call's answer, and whether the table gave it to Cuvee.
    Answered { cuvee: bool, answer: Answer },
    /// A call of Cuvee's that came out of order and went to Apple.
    OutOfOrder,
    /// A generator was made.
    Created,
    /// The inputs changed size or format: the generator is replaced.
    Resized,
    /// A step failed: frames with these inputs go to Apple.
    Refused { step: Step, failure: Failure },
    /// A generator was set aside until the GPU is done with it.
    Retired,
    /// Retired generators the GPU was done with were destroyed.
    Destroyed(usize),
    /// The layer drained `generators` before the feature or NGX went.
    Drained { result: Drained, generators: usize },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counts {
    calls: u64,
    cuvee: u64,
    apple: u64,
    fell_back: u64,
    out_of_order: u64,
    made: u64,
    retired: u64,
    destroyed: u64,
}

/// Turns the layer's events into trace lines.
#[derive(Debug, Default)]
pub struct Trace {
    mode: Option<Mode>,
    counts: Counts,
    summarised: Duration,
}

fn mode(m: Mode) -> String {
    let who = if m.cuvee { "Cuvee" } else { "Apple" };
    match m.count {
        // Count generated frames per real frame, so the mode is count + 1.
        Some(count) => format!("{}x by {who}", u64::from(count) + 1),
        None => format!("count unset, by {who}"),
    }
}

fn step(s: Step) -> &'static str {
    match s {
        Step::Create => "create",
        Step::SetInputs => "set inputs",
        Step::Generate => "generate",
        Step::CopyOut => "copy out",
    }
}

fn failure(f: Failure) -> String {
    match f {
        Failure::Unsupported => "inputs not supported".into(),
        Failure::Changed => "inputs changed again".into(),
        Failure::Failed(hr) => format!("failed with 0x{:08X}", hr as u32),
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// The trace's first line, written when the layer loads: its layout's
/// version and how many of the real file's exports were found.
pub fn header(found: usize) -> String {
    format!(
        "{:>10.3} trace format {FORMAT}: layer loaded, {found} of {EXPORTS} exports found\n",
        0.0
    )
}

/// Version of the trace's layout.
pub const FORMAT: u32 = 1;

impl Trace {
    /// Takes one event at `now` (time since the layer loaded) and appends
    /// to `out` the lines it makes, each ending in a newline: often none.
    pub fn event(&mut self, now: Duration, event: Event, out: &mut String) {
        let line = match event {
            Event::Frame(m) => {
                let changed = self.mode != Some(m);
                self.mode = Some(m);
                changed.then(|| format!("mode: {}", mode(m)))
            }
            Event::Answered { cuvee, answer } => {
                self.counts.calls += 1;
                match (cuvee, answer) {
                    (_, Answer::Generated) => self.counts.cuvee += 1,
                    (true, Answer::Forward) => self.counts.fell_back += 1,
                    (false, Answer::Forward) => self.counts.apple += 1,
                }
                None
            }
            Event::OutOfOrder => {
                self.counts.out_of_order += 1;
                None
            }
            Event::Created => {
                self.counts.made += 1;
                Some("generator created".into())
            }
            Event::Resized => Some("inputs changed size or format: replacing the generator".into()),
            Event::Refused {
                step: s,
                failure: f,
            } => Some(format!(
                "refused at {}: {}; frames with these inputs go to Apple",
                step(s),
                failure(f)
            )),
            Event::Retired => {
                self.counts.retired += 1;
                Some("generator retired until the GPU is past it".into())
            }
            Event::Destroyed(n) => {
                self.counts.destroyed += n as u64;
                Some(format!("destroyed {}", plural(n, "retired generator")))
            }
            Event::Drained { result, generators } => Some(match result {
                Drained::Nothing => "drain: no generator alive".into(),
                Drained::Destroyed => format!(
                    "drain: GPU done, destroyed {}",
                    plural(generators, "generator")
                ),
                Drained::Leaked => format!(
                    "drain: GPU not known to be done, left {} undestroyed",
                    plural(generators, "generator")
                ),
            }),
        };
        if let Some(line) = line {
            stamp(out, now, &line);
        }
        if now.saturating_sub(self.summarised) >= SUMMARY_EVERY {
            self.summary(now, out);
        }
    }

    /// Appends the count summary, as at the end of the trace.
    pub fn summary(&mut self, now: Duration, out: &mut String) {
        self.summarised = now;
        let c = self.counts;
        let line = format!(
            "summary: {} calls; {} by Cuvee, {} by Apple, {} fell back ({} out of order); \
             generators {} made, {} retired, {} destroyed",
            c.calls, c.cuvee, c.apple, c.fell_back, c.out_of_order, c.made, c.retired, c.destroyed
        );
        stamp(out, now, &line);
    }
}

/// Appends `line` after the time in seconds, to the millisecond.
fn stamp(out: &mut String, now: Duration, line: &str) {
    // Writing to a String cannot fail.
    let _ = writeln!(out, "{:>10.3} {line}", now.as_secs_f64());
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: Duration = Duration::from_millis(1500);

    fn lines(trace: &mut Trace, events: &[Event]) -> String {
        let mut out = String::new();
        for &e in events {
            trace.event(T, e, &mut out);
        }
        out
    }

    const FOUR_X: Mode = Mode {
        count: Some(3),
        cuvee: true,
    };

    #[test]
    fn a_mode_is_written_when_it_changes_only() {
        let mut t = Trace::default();
        let two_x = Mode {
            count: Some(1),
            cuvee: false,
        };
        let out = lines(
            &mut t,
            &[
                Event::Frame(FOUR_X),
                Event::Frame(FOUR_X),
                Event::Frame(two_x),
                Event::Frame(FOUR_X),
            ],
        );
        assert_eq!(
            out,
            "     1.500 mode: 4x by Cuvee\n     1.500 mode: 2x by Apple\n     1.500 mode: 4x by Cuvee\n"
        );
        let unset = lines(
            &mut t,
            &[Event::Frame(Mode {
                count: None,
                cuvee: false,
            })],
        );
        assert_eq!(unset, "     1.500 mode: count unset, by Apple\n");
    }

    #[test]
    fn answers_are_counted_not_written() {
        let mut t = Trace::default();
        let out = lines(
            &mut t,
            &[
                Event::Answered {
                    cuvee: true,
                    answer: Answer::Generated,
                },
                Event::Answered {
                    cuvee: true,
                    answer: Answer::Generated,
                },
                Event::Answered {
                    cuvee: true,
                    answer: Answer::Forward,
                },
                Event::Answered {
                    cuvee: false,
                    answer: Answer::Forward,
                },
                Event::OutOfOrder,
            ],
        );
        assert_eq!(out, "");
        let mut out = String::new();
        t.summary(T, &mut out);
        assert_eq!(
            out,
            "     1.500 summary: 4 calls; 2 by Cuvee, 1 by Apple, 1 fell back (1 out of order); \
             generators 0 made, 0 retired, 0 destroyed\n"
        );
    }

    #[test]
    fn generators_coming_and_going_are_written_and_counted() {
        let mut t = Trace::default();
        let out = lines(
            &mut t,
            &[
                Event::Created,
                Event::Resized,
                Event::Retired,
                Event::Destroyed(1),
                Event::Destroyed(2),
            ],
        );
        assert_eq!(
            out,
            "     1.500 generator created\n\
             \x20    1.500 inputs changed size or format: replacing the generator\n\
             \x20    1.500 generator retired until the GPU is past it\n\
             \x20    1.500 destroyed 1 retired generator\n\
             \x20    1.500 destroyed 2 retired generators\n"
        );
        let mut out = String::new();
        t.summary(T, &mut out);
        assert!(
            out.ends_with("generators 1 made, 1 retired, 3 destroyed\n"),
            "{out}"
        );
    }

    #[test]
    fn refusals_say_the_step_and_the_reason() {
        let mut t = Trace::default();
        let out = lines(
            &mut t,
            &[
                Event::Refused {
                    step: Step::Create,
                    failure: Failure::Unsupported,
                },
                Event::Refused {
                    step: Step::SetInputs,
                    failure: Failure::Changed,
                },
                Event::Refused {
                    step: Step::Generate,
                    failure: Failure::Failed(0x8007_000E_u32 as i32),
                },
                Event::Refused {
                    step: Step::CopyOut,
                    failure: Failure::Failed(-1),
                },
            ],
        );
        let tail = "; frames with these inputs go to Apple\n";
        assert_eq!(
            out,
            format!(
                "     1.500 refused at create: inputs not supported{tail}\
                 \x20    1.500 refused at set inputs: inputs changed again{tail}\
                 \x20    1.500 refused at generate: failed with 0x8007000E{tail}\
                 \x20    1.500 refused at copy out: failed with 0xFFFFFFFF{tail}"
            )
        );
    }

    #[test]
    fn drains_say_what_became_of_the_generators() {
        let mut t = Trace::default();
        let out = lines(
            &mut t,
            &[
                Event::Drained {
                    result: Drained::Nothing,
                    generators: 0,
                },
                Event::Drained {
                    result: Drained::Destroyed,
                    generators: 1,
                },
                Event::Drained {
                    result: Drained::Leaked,
                    generators: 2,
                },
            ],
        );
        assert_eq!(
            out,
            "     1.500 drain: no generator alive\n\
             \x20    1.500 drain: GPU done, destroyed 1 generator\n\
             \x20    1.500 drain: GPU not known to be done, left 2 generators undestroyed\n"
        );
    }

    #[test]
    fn counts_are_summarised_once_a_period() {
        let mut t = Trace::default();
        let call = Event::Answered {
            cuvee: true,
            answer: Answer::Generated,
        };
        let mut out = String::new();
        let just_short = SUMMARY_EVERY - Duration::from_millis(1);
        t.event(just_short, call, &mut out);
        assert_eq!(out, "");
        t.event(SUMMARY_EVERY, call, &mut out);
        assert_eq!(out.lines().count(), 1);
        assert!(out.contains("summary: 2 calls; 2 by Cuvee"), "{out}");
        // The next is a period after that one.
        out.clear();
        t.event(SUMMARY_EVERY * 2 - Duration::from_millis(1), call, &mut out);
        assert_eq!(out, "");
        t.event(SUMMARY_EVERY * 2, call, &mut out);
        assert!(out.contains("summary: 4 calls"), "{out}");
    }

    #[test]
    fn the_header_says_the_format_and_the_exports_found() {
        assert_eq!(
            header(28),
            "     0.000 trace format 1: layer loaded, 28 of 28 exports found\n"
        );
        assert_eq!(
            header(0),
            "     0.000 trace format 1: layer loaded, 0 of 28 exports found\n"
        );
    }

    #[test]
    fn long_runs_stamp_wider_times() {
        let mut out = String::new();
        stamp(
            &mut out,
            Duration::from_secs(3600) + Duration::from_millis(7),
            "x",
        );
        assert_eq!(out, "  3600.007 x\n");
    }
}
