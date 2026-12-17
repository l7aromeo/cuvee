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
        ray_tracing: None,
        shader_cache_folder: None,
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
fn the_ray_tracing_line_comes_last_and_is_kept_as_it_is() {
    let line = format!("ray_tracing={SHA256}\n");
    for (cpu, shader, before) in [
        (false, None, ""),
        (
            true,
            Some(ShaderCache::Size(ShaderCacheSize::Gb5)),
            "cpu_features=on\nshader_cache_mib=5120\n",
        ),
    ] {
        let settings = Settings {
            ray_tracing: Some(SHA256.into()),
            ..settings(cpu, shader)
        };
        assert_eq!(settings.text(), format!("{before}{line}"));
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
    // Whether the value is a file's SHA-256 is the switch's to say.
    assert_eq!(
        read_as(b"ray_tracing=on\n", Arch::Intel)
            .settings()
            .ray_tracing,
        Some("on".into())
    );
}

#[test]
fn anything_else_is_not_as_cuvee_writes_it_and_keeps_what_it_says() {
    let size = |size| Some(ShaderCache::Size(size));
    let other = |value: &str| Some(ShaderCache::Other(value.into()));
    for (text, cpu, shader) in [
        ("", false, None),
        ("a note\n", false, None),
        ("cpu_features=off\n", false, None),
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
    let written = Settings {
        ray_tracing: Some(SHA256.into()),
        ..Settings::default()
    };
    let read = Library::parse(written.text().as_bytes());
    let digest = cuvee_cpu::ray_tracing::Digest::parse(SHA256.as_bytes());
    assert!(digest.is_some());
    assert_eq!(read.ray_tracing, digest);
}

/// D3DMetal's folder for Metal's cache, as the engine reads it.
const FOLDER: &str = "%s/d3dm/%s/shaders.cache/";

#[test]
fn the_folder_line_follows_the_size_and_reads_back_as_written() {
    let settings = Settings {
        shader_cache_folder: Some(FOLDER.into()),
        ray_tracing: Some(SHA256.into()),
        ..settings(true, Some(ShaderCache::Size(ShaderCacheSize::Gb10)))
    };
    let text = format!(
        "cpu_features=on\nshader_cache_mib=10240\nshader_cache_folder={FOLDER}\nray_tracing={SHA256}\n"
    );
    assert_eq!(settings.text(), text);
    assert_eq!(
        read_as(text.as_bytes(), Arch::Intel),
        Written::AsCuvee(settings)
    );
}

#[test]
fn the_library_reads_the_folder_the_engine_writes() {
    let written = Settings {
        shader_cache_folder: Some(FOLDER.into()),
        ..settings(false, Some(ShaderCache::Size(ShaderCacheSize::Gb10)))
    };
    let read = cuvee_cpu::settings::Settings::parse(written.text().as_bytes());
    assert_eq!(
        read.shader_cache_folder,
        cuvee_cpu::shader_cache::Folder::parse(FOLDER.as_bytes())
    );
    assert!(read.shader_cache_folder.is_some());
}
