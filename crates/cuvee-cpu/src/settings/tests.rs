use super::*;

/// The limit of `mib` MiB the settings give.
fn limit(mib: u64) -> Option<Limit> {
    let limit = Limit::new(mib * MIB);
    assert!(limit.is_some(), "{mib} MiB is no limit");
    limit
}

#[test]
fn each_line_turns_on_its_own_part_alone() {
    assert_eq!(
        Settings::parse(b"cpu_features=on\n"),
        Settings {
            cpu_features: true,
            ..Settings::default()
        }
    );
    assert_eq!(
        Settings::parse(b"shader_cache_mib=10240\n"),
        Settings {
            shader_cache: limit(10_240),
            ..Settings::default()
        }
    );
}

#[test]
fn both_lines_turn_on_both_parts_in_either_order() {
    let both = Settings {
        cpu_features: true,
        shader_cache: limit(5_120),
        ..Settings::default()
    };
    assert_eq!(
        Settings::parse(b"cpu_features=on\nshader_cache_mib=5120\n"),
        both
    );
    // The last line needs no line break.
    assert_eq!(
        Settings::parse(b"shader_cache_mib=5120\ncpu_features=on"),
        both
    );
}

#[test]
fn a_file_with_neither_line_turns_nothing_on() {
    for file in [&b""[..], b"\n\n", b"another=on\n", b"\xff\xfe\0"] {
        assert_eq!(Settings::parse(file), Settings::default(), "{file:?}");
    }
}

#[test]
fn a_line_that_is_not_exact_turns_nothing_on() {
    for line in [
        "cpu_features",
        "cpu_features=",
        "cpu_features=off",
        "cpu_features=ON",
        "cpu_features=on ",
        "cpu_features=on\r",
        " cpu_features=on",
        "cpu_features =on",
        "#cpu_features=on",
        "cpu_features_2=on",
        "shader_cache_mib",
        "shader_cache_mib=",
        "shader_cache_mib=10240 ",
        "shader_cache_mib=+10240",
        "shader_cache_mib=-10240",
        "shader_cache_mib=10240.0",
        "shader_cache_mib=10 GB",
        "shader_cache_mib=0x2800",
        "d3dmetal",
        "d3dmetal=",
        "d3dmetal=on",
        "ray_tracing",
        "ray_tracing=",
        "ray_tracing=1",
        "frame_generation",
        "frame_generation=",
        "frame_generation=on",
        "frame_generation=Paced",
        "frame_generation=paced ",
    ] {
        let file = format!("{line}\n");
        assert_eq!(
            Settings::parse(file.as_bytes()),
            Settings::default(),
            "{line:?}"
        );
    }
}

#[test]
fn a_size_out_of_range_is_off_and_leaves_the_other_part_on() {
    for size in [
        "0",
        "1024",
        "51201",
        "18446744073709551615",
        "99999999999999999999999",
    ] {
        let file = format!("cpu_features=on\nshader_cache_mib={size}\n");
        assert_eq!(
            Settings::parse(file.as_bytes()),
            Settings {
                cpu_features: true,
                ..Settings::default()
            },
            "{size}"
        );
    }
}

/// Whose value the file means is unknown, so neither counts.
#[test]
fn a_line_that_stands_twice_is_off() {
    assert_eq!(
        Settings::parse(
            b"cpu_features=on\ncpu_features=on\nshader_cache_mib=5120\nshader_cache_mib=10240\n"
        ),
        Settings::default()
    );
}

/// A digest as the file gives it.
const DIGEST: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";

#[test]
fn the_line_for_d3dmetal_names_the_library_in_front_of_it_alone() {
    let file = format!("d3dmetal={DIGEST}\n");
    let digest = Digest::parse(DIGEST.as_bytes());
    assert!(digest.is_some());
    let expected = Settings {
        d3dmetal: digest,
        ..Settings::default()
    };
    assert_eq!(Settings::parse(file.as_bytes()), expected);
    let twice = file.repeat(2);
    assert_eq!(Settings::parse(twice.as_bytes()), Settings::default());
}

/// Each part of the library in front of D3DMetal is on by its own line,
/// whatever the other's says.
#[test]
fn each_part_in_front_of_d3dmetal_is_on_by_its_own_line() {
    for ray_tracing in [false, true] {
        for frame_generation in [None, Some(Frames::Paced), Some(Frames::Uncapped)] {
            let mut file = String::new();
            if ray_tracing {
                file.push_str("ray_tracing=on\n");
            }
            if let Some(frames) = frame_generation {
                file.push_str(&format!("frame_generation={}\n", frames.name()));
            }
            let expected = Settings {
                ray_tracing,
                frame_generation,
                ..Settings::default()
            };
            assert_eq!(Settings::parse(file.as_bytes()), expected, "{file:?}");
        }
    }
    assert_eq!(Frames::ALL.map(Frames::name), ["paced", "uncapped"]);
}
