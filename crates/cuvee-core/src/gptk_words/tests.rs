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
    let built = ["Install GPTK into", "\"unchanged: ", "\"failed: "]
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
    assert_eq!(install_into_first("A"), "Install GPTK into A first.");
}

#[test]
fn an_arm_bottle_left_alone_for_want_of_arm_files_names_it_and_its_crossover() {
    assert_eq!(
        no_arm_files("Arm", "CrossOver"),
        "The bottle “Arm” is an Arm bottle, and Cuvee's GPTK in CrossOver has no Arm files, so \
         GPTK leaves it alone. A release that carries them, from 4.0 beta 4 on, brings them."
    );
}
