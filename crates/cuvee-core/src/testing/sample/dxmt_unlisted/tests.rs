use super::*;
use crate::dxmt::{DxmtSource, NvapiIdentity};
use crate::testing::sample::tests::{built, listed, listed_everywhere, names, runner};

/// How Cuvee names COMMIT's build: its first seven characters.
const SHORT_COMMIT: &str = "f0f9000";

#[test]
fn dxmt_unlisted_has_crossover_26_3_on_a_cuvee_commit_build() {
    let (_dir, engine) = built("dxmtUnlisted");
    let runners = engine.runners();
    assert_eq!(names(&runners), [CROSSOVER]);
    let crossover = runner(&runners, CROSSOVER);
    assert_eq!(crossover.version.as_deref(), Some(RELEASE_VERSION));
    let view = engine.dxmt_view(&crossover.path).unwrap();
    assert_eq!(
        view.source,
        DxmtSource::Cuvee {
            build: SHORT_COMMIT.into()
        }
    );
    assert_eq!(
        view.nvapi,
        NvapiIdentity::Patched {
            card: Card::Rtx4090
        }
    );
    assert!(view.d3d12, "a commit build carries Direct3D 12");
    let (releases, commits) = listed_everywhere();
    let without: Vec<String> = commits.into_iter().filter(|sha| sha != COMMIT).collect();
    assert_eq!(listed(&engine), (releases, without));
}
