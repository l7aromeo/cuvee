use super::*;
use crate::crossover::QuitOutcome;
use crate::error::Blocker;
use crate::testing::sample::tests::built;
use crate::{LeftHandler, RunnerRunning};

/// The running read of the runner named `name` on `engine`'s disk.
fn running(engine: &Engine, name: &str) -> RunnerRunning {
    let path = engine
        .runners()
        .into_iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no runner {name}"))
        .path;
    engine.running(&[path]).remove(0)
}

fn left(pid: u32, name: &str, game: &str) -> LeftHandler {
    LeftHandler {
        pid,
        name: name.into(),
        game: game.into(),
    }
}

#[test]
fn crossover_preview_is_kept_in_use_by_its_handler_alone() {
    let (_dir, engine) = built("crashHandlers");
    let read = running(&engine, CROSSOVER_PREVIEW);
    assert_eq!(
        read.handlers,
        [left(HANDLER_ALONE, "crashpad_handler.exe", GAMES[0])]
    );
    assert!(read.only_handlers);
    let blockers = read.blockers.unwrap();
    assert!(
        matches!(blockers.as_slice(), [Blocker::InUse { .. }]),
        "{blockers:?}"
    );
}

#[test]
fn crossover_runs_beside_two_handlers() {
    let (_dir, engine) = built("crashHandlers");
    let read = running(&engine, CROSSOVER);
    assert_eq!(
        read.handlers,
        [
            left(HANDLERS_BESIDE[0], "UnityCrashHandler64.exe", GAMES[1]),
            left(HANDLERS_BESIDE[1], "crashpad_handler.exe", GAMES[2]),
        ]
    );
    assert!(!read.only_handlers);
    assert!(
        read.blockers
            .unwrap()
            .iter()
            .any(|b| matches!(b, Blocker::Running { .. })),
        "CrossOver itself runs"
    );
}

#[test]
fn a_force_quit_ends_a_handler_and_leaves_the_stuck_one() {
    let (_dir, engine) = built("crashHandlers");
    let path = running(&engine, CROSSOVER).path;
    let ended = engine.force_quit_handlers(
        &path,
        &[
            left(HANDLERS_BESIDE[0], "UnityCrashHandler64.exe", GAMES[1]),
            left(HANDLERS_BESIDE[1], "crashpad_handler.exe", GAMES[2]),
        ],
    );
    let outcomes: Vec<_> = ended.iter().map(|r| r.outcome.clone()).collect();
    assert_eq!(outcomes[0], QuitOutcome::Quit);
    assert!(
        matches!(&outcomes[1], QuitOutcome::Failed { .. }),
        "{outcomes:?}"
    );
    assert_eq!(
        running(&engine, CROSSOVER).handlers,
        [left(HANDLERS_BESIDE[1], "crashpad_handler.exe", GAMES[2])]
    );
}

#[test]
fn ending_preview_s_handler_leaves_it_free() {
    let (_dir, engine) = built("crashHandlers");
    let read = running(&engine, CROSSOVER_PREVIEW);
    let ended = engine.force_quit_handlers(&read.path, &read.handlers);
    assert_eq!(ended[0].outcome, QuitOutcome::Quit);
    let after = running(&engine, CROSSOVER_PREVIEW);
    assert_eq!(after.handlers, []);
    assert_eq!(after.blockers, Some(Vec::new()));
}

#[test]
fn opening_crossover_preview_starts_the_handler_s_game_and_keeps_its_handler() {
    let (_dir, engine) = built("crashHandlers");
    let path = running(&engine, CROSSOVER_PREVIEW).path;
    let handler = left(HANDLER_ALONE, "crashpad_handler.exe", GAMES[0]);
    engine.set_sample_running(&path, true).unwrap();
    assert_eq!(running(&engine, CROSSOVER_PREVIEW).handlers, []);
    let ended = engine.force_quit_handlers(&path, &[handler]);
    assert_eq!(
        ended[0].outcome,
        QuitOutcome::LeftRunning {
            why: format!(
                "crashpad_handler.exe (pid {HANDLER_ALONE}) was left running: {} is running.",
                GAMES[0]
            )
        }
    );
}
