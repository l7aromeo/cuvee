//! The plugin file on made-up plugins in temporary folders, and the
//! `bin/wine` line run by Perl in launchers of both shapes CrossOver ships.

use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command;

use super::testing::{current, earlier, foreign, plugin_named};
use super::*;
use crate::library::testing::library_named;
use crate::macho::testing::{for_cpu, universal};
use crate::patch::testing::FakeSigner;
use crate::script::{self, Checker, PerlCheck};
use crate::testing::tempdir;

/// The 32-bit Intel processor in a Mach-O header (CPU_TYPE_I386), a part
/// the plugin never has.
const CPU_TYPE_I386: u32 = 7;

/// A plugin under `home`, with the app's copy holding `bundled`.
fn plugin(home: &Path, bundled: Option<&[u8]>) -> Plugin {
    let app = home.join("app").join(FILE);
    if let Some(data) = bundled {
        fs::create_dir_all(app.parent().unwrap()).unwrap();
        fs::write(&app, data).unwrap();
    }
    Plugin::under(home, bundled.map(|_| app))
}

fn put(plugin: &Plugin, data: &[u8]) {
    fs::create_dir_all(plugin.folder()).unwrap();
    fs::write(&plugin.installed, data).unwrap();
}

fn reason(state: &FileState) -> &str {
    match state {
        FileState::Unrecognised { reason, .. } => reason,
        other => panic!("not unrecognised: {other:?}"),
    }
}

#[test]
fn the_plugin_lives_in_cuvees_own_folder_below_home() {
    let plugin = Plugin::under(Path::new("/h"), None);
    assert_eq!(
        plugin.installed,
        Path::new("/h/Library/Application Support/Cuvee/GStreamer/libgstlibav.dylib")
    );
}

#[test]
fn the_install_name_is_the_one_the_build_gives_it() {
    let built = include_str!("../../../../tools/gst-plugin/install-name.txt");
    assert_eq!(built.trim_end(), INSTALL_NAME);
}

#[test]
fn only_a_universal_intel_and_arm_dylib_named_as_cuvees_is_the_plugin() {
    let named = |name: &str, cpu: u32| for_cpu(library_named(b"code", name), cpu);
    let intel = cpu_type(Arch::Intel);
    let arm = cpu_type(Arch::Arm);
    assert!(is_plugin(&current()));
    // Another gst-libav is built for the same processors, so its name alone
    // tells it apart.
    let cpus = |data: &[u8]| -> Vec<u32> {
        crate::macho::slices(data)
            .unwrap()
            .iter()
            .map(|s| s.cpu)
            .collect()
    };
    assert_eq!(cpus(&foreign()), cpus(&current()));
    for (case, data) in [
        ("another gst-libav", foreign()),
        ("thin Intel", named(INSTALL_NAME, intel)),
        ("Intel only", universal(&[named(INSTALL_NAME, intel)])),
        (
            "Arm twice",
            universal(&[named(INSTALL_NAME, arm), named(INSTALL_NAME, arm)]),
        ),
        (
            "a third part",
            universal(&[
                named(INSTALL_NAME, intel),
                named(INSTALL_NAME, arm),
                named(INSTALL_NAME, CPU_TYPE_I386),
            ]),
        ),
        (
            "one part named otherwise",
            universal(&[named(INSTALL_NAME, intel), named("@rpath/x.dylib", arm)]),
        ),
        ("text", b"not a plugin".to_vec()),
    ] {
        assert!(!is_plugin(&data), "{case} was taken for the plugin");
    }
}

#[test]
fn a_part_that_is_no_dylib_is_not_the_plugin() {
    let mut intel = for_cpu(library_named(b"code", INSTALL_NAME), cpu_type(Arch::Intel));
    // A program (MH_EXECUTE) with the same name command.
    intel[FILETYPE..FILETYPE + 4].copy_from_slice(&2_u32.to_le_bytes());
    let arm = for_cpu(library_named(b"code", INSTALL_NAME), cpu_type(Arch::Arm));
    assert!(!is_plugin(&universal(&[intel, arm])));
}

#[test]
fn what_is_at_the_plugins_place_reads_as_it_is() {
    let dir = tempdir();
    let signer = FakeSigner::default();
    let plugin = plugin(dir.path(), Some(&current()));
    assert_eq!(plugin.state(&signer), FileState::Original);

    assert_eq!(plugin.install(&signer), Outcome::Patched);
    assert_eq!(plugin.state(&signer), FileState::Patched);

    // A signer that never signed these bytes, as for a copy put there by
    // hand.
    assert_eq!(
        plugin.state(&FakeSigner::default()),
        FileState::PatchedUnsigned
    );

    put(&plugin, &earlier());
    assert_eq!(plugin.state(&signer), FileState::PatchedEarlierIdentity);

    put(&plugin, &foreign());
    assert_eq!(reason(&plugin.state(&signer)), NOT_OURS);
}

#[test]
fn without_the_apps_copy_a_plugin_there_cannot_be_judged_and_none_is_written() {
    let dir = tempdir();
    let signer = FakeSigner::default();
    let plugin = plugin(dir.path(), None);
    assert!(!plugin.in_app());
    assert!(
        matches!(plugin.install(&signer), Outcome::Refused { reason } if reason.contains(NOT_IN_APP))
    );
    assert!(!plugin.installed.exists());
    put(&plugin, &current());
    assert!(reason(&plugin.state(&signer)).contains(NOT_IN_APP));
}

#[test]
fn an_app_copy_that_is_not_the_plugin_counts_as_none() {
    let dir = tempdir();
    let plugin = plugin(dir.path(), Some(&foreign()));
    assert!(!plugin.in_app());
}

#[test]
fn the_installed_copy_is_signed_ad_hoc_under_cuvees_identifier() {
    let dir = tempdir();
    let signer = FakeSigner::default();
    let plugin = plugin(dir.path(), Some(&current()));
    plugin.install(&signer);
    assert_eq!(
        *signer.identifiers.lock().unwrap(),
        vec![Some(IDENTIFIER.to_owned())]
    );
    assert_eq!(fs::read(&plugin.installed).unwrap(), current());
}

#[test]
fn installing_puts_a_new_file_in_place_and_leaves_the_old_one_to_whoever_has_it_open() {
    let dir = tempdir();
    let signer = FakeSigner::default();
    let plugin = plugin(dir.path(), Some(&current()));
    put(&plugin, &earlier());
    let old = fs::metadata(&plugin.installed).unwrap().ino();
    // As a game of another runner holds the plugin it loaded.
    let held = std::fs::File::open(&plugin.installed).unwrap();

    assert_eq!(plugin.install(&signer), Outcome::Patched);

    assert_ne!(fs::metadata(&plugin.installed).unwrap().ino(), old);
    let mut kept = Vec::new();
    std::io::Read::read_to_end(&mut &held, &mut kept).unwrap();
    assert_eq!(kept, earlier(), "the loaded file changed under its reader");
    assert_eq!(fs::read(&plugin.installed).unwrap(), current());
}

#[test]
fn a_failed_signature_leaves_the_place_as_it_was_and_no_copy_beside_it() {
    let dir = tempdir();
    let signer = FakeSigner {
        fail: true,
        ..FakeSigner::default()
    };
    let plugin = plugin(dir.path(), Some(&current()));
    put(&plugin, &earlier());
    assert!(matches!(plugin.install(&signer), Outcome::Failed { .. }));
    assert_eq!(fs::read(&plugin.installed).unwrap(), earlier());
    assert!(!fsx::temp_path(&plugin.installed).exists());
}

#[test]
fn removing_takes_the_folder_too_unless_something_else_is_in_it() {
    let dir = tempdir();
    let signer = FakeSigner::default();
    let plugin = plugin(dir.path(), Some(&current()));
    assert_eq!(plugin.remove(), Outcome::Unchanged);

    plugin.install(&signer);
    assert_eq!(plugin.remove(), Outcome::Removed);
    assert!(!plugin.folder().exists());

    plugin.install(&signer);
    let other = plugin.folder().join("notes.txt");
    fs::write(&other, b"the user's").unwrap();
    assert_eq!(plugin.remove(), Outcome::Removed);
    assert!(!plugin.installed.exists());
    assert_eq!(fs::read(&other).unwrap(), b"the user's");
}

#[test]
fn every_plugin_built_differently_reads_as_an_earlier_version() {
    let dir = tempdir();
    let signer = FakeSigner::default();
    let plugin = plugin(dir.path(), Some(&current()));
    put(&plugin, &plugin_named(b"another build", INSTALL_NAME));
    assert_eq!(plugin.state(&signer), FileState::PatchedEarlierIdentity);
}

/// A launcher shaped as CrossOver 26.3's: `$host` declared in a block that
/// ends before the GStreamer lines, so a line naming it does not compile.
const LAUNCHER_26: &str = "#!/usr/bin/perl\nuse warnings;\nuse strict;\nsub setup_wine_environment()\n{\n    if (1)\n    {\n        my $host = \"x86_64\";\n    }\n    my $lib64_path = \"/cx/lib64\";\n    my $gst_plugins_path = $lib64_path . \"/gstreamer-1.0\";\n    if (1)\n    {\n        $ENV{GST_PLUGIN_SYSTEM_PATH} = $gst_plugins_path;\n\n        $ENV{GST_REGISTRY} = \"/support/gstreamer-1.0-registry.x86_64.bin\";\n    }\n}\nsetup_wine_environment();\nprint $ENV{GST_PLUGIN_PATH} // \"(unset)\";\n";

/// A launcher shaped as CrossOver Preview 27's: `$host` in scope.
const LAUNCHER_27: &str = "#!/usr/bin/perl\nuse warnings;\nuse strict;\nsub setup_wine_environment()\n{\n    my $host       = \"aarch64\";\n    my $lib64_path = \"/cx/lib/$host\";\n    my $gst_plugins_path = $lib64_path . \"/gstreamer-1.0\";\n    if (1)\n    {\n        $ENV{GST_PLUGIN_SYSTEM_PATH} = $gst_plugins_path;\n\n        $ENV{GST_REGISTRY} = \"/support/gstreamer-1.0-registry.$host.bin\";\n    }\n}\nsetup_wine_environment();\nprint $ENV{GST_PLUGIN_PATH} // \"(unset)\";\n";

fn skip_without_perl() -> bool {
    let missing = !Path::new(crate::fsx::PERL).exists();
    if missing {
        eprintln!("skipped: {} is not on this Mac", crate::fsx::PERL);
    }
    missing
}

/// `launcher` with the line added, written under `dir`.
fn with_line(dir: &Path, launcher: &str) -> std::path::PathBuf {
    let reading = script::read(launcher.as_bytes(), &[&LAUNCHER_EDIT]).unwrap();
    let bytes = script::render(
        &reading.original,
        &[&LAUNCHER_EDIT],
        &[Some(script::Form::Current)],
    )
    .unwrap();
    let path = dir.join("wine");
    fs::write(&path, bytes).unwrap();
    path
}

/// Runs `script` with `HOME` and `GST_PLUGIN_PATH` as given; what it
/// printed, and anything Perl said fails the test.
fn run(script: &Path, home: Option<&str>, path: Option<&str>) -> String {
    let mut command = Command::new(crate::fsx::PERL);
    command.arg(script).env_clear();
    if let Some(home) = home {
        command.env("HOME", home);
    }
    if let Some(path) = path {
        command.env("GST_PLUGIN_PATH", path);
    }
    let output = command.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.is_empty(), "perl said: {stderr}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_line_compiles_in_both_launcher_shapes_where_one_naming_host_does_not() {
    if skip_without_perl() {
        return;
    }
    for launcher in [LAUNCHER_26, LAUNCHER_27] {
        let dir = tempdir();
        let script = with_line(dir.path(), launcher);
        PerlCheck.check(&script).unwrap();
    }
    let dir = tempdir();
    let naming_host = dir.path().join("host");
    fs::write(
        &naming_host,
        LAUNCHER_26.replace(
            "$gst_plugins_path;\n\n",
            "$gst_plugins_path;\n        $ENV{GST_PLUGIN_PATH} = \"/x/$host\";\n",
        ),
    )
    .unwrap();
    assert!(PerlCheck.check(&naming_host).is_err());
}

#[test]
fn the_line_adds_the_folder_after_any_the_bottle_set() {
    if skip_without_perl() {
        return;
    }
    let ours = format!("/home/someone/{FOLDER_IN_HOME}");
    for launcher in [LAUNCHER_26, LAUNCHER_27] {
        let dir = tempdir();
        let script = with_line(dir.path(), launcher);
        assert_eq!(run(&script, Some("/home/someone"), None), ours);
        assert_eq!(run(&script, Some("/home/someone"), Some("")), ours);
        assert_eq!(
            run(&script, Some("/home/someone"), Some("/mine")),
            format!("/mine:{ours}")
        );
        assert_eq!(run(&script, None, Some("/mine")), "/mine");
        assert_eq!(run(&script, None, None), "(unset)");
    }
}

#[test]
fn the_line_is_placed_after_the_anchor_in_both_shapes() {
    for launcher in [LAUNCHER_26, LAUNCHER_27] {
        let reading = script::read(launcher.as_bytes(), &[&LAUNCHER_EDIT]).unwrap();
        assert_eq!(reading.unplaced, vec![None]);
        let dir = tempdir();
        let text = fs::read(with_line(dir.path(), launcher)).unwrap();
        let text = String::from_utf8(text).unwrap();
        assert!(text.contains(&format!("{ANCHOR}\n{}\n", LAUNCHER_EDIT.lines[0])));
    }
}
