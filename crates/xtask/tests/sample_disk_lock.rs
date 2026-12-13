//! Two builds of the sample disks at once, as two checkouts or two
//! sessions on one Mac start them: the second waits for the first rather
//! than deleting the disk it is building.

use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use cuvee_core::testing::{sample, tempdir};

/// A scenario whose build takes several seconds, long enough for a second
/// build to start in the middle of it.
const SCENARIO: &str = "twoCrossOvers";
/// How long the first build may take to start writing its disk.
const START_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(20);

/// `xtask sample-disk SCENARIO` with its temporary folder at `temp`, so
/// its sample disks are made there and no other run's are touched.
fn build(temp: &Path) -> std::io::Result<Child> {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["sample-disk", SCENARIO])
        .env("TMPDIR", temp)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_second_build_of_a_disk_waits_for_the_first() {
    let temp = tempdir();
    let disk = temp.path().join("cuvee-tests/sample").join(SCENARIO);
    let first = build(temp.path()).unwrap();
    let started = Instant::now();
    while !disk.exists() {
        assert!(
            started.elapsed() < START_LIMIT,
            "the first build never started its disk"
        );
        std::thread::sleep(POLL);
    }
    let second = build(temp.path()).unwrap();
    let first = first.wait_with_output().unwrap();
    let second = second.wait_with_output().unwrap();
    assert!(
        first.status.success(),
        "the first build failed: {}",
        said(&first)
    );
    assert!(
        second.status.success(),
        "the second build failed: {}",
        said(&second)
    );
    assert!(
        said(&second).contains("waiting"),
        "the second build did not say it waits: {}",
        said(&second)
    );
    sample::remove(&disk).unwrap();
}
