use super::*;

/// gptk_jobs's code, without its tests.
fn gptk_jobs() -> &'static str {
    let source = include_str!("../engine/gptk_jobs.rs");
    source
        .split("#[cfg(test)]\nmod tests;")
        .next()
        .unwrap_or(source)
}

#[test]
fn a_gptk_job_logs_no_line_it_puts_together_itself() {
    let code = gptk_jobs();
    assert!(
        code.contains("sink.log(&words::"),
        "gptk_jobs logs nothing from here, so this reads the wrong file"
    );
    // What it logs is said here, or is an error or note another part gave.
    let built = code.matches("sink.log(&format!(").count();
    assert_eq!(built, 0, "a line gptk_jobs logs is put together there");
}

#[test]
fn no_line_or_note_a_gptk_job_gives_is_built_in_it() {
    // The words a job puts in a line or a note it does not log itself.
    let built = ["holds GPTK", "Took GPTK", "\"unchanged: ", "\"failed: "]
        .into_iter()
        .filter(|words| gptk_jobs().contains(words))
        .collect::<Vec<_>>();
    assert!(built.is_empty(), "built in gptk_jobs: {built:?}");
}

#[test]
fn the_lines_read_as_the_job_said_them() {
    assert_eq!(
        detached_left_over("/m/1"),
        "/m/1: detached, left by an earlier run"
    );
    assert_eq!(
        not_kept("3.0", "the disk is full"),
        "GPTK 3.0 could not be kept for reuse: the disk is full"
    );
    assert_eq!(
        not_reused("3.0", "it is damaged."),
        "GPTK 3.0 kept in Downloads was not reused: it is damaged. It is downloaded again."
    );
    let others = [holds("B", "2.1"), holds("C", "3.0b1")];
    assert_eq!(
        took_from("3.0", "A", &others),
        "Took GPTK 3.0 from A; B holds GPTK 2.1; C holds GPTK 3.0b1."
    );
    assert_eq!(unchanged("it has it"), "unchanged: it has it");
    assert_eq!(failed("no room"), "failed: no room");
    assert_eq!(crossover_line("A", "done"), "A: done");
}

#[test]
fn the_steps_and_reasons_read_as_the_window_shows_them() {
    assert_eq!(installing_into("A"), "Installing GPTK into A");
    assert_eq!(putting_into("B"), "Putting GPTK into the bottle “B”");
    assert_eq!(
        putting_back_in("A"),
        "Putting back CrossOver's own GPTK in A"
    );
    assert_eq!(
        putting_back_into("B"),
        "Putting back what the bottle “B” had before GPTK"
    );
    assert_eq!(reusing_kept("3.0"), "Reusing GPTK 3.0 kept in Downloads");
    assert_eq!(bottle_line("B", "done"), "Bottle B: done");
    assert_eq!(left_alone("it runs DXMT"), "left alone: it runs DXMT");
}
