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
            shader_cache: None,
            ray_tracing: None,
            shader_cache_folder: None,
        }
    );
    assert_eq!(
        Settings::parse(b"shader_cache_mib=10240\n"),
        Settings {
            cpu_features: false,
            shader_cache: limit(10_240),
            ray_tracing: None,
            shader_cache_folder: None,
        }
    );
}

#[test]
fn both_lines_turn_on_both_parts_in_either_order() {
    let both = Settings {
        cpu_features: true,
        shader_cache: limit(5_120),
        ray_tracing: None,
        shader_cache_folder: None,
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
        "ray_tracing",
        "ray_tracing=",
        "ray_tracing=on",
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
                shader_cache: None,
                ray_tracing: None,
                shader_cache_folder: None,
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
fn the_ray_tracing_line_turns_on_its_part_alone() {
    let file = format!("ray_tracing={DIGEST}\n");
    let digest = Digest::parse(DIGEST.as_bytes());
    assert!(digest.is_some());
    let expected = Settings {
        ray_tracing: digest,
        ..Settings::default()
    };
    assert_eq!(Settings::parse(file.as_bytes()), expected);
    let twice = file.repeat(2);
    assert_eq!(Settings::parse(twice.as_bytes()), Settings::default());
}

/// D3DMetal's folder for Metal's cache, as the engine copies it.
const FOLDER: &str = "%s/d3dm/%s/shaders.cache/";

#[test]
fn the_folder_line_gives_d3dmetal_s_folder_beside_the_limit() {
    let file = format!("shader_cache_mib=10240\nshader_cache_folder={FOLDER}\n");
    let settings = Settings::parse(file.as_bytes());
    assert_eq!(settings.shader_cache, limit(10_240));
    assert_eq!(
        settings.shader_cache_folder,
        Folder::parse(FOLDER.as_bytes())
    );
    assert!(settings.shader_cache_folder.is_some());
}

#[test]
fn a_folder_line_not_shaped_as_d3dmetal_s_or_twice_is_off() {
    for line in [
        "shader_cache_folder=".to_owned(),
        "shader_cache_folder=%s/%s/%s/shaders.cache/".to_owned(),
        format!("shader_cache_folder={FOLDER} "),
        format!("shader_cache_folder={FOLDER}\nshader_cache_folder={FOLDER}"),
    ] {
        let file = format!("shader_cache_mib=10240\n{line}\n");
        let settings = Settings::parse(file.as_bytes());
        assert_eq!(settings.shader_cache_folder, None, "{line:?}");
        assert_eq!(settings.shader_cache, limit(10_240), "{line:?}");
    }
}
