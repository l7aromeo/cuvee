use super::*;
use Arch::{Arm, Intel};

const D3DMETAL: Option<GraphicsLayer> = Some(GraphicsLayer::D3dMetal);

fn reach(intel: bool, arm: bool, layer: Option<GraphicsLayer>) -> Reach {
    Reach { intel, arm, layer }
}

#[test]
fn a_switch_reaches_each_kind_one_of_its_changed_parts_is_for() {
    assert_eq!(
        Reach::of(&Summary::Original, [Intel], None),
        reach(true, false, None)
    );
    assert_eq!(
        Reach::of(&Summary::Original, [Arm], None),
        reach(false, true, None)
    );
    assert_eq!(
        Reach::of(&Summary::Patched, [Intel, Intel, Arm], None),
        reach(true, true, None)
    );
}

#[test]
fn it_reaches_the_same_on_or_off() {
    for summary in [
        Summary::Original,
        Summary::Patched,
        Summary::PatchedUnsigned,
        Summary::PatchedEarlierIdentity,
        Summary::PartlyPatched,
    ] {
        assert_eq!(
            Reach::of(&summary, [Intel, Arm], D3DMETAL),
            reach(true, true, D3DMETAL),
            "{summary:?}"
        );
    }
}

#[test]
fn an_unsupported_or_missing_switch_reaches_nothing() {
    let unsupported = Summary::Unsupported {
        reason: "unknown build".into(),
    };
    for summary in [unsupported, Summary::Missing] {
        assert_eq!(
            Reach::of(&summary, [Intel, Arm], D3DMETAL),
            Reach::NOTHING,
            "{summary:?}"
        );
    }
}

#[test]
fn the_layer_is_said_only_where_a_kind_is_reached() {
    assert_eq!(Reach::of(&Summary::Original, [], D3DMETAL), Reach::NOTHING);
    assert_eq!(
        Reach::of(&Summary::Original, [Arm], D3DMETAL),
        reach(false, true, D3DMETAL)
    );
}
