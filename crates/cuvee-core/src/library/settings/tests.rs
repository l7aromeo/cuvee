use super::*;
use crate::testing::tempdir;
use std::path::PathBuf;

/// The file holding `text`, read in the folder of `arch`.
fn read_as(text: &[u8], arch: Arch) -> Written {
    let dir = tempdir();
    let path: PathBuf = dir.path().join("cuvee.conf");
    std::fs::write(&path, text).unwrap();
    read(&path, arch)
}

fn settings(cpu_features: bool, shader_cache: Option<ShaderCache>) -> Settings {
    Settings {
        cpu_features,
        shader_cache,
        ..Settings::default()
    }
}

/// A SHA-256 as the settings hold it.
const SHA256: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

#[test]
fn each_way_cuvee_writes_the_file_reads_back_as_written() {
    for (cpu, shader, text) in [
        (true, None, "cpu_features=on\n"),
        (
            false,
            Some(ShaderCacheSize::Gb10),
            "shader_cache_mib=10240\n",
        ),
        (
            true,
            Some(ShaderCacheSize::Gb5),
            "cpu_features=on\nshader_cache_mib=5120\n",
        ),
    ] {
        let settings = settings(cpu, shader.map(ShaderCache::Size));
        assert_eq!(settings.text(), text);
        assert_eq!(
            read_as(text.as_bytes(), Arch::Intel),
            Written::AsCuvee(settings)
        );
    }
}

#[test]
fn the_lines_of_the_library_in_front_of_d3dmetal_come_last() {
    let named = format!("d3dmetal={SHA256}\n");
    for (ray_tracing, frame_generation, lines) in [
        (true, None, "ray_tracing=on\n"),
        (false, Some(Frames::Paced), "frame_generation=paced\n"),
        (
            true,
            Some(Frames::Uncapped),
            "ray_tracing=on\nframe_generation=uncapped\n",
        ),
    ] {
        let settings = Settings {
            d3dmetal: Some(SHA256.into()),
            ray_tracing,
            frame_generation,
            ..settings(true, Some(ShaderCache::Size(ShaderCacheSize::Gb5)))
        };
        let before = "cpu_features=on\nshader_cache_mib=5120\n";
        assert_eq!(settings.text(), format!("{before}{named}{lines}"));
        assert_eq!(
            read_as(settings.text().as_bytes(), Arch::Arm).settings(),
            Settings {
                cpu_features: false,
                ..settings.clone()
            }
        );
        assert_eq!(
            read_as(settings.text().as_bytes(), Arch::Intel),
            Written::AsCuvee(settings)
        );
    }
    // Whether the value is a file's SHA-256 is the switches' to say.
    let named = read_as(b"d3dmetal=on\n", Arch::Intel).settings();
    assert_eq!(named.d3dmetal, Some("on".into()));
}

#[test]
fn anything_else_is_not_as_cuvee_writes_it_and_keeps_what_it_says() {
    let size = |size| Some(ShaderCache::Size(size));
    let other = |value: &str| Some(ShaderCache::Other(value.into()));
    for (text, cpu, shader) in [
        ("", false, None),
        ("a note\n", false, None),
        ("cpu_features=off\n", false, None),
        ("ray_tracing=1\n", false, None),
        ("frame_generation=on\n", false, None),
        ("cpu_features=on", true, None),
        ("cpu_features=on\nlog=1\n", true, None),
        (
            "shader_cache_mib=5120\ncpu_features=on\n",
            true,
            size(ShaderCacheSize::Gb5),
        ),
        (
            "shader_cache_mib=020480\n",
            false,
            size(ShaderCacheSize::Gb20),
        ),
    ] {
        assert_eq!(
            read_as(text.as_bytes(), Arch::Intel),
            Written::Otherwise(settings(cpu, shader)),
            "{text:?}"
        );
    }
    // A size Cuvee never writes is kept as the line says it.
    for value in ["7000", "", "lots", "99999999999"] {
        let text = format!("shader_cache_mib={value}\n");
        assert_eq!(
            read_as(text.as_bytes(), Arch::Intel).settings(),
            settings(false, other(value))
        );
    }
}

#[test]
fn the_arm_folder_has_no_cpu_line() {
    assert_eq!(
        read_as(b"cpu_features=on\n", Arch::Arm),
        Written::Otherwise(Settings::default())
    );
}

#[test]
fn a_file_that_is_not_there_is_absent_and_a_folder_cannot_be_read() {
    let dir = tempdir();
    assert_eq!(
        read(&dir.path().join("cuvee.conf"), Arch::Intel),
        Written::Absent
    );
    assert!(matches!(
        read(dir.path(), Arch::Intel),
        Written::Unreadable(why) if why.starts_with("it could not be read: ")
    ));
}

/// The library reads the file with its own parser, which turns a part off
/// where a line is not exactly as it expects.
#[test]
fn the_library_reads_what_the_engine_writes() {
    use cuvee_cpu::settings::{FILE, Settings as Library};
    use cuvee_cpu::shader_cache::{Limit, MIB};
    assert_eq!(FILE, crate::library::SETTINGS_FILE);
    let sizes = ShaderCacheSize::ALL.map(Some);
    for size in sizes.into_iter().chain([None]) {
        for cpu_features in [true, false] {
            let written = settings(cpu_features, size.map(ShaderCache::Size)).text();
            let read = Library::parse(written.as_bytes());
            assert_eq!(read.cpu_features, cpu_features, "{written}");
            let limit = size.map(|s| Limit::new(u64::from(s.mib()) * MIB).unwrap());
            assert_eq!(read.shader_cache, limit, "{written}");
        }
    }
    let digest = cuvee_cpu::front::Digest::parse(SHA256.as_bytes());
    assert!(digest.is_some());
    for ray_tracing in [true, false] {
        for frame_generation in Frames::ALL.map(Some).into_iter().chain([None]) {
            let written = Settings {
                d3dmetal: Some(SHA256.into()),
                ray_tracing,
                frame_generation,
                ..Settings::default()
            }
            .text();
            let read = Library::parse(written.as_bytes());
            assert_eq!(read.d3dmetal, digest, "{written}");
            assert_eq!(read.ray_tracing, ray_tracing, "{written}");
            assert_eq!(read.frame_generation, frame_generation, "{written}");
        }
    }
}
