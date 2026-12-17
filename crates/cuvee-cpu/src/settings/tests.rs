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
            shader_cache: None
        }
    );
    assert_eq!(
        Settings::parse(b"shader_cache_mib=10240\n"),
        Settings {
            cpu_features: false,
            shader_cache: limit(10_240)
        }
    );
}

#[test]
fn both_lines_turn_on_both_parts_in_either_order() {
    let both = Settings {
        cpu_features: true,
        shader_cache: limit(5_120),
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
                shader_cache: None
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
