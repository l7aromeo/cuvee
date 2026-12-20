//! The layer's trace: what it decided, as lines of text, for finding out
//! why a game behaves as it does. The shim writes it with its other lines,
//! only when `CUVEE_TRACE` is set.
//!
//! Decisions, not frames: a line when the mode changes, a generator is
//! made, replaced, retired or destroyed, inputs are refused, or the layer
//! drains, and a count summary every [`SUMMARY_EVERY`] and at the end. An
//! hour at 144 frames a second stays a few hundred lines. Nothing in it
//! names a path or a program.

use std::fmt::Write;
use std::time::Duration;

use super::format;
use super::layer::{Answer, Drained, Failure, IDLE_RETIRE};
use super::{Input, Unsupported};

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
    /// Cuvee's generator by the routing table; MetalFX otherwise.
    pub cuvee: bool,
}

/// What the layer did, as it tells the trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A real frame began; its mode by the routing table.
    Frame(Mode),
    /// One call's answer, and whether the table gave it to Cuvee.
    Answered { cuvee: bool, answer: Answer },
    /// A call of Cuvee's that came out of order and went to MetalFX.
    OutOfOrder,
    /// A refilled batch's extra frame could not be copied out: the refill
    /// is called off.
    ExtraRefused,
    /// A call of Cuvee's that went to MetalFX because the generator does not
    /// take the frame's inputs.
    InputsRefused,
    /// A generator was made.
    Created,
    /// The generator kept a frame it had nothing to generate from (the
    /// first, or after a reset); the frame went to MetalFX.
    Kept,
    /// The inputs changed size or format: the generator is replaced.
    Resized,
    /// A step failed: frames with these inputs go to MetalFX.
    Refused { step: Step, failure: Failure },
    /// No call of Cuvee's came for the idle time: the generator is retired.
    Idle,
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
    inputs_refused: u64,
    out_of_order: u64,
    kept: u64,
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
    let who = if m.cuvee { "Cuvee" } else { "MetalFX" };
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

fn input(i: Input) -> &'static str {
    match i {
        Input::Colour => "colour",
        Input::Depth => "depth",
        Input::Motion => "motion vectors",
        Input::Ui => "UI",
        Input::Output => "output",
    }
}

fn unsupported(u: Unsupported) -> String {
    match u {
        Unsupported::Format { input: i, format } => match format::name(format) {
            Some(name) => format!("{} format {name} ({format}) not supported", input(i)),
            None => format!("{} format {format} not supported", input(i)),
        },
        Unsupported::NotPlain(i) => format!("{} not a plain 2D texture", input(i)),
        Unsupported::TooLarge => "frame too large".into(),
        Unsupported::NoReadWrite => "GPU cannot read and write 8-bit textures".into(),
        Unsupported::Unfilterable { input: i, format } => match format::name(format) {
            Some(name) => format!(
                "{} format {name} ({format}) not filterable on this GPU",
                input(i)
            ),
            None => format!("{} format {format} not filterable on this GPU", input(i)),
        },
        Unsupported::Size {
            input: i,
            size: (w, h),
            against,
            against_size: (aw, ah),
        } => format!(
            "{} {w}x{h} does not fit {} {aw}x{ah}",
            input(i),
            input(against)
        ),
    }
}

/// A frame's inputs as the trace names them where a generator is made or
/// refused: what decides whether and how the generator takes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Described {
    pub colour: (u64, u64),
    pub depth: (u64, u64),
    pub motion: (u64, u64),
    /// MetalFX's motion vector scale, which D3DMetal sets from
    /// `DLSSG.MvecScale`.
    pub motion_scale: (f32, f32),
    /// MetalFX's jitter offset, which D3DMetal sets from
    /// `DLSSG.JitterOffset`.
    pub jitter: (f32, f32),
    /// `DLSSG.MvecJittered`, None when unset.
    pub mvec_jittered: Option<bool>,
}

/// Appends the line naming a frame's inputs at `now`, as [`Trace::event`]
/// stamps its lines.
pub fn inputs(now: Duration, d: &Described, out: &mut String) {
    let jittered = match d.mvec_jittered {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unset",
    };
    let line = format!(
        "inputs: colour {}x{}, depth {}x{}, motion vectors {}x{}, vector scale {} {}, jitter {} {}, \
         vectors jittered {jittered}",
        d.colour.0,
        d.colour.1,
        d.depth.0,
        d.depth.1,
        d.motion.0,
        d.motion.1,
        d.motion_scale.0,
        d.motion_scale.1,
        d.jitter.0,
        d.jitter.1,
    );
    stamp(out, now, &line);
}

fn failure(f: Failure) -> String {
    match f {
        Failure::Unsupported(u) => unsupported(u),
        Failure::Changed => "inputs changed again".into(),
        Failure::Failed => "Metal failed".into(),
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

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
            Event::ExtraRefused => Some(
                "refill: the extra frame could not be copied out; the refill is called off".into(),
            ),
            Event::InputsRefused => {
                self.counts.inputs_refused += 1;
                None
            }
            Event::Created => {
                self.counts.made += 1;
                Some("generator created".into())
            }
            Event::Kept => {
                self.counts.kept += 1;
                None
            }
            Event::Resized => Some("inputs changed size or format: replacing the generator".into()),
            Event::Refused {
                step: s,
                failure: f,
            } => Some(format!(
                "refused at {}: {}; frames with these inputs go to MetalFX",
                step(s),
                failure(f)
            )),
            Event::Idle => Some(format!(
                "no 3x or 4x frame for {} s: retiring the generator",
                IDLE_RETIRE.as_secs()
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
        // A drain ends a feature, which may have run for less than a period.
        if matches!(event, Event::Drained { .. })
            || now.saturating_sub(self.summarised) >= SUMMARY_EVERY
        {
            self.summary(now, out);
        }
    }

    /// Appends the count summary, as at the end of the trace.
    pub fn summary(&mut self, now: Duration, out: &mut String) {
        self.summarised = now;
        let c = self.counts;
        let line = format!(
            "summary: {} calls; {} by Cuvee, {} by MetalFX, {} fell back ({} for inputs not \
             supported, {} out of order, {} frames kept); generators {} made, {} retired, {} \
             destroyed",
            c.calls,
            c.cuvee,
            c.apple,
            c.fell_back,
            c.inputs_refused,
            c.out_of_order,
            c.kept,
            c.made,
            c.retired,
            c.destroyed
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
            "     1.500 mode: 4x by Cuvee\n     1.500 mode: 2x by MetalFX\n     1.500 mode: 4x by Cuvee\n"
        );
        let unset = lines(
            &mut t,
            &[Event::Frame(Mode {
                count: None,
                cuvee: false,
            })],
        );
        assert_eq!(unset, "     1.500 mode: count unset, by MetalFX\n");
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
                Event::InputsRefused,
                Event::InputsRefused,
                Event::Kept,
            ],
        );
        assert_eq!(out, "");
        let mut out = String::new();
        t.summary(T, &mut out);
        assert_eq!(
            out,
            "     1.500 summary: 4 calls; 2 by Cuvee, 1 by MetalFX, 1 fell back (2 for inputs not \
             supported, 1 out of order, 1 frames kept); generators 0 made, 0 retired, 0 \
             destroyed\n"
        );
    }

    #[test]
    fn an_idle_retire_says_why() {
        let mut t = Trace::default();
        assert_eq!(
            lines(&mut t, &[Event::Idle]),
            "     1.500 no 3x or 4x frame for 1 s: retiring the generator\n"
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
                    failure: Failure::Unsupported(Unsupported::Format {
                        input: Input::Depth,
                        format: format::DEPTH24_UNORM_STENCIL8,
                    }),
                },
                Event::Refused {
                    step: Step::Create,
                    failure: Failure::Unsupported(Unsupported::Format {
                        input: Input::Motion,
                        format: 1,
                    }),
                },
                Event::Refused {
                    step: Step::Create,
                    failure: Failure::Unsupported(Unsupported::NotPlain(Input::Colour)),
                },
                Event::Refused {
                    step: Step::Create,
                    failure: Failure::Unsupported(Unsupported::TooLarge),
                },
                Event::Refused {
                    step: Step::Create,
                    failure: Failure::Unsupported(Unsupported::NoReadWrite),
                },
                Event::Refused {
                    step: Step::Create,
                    failure: Failure::Unsupported(Unsupported::Unfilterable {
                        input: Input::Colour,
                        format: format::RGBA32_FLOAT,
                    }),
                },
                Event::Refused {
                    step: Step::Create,
                    failure: Failure::Unsupported(Unsupported::Size {
                        input: Input::Motion,
                        size: (1920, 1080),
                        against: Input::Depth,
                        against_size: (1280, 720),
                    }),
                },
                Event::Refused {
                    step: Step::SetInputs,
                    failure: Failure::Changed,
                },
                Event::Refused {
                    step: Step::Generate,
                    failure: Failure::Failed,
                },
                Event::Refused {
                    step: Step::CopyOut,
                    failure: Failure::Failed,
                },
            ],
        );
        let tail = "; frames with these inputs go to MetalFX\n";
        assert_eq!(
            out,
            format!(
                "     1.500 refused at create: depth format Depth24Unorm_Stencil8 (255) not supported{tail}\
                 \x20    1.500 refused at create: motion vectors format 1 not supported{tail}\
                 \x20    1.500 refused at create: colour not a plain 2D texture{tail}\
                 \x20    1.500 refused at create: frame too large{tail}\
                 \x20    1.500 refused at create: GPU cannot read and write 8-bit textures{tail}\
                 \x20    1.500 refused at create: colour format RGBA32Float (125) not filterable on this GPU{tail}\
                 \x20    1.500 refused at create: motion vectors 1920x1080 does not fit depth 1280x720{tail}\
                 \x20    1.500 refused at set inputs: inputs changed again{tail}\
                 \x20    1.500 refused at generate: Metal failed{tail}\
                 \x20    1.500 refused at copy out: Metal failed{tail}"
            )
        );
    }

    #[test]
    fn inputs_are_named_with_their_sizes_scale_and_jitter() {
        let mut d = Described {
            colour: (1920, 1080),
            depth: (1280, 720),
            motion: (1280, 720),
            motion_scale: (0.00078125, -1.5),
            jitter: (0.3, -0.25),
            mvec_jittered: None,
        };
        let line = |d: &Described| {
            let mut out = String::new();
            inputs(T, d, &mut out);
            out
        };
        assert_eq!(
            line(&d),
            "     1.500 inputs: colour 1920x1080, depth 1280x720, motion vectors 1280x720, vector scale \
             0.00078125 -1.5, jitter 0.3 -0.25, vectors jittered unset\n"
        );
        d.mvec_jittered = Some(true);
        assert!(line(&d).ends_with("vectors jittered yes\n"));
        d.mvec_jittered = Some(false);
        assert!(line(&d).ends_with("vectors jittered no\n"));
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
        let drains: Vec<&str> = out.lines().filter(|l| l.contains("drain")).collect();
        assert_eq!(
            drains,
            [
                "     1.500 drain: no generator alive",
                "     1.500 drain: GPU done, destroyed 1 generator",
                "     1.500 drain: GPU not known to be done, left 2 generators undestroyed"
            ]
        );
        // Each drain is followed by the counts, however short the feature.
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 6);
        for pair in lines.chunks(2) {
            assert!(pair[1].contains("summary: 0 calls"), "{pair:?}");
        }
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
