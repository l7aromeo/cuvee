//! The switches that share `ntdll.so` and Cuvee's library, on made-up
//! files in temporary folders.

use std::fs;

use super::harness::{Install, RefusesOne, put};
use super::testing::{current, d3dmetal, d3dmetal_of, library, library_named};
use super::*;
use crate::macho::testing::{for_cpu, universal};
use crate::macho::{HEADER_LEN, Image};
use crate::ntdll::testing::{hide_as_released, shipped_26, shipped_for, with_room};
use crate::report::Summary;
use crate::runner::Arch::{Arm, Intel};
use crate::shader_cache::ShaderCacheSize;

/// The switches that edit `ntdll.so`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Switch {
    Wineloader,
    Cpu,
    Shader,
    RayTracing,
    FrameGeneration,
}

/// Every order in which each of `switches` goes on once and then off once.
fn orders(switches: &[Switch]) -> Vec<Vec<(Switch, bool)>> {
    fn go(
        left: &[(Switch, usize)],
        so_far: &mut Vec<(Switch, bool)>,
        all: &mut Vec<Vec<(Switch, bool)>>,
    ) {
        if left.iter().all(|(_, turns)| *turns == 0) {
            all.push(so_far.clone());
        }
        for (i, &(switch, turns)) in left.iter().enumerate().filter(|(_, l)| l.1 > 0) {
            let mut next = left.to_vec();
            next[i].1 -= 1;
            so_far.push((switch, turns == 2));
            go(&next, so_far, all);
            so_far.pop();
        }
    }
    let mut all = Vec::new();
    let left: Vec<_> = switches.iter().map(|&s| (s, 2)).collect();
    go(&left, &mut Vec::new(), &mut all);
    all
}

/// What `ntdll.so` holds with WINELOADER hidden, the CPU switch on and the
/// library loaded, or not, put together from `original` by hand rather than
/// by the code under test.
fn built(original: &[u8], arch: Arch, hidden: bool, cpu: bool, loaded: bool) -> Vec<u8> {
    let mut out = original.to_vec();
    if hidden {
        let name = b"\0WINELOADER\0";
        let at = out.windows(name.len()).position(|w| w == name).unwrap();
        out[at + 1] = b'X';
    }
    if cpu {
        let text = Image::parse(original).unwrap().sections[0].offset as usize;
        let (layout, found) = crate::rosetta_cpu::sites::layouts()
            .into_iter()
            .find_map(|l| l.find(&original[text..], text).ok().map(|f| (l, f)))
            .unwrap();
        for (site, found) in layout.sites.iter().zip(found) {
            let range = found.offset..found.offset + site.len();
            let patched = site.form.patch(&original[range.clone()]).unwrap();
            out[range].copy_from_slice(&patched);
        }
    }
    if cpu || loaded {
        let (name, size): (&[u8], u32) = match arch {
            Intel => (b"@loader_path/cuvee.dylib", 56),
            Arm => (b"@loader_path/cv", 40),
        };
        let read = |at: usize| u32::from_le_bytes(original[at..at + 4].try_into().unwrap());
        let (count, commands) = (read(16), read(20));
        let at = HEADER_LEN + commands as usize;
        for (i, value) in [0x8000_0018, size, 24, 2, 0, 0].into_iter().enumerate() {
            out[at + i * 4..at + i * 4 + 4].copy_from_slice(&u32::to_le_bytes(value));
        }
        out[at + 24..at + 24 + name.len()].copy_from_slice(name);
        out[16..20].copy_from_slice(&(count + 1).to_le_bytes());
        out[20..24].copy_from_slice(&(commands + size).to_le_bytes());
    }
    out
}

/// The settings with each switch on or off; none with all of them off.
fn settings(cpu: bool, shader: bool, ray_tracing: bool, frames: bool) -> Option<String> {
    let sha256 = crate::digest::sha256_hex(&d3dmetal());
    let text = [
        ("cpu_features=on\n".to_owned(), cpu),
        ("shader_cache_mib=20480\n".to_owned(), shader),
        (format!("d3dmetal={sha256}\n"), ray_tracing || frames),
        ("ray_tracing=on\n".to_owned(), ray_tracing),
        ("frame_generation=paced\n".to_owned(), frames),
    ]
    .into_iter()
    .filter_map(|(line, on)| on.then_some(line))
    .collect::<String>();
    (!text.is_empty()).then_some(text)
}

/// The state a switch reads as.
fn reads(on: bool) -> Summary {
    if on {
        Summary::Patched
    } else {
        Summary::Original
    }
}

/// Every order of turning `switches` on and off on `intel`, a CrossOver's
/// `ntdll.so`, and on CrossOver Preview's arm64 one: after every step each
/// file is, byte for byte, what building it from the original gives, each
/// switch reads as it was set, the original is kept as shipped, and the
/// last step leaves the install as it shipped.
fn composes_in_every_order(switches: [Switch; 3], intel: &[u8]) {
    use Switch::{Cpu, FrameGeneration, RayTracing, Shader, Wineloader};
    let orders = orders(&switches);
    assert_eq!(orders.len(), 90);
    for order in &orders {
        let install = Install::new();
        put(&install.files.intel.ntdll.installed, intel);
        let (mut hidden, mut cpu, mut shader) = (false, false, false);
        let (mut ray_tracing, mut frames) = (false, false);
        for &(switch, on) in order {
            match switch {
                Wineloader => {
                    hidden = on;
                    install.set_hidden(Intel, on);
                    install.set_hidden(Arm, on);
                }
                Cpu => {
                    cpu = on;
                    assert_eq!(install.set_cpu(on).summary, reads(on));
                }
                Shader => {
                    shader = on;
                    let size = on.then_some(ShaderCacheSize::Gb20);
                    assert_eq!(install.set_shader(size).summary, reads(on));
                }
                RayTracing => {
                    ray_tracing = on;
                    assert_eq!(install.set_ray_tracing(on).summary, reads(on));
                }
                FrameGeneration => {
                    frames = on;
                    assert_eq!(install.set_frame_generation(on).summary, reads(on));
                }
            }
            let at = format!("{order:?} after {switch:?} {on}");
            for (arch, original, cpu) in [(Intel, intel, cpu), (Arm, &shipped_for(Arm)[..], false)]
            {
                let [ntdll, library, _] = install.held(arch);
                let front = ray_tracing || frames;
                let loaded = cpu || shader || front;
                assert_eq!(
                    ntdll,
                    Some(built(original, arch, hidden, cpu, loaded)),
                    "{at}, {arch:?}"
                );
                assert_eq!(library, loaded.then(|| current(arch)), "{at}");
                assert_eq!(install.held_d3dmetal(arch), front.then(d3dmetal), "{at}");
                assert_eq!(
                    install.settings(arch),
                    settings(cpu, shader, ray_tracing, frames),
                    "{at}"
                );
                let keep = fs::read(&install.folder(arch).ntdll.keep).ok();
                assert!(keep.is_none_or(|k| k == original), "{at}");
            }
            assert_eq!(install.cpu().summary, reads(cpu), "{at}");
            assert_eq!(install.shader().report.summary, reads(shader), "{at}");
            assert_eq!(
                install.ray_tracing().report.summary,
                reads(ray_tracing),
                "{at}"
            );
            assert_eq!(
                install.frame_generation().front.report.summary,
                reads(frames),
                "{at}"
            );
            assert_eq!(
                install.shader().size,
                shader.then_some(ShaderCacheSize::Gb20)
            );
            let wineloader = install
                .files
                .intel
                .ntdll
                .status(Part::Wineloader, &install.signer);
            assert_eq!(wineloader.after == FileState::Patched, hidden, "{at}");
        }
        assert_eq!(install.held(Intel), [Some(intel.to_vec()), None, None]);
        assert_eq!(install.held(Arm), [Some(shipped_for(Arm)), None, None]);
    }
}

#[test]
fn the_switches_that_edit_ntdll_compose_in_every_order() {
    use Switch::{Cpu, Shader, Wineloader};
    composes_in_every_order([Wineloader, Cpu, Shader], &shipped_for(Intel));
}

#[test]
fn they_compose_in_crossover_26_s_ntdll_too() {
    use Switch::{Cpu, Shader, Wineloader};
    composes_in_every_order([Wineloader, Cpu, Shader], &shipped_26());
}

#[test]
fn the_switches_that_share_the_library_compose_in_every_order() {
    use Switch::{Cpu, RayTracing, Shader};
    composes_in_every_order([Cpu, Shader, RayTracing], &shipped_for(Intel));
}

#[test]
fn the_switches_in_front_of_d3dmetal_compose_with_another_in_every_order() {
    use Switch::{FrameGeneration, RayTracing, Shader};
    composes_in_every_order([Shader, RayTracing, FrameGeneration], &shipped_for(Intel));
}

/// WINELOADER hidden by a released Cuvee, which wrote the arm64 file as
/// one no other switch edits: it reads as hidden, shows again, and takes
/// the shader switch, and both turn off in either order.
#[test]
fn files_a_released_cuvee_hid_take_every_switch_and_go_back() {
    use Switch::{Shader, Wineloader};
    let steps: [&[(Switch, bool)]; 3] = [
        &[(Wineloader, false)],
        &[(Shader, true), (Wineloader, false), (Shader, false)],
        &[(Shader, true), (Shader, false), (Wineloader, false)],
    ];
    // Signing changes the signature's last byte, so the file differs from
    // its kept original there too, as after codesign.
    let unsigned = |data: &[u8]| data[..data.len() - 1].to_vec();
    for steps in steps {
        let mut install = Install::new();
        install.signer.restamps = true;
        let (mut hidden, mut shader) = (true, false);
        for arch in [Intel, Arm] {
            let ntdll = &install.folder(arch).ntdll;
            let did = hide_as_released(ntdll, &install.signer);
            assert_eq!(did.outcome, Outcome::Patched, "{did:?}");
            assert_eq!(fs::read(&ntdll.keep).unwrap(), shipped_for(arch));
            assert_ne!(
                fs::read(&ntdll.installed).unwrap(),
                built(&shipped_for(arch), arch, true, false, false),
                "signing left the file as it was"
            );
        }
        for step in std::iter::once(None).chain(steps.iter().map(Some)) {
            match step {
                None => {}
                Some(&(Wineloader, on)) => {
                    hidden = on;
                    install.set_hidden(Intel, on);
                    install.set_hidden(Arm, on);
                }
                Some(&(_, on)) => {
                    shader = on;
                    install.set_shader(on.then_some(ShaderCacheSize::Gb20));
                }
            }
            let at = format!("{steps:?} after {step:?}");
            for arch in [Intel, Arm] {
                let ntdll = &install.folder(arch).ntdll;
                let original = shipped_for(arch);
                assert_eq!(
                    unsigned(&fs::read(&ntdll.installed).unwrap()),
                    unsigned(&built(&original, arch, hidden, false, shader)),
                    "{at}, {arch:?}"
                );
                assert_eq!(fs::read(&ntdll.keep).unwrap(), original, "{at}");
                let state = ntdll.status(Part::Wineloader, &install.signer).after;
                let reads = match hidden {
                    true => FileState::Patched,
                    false => FileState::Original,
                };
                assert_eq!(state, reads, "{at}, {arch:?}");
            }
            assert_eq!(install.shader().report.summary, reads(shader), "{at}");
        }
        for arch in [Intel, Arm] {
            let held = install.held(arch);
            assert_eq!(held, [Some(shipped_for(arch)), None, None], "{steps:?}");
        }
    }
}

/// A file of one switch lost or changed by hand, with every one on: turning
/// them off in any order still leaves nothing behind.
#[test]
fn nothing_is_left_behind_however_the_files_were_found() {
    use Switch::{Cpu, FrameGeneration, RayTracing, Shader};
    type Change = fn(&Install, &Folder);
    let changes: [(&str, Change); 7] = [
        ("as left", |_, _| {}),
        ("no settings", |_, f| fs::remove_file(&f.settings).unwrap()),
        ("no library", |_, f| fs::remove_file(&f.library).unwrap()),
        ("no file to open D3DMetal through", |_, f| {
            fs::remove_file(&f.d3dmetal).unwrap();
        }),
        ("neither that nor settings", |_, f| {
            fs::remove_file(&f.d3dmetal).unwrap();
            fs::remove_file(&f.settings).unwrap();
        }),
        ("ntdll.so as shipped", |_, f| {
            put(&f.ntdll.installed, &shipped_for(f.arch()));
        }),
        ("ntdll.so loading it alone", |i, f| {
            let original = shipped_for(f.arch());
            let only = built(&original, f.arch(), false, false, true);
            put(&f.ntdll.installed, &only);
            i.sign(&f.ntdll.installed);
        }),
    ];
    let orders = [
        [Cpu, Shader, RayTracing, FrameGeneration],
        [Cpu, RayTracing, FrameGeneration, Shader],
        [Shader, Cpu, FrameGeneration, RayTracing],
        [Shader, FrameGeneration, RayTracing, Cpu],
        [RayTracing, Cpu, Shader, FrameGeneration],
        [FrameGeneration, RayTracing, Shader, Cpu],
    ];
    for (name, change) in changes {
        for order in orders {
            let install = Install::new();
            install.set_cpu(true);
            install.set_shader(Some(ShaderCacheSize::Gb5));
            install.set_ray_tracing(true);
            install.set_frame_generation(true);
            for arch in [Intel, Arm] {
                change(&install, install.folder(arch));
            }
            for switch in order {
                match switch {
                    Cpu => install.set_cpu(false),
                    Shader => install.set_shader(None),
                    FrameGeneration => install.set_frame_generation(false),
                    _ => install.set_ray_tracing(false),
                };
            }
            for arch in [Intel, Arm] {
                assert_eq!(
                    install.held(arch),
                    [Some(shipped_for(arch)), None, None],
                    "{name}, {order:?}"
                );
                assert_eq!(install.held_d3dmetal(arch), None, "{name}, {order:?}");
            }
            assert_eq!(install.cpu().summary, Summary::Original, "{name}");
            assert_eq!(install.shader().report.summary, Summary::Original);
            assert_eq!(install.ray_tracing().report.summary, Summary::Original);
            let frames = install.frame_generation().front.report.summary;
            assert_eq!(frames, Summary::Original);
        }
    }
}

/// The CPU switch is on, its line lost: whichever way another switch goes,
/// the library stays and the line is written again.
#[test]
fn another_switch_writes_the_cpu_switch_s_lost_line_again() {
    type Change = fn(&Install, bool) -> Report;
    let shader: Change = |i, on| i.set_shader(on.then_some(ShaderCacheSize::Gb20));
    let ray_tracing: Change = |i, on| i.set_ray_tracing(on);
    let frames: Change = |i, on| i.set_frame_generation(on);
    for (name, set, own) in [
        ("shader cache", shader, settings(false, true, false, false)),
        (
            "ray tracing",
            ray_tracing,
            settings(false, false, true, false),
        ),
        (
            "frame generation",
            frames,
            settings(false, false, false, true),
        ),
    ] {
        let own = own.unwrap();
        for on in [true, false] {
            let install = Install::new();
            install.set_cpu(true);
            if on {
                fs::remove_file(&install.files.intel.settings).unwrap();
            } else {
                set(&install, true);
                put(&install.files.intel.settings, own.as_bytes());
            }
            set(&install, on);
            let cpu = settings(true, false, false, false).unwrap();
            let now = if on { cpu + &own } else { cpu };
            assert_eq!(install.settings(Intel), Some(now), "{name}, {on}");
            assert_eq!(install.held(Intel)[1], Some(current(Intel)), "{name}, {on}");
            assert_eq!(install.cpu().summary, Summary::Patched, "{name}, {on}");
        }
    }
}

/// An update replaced `ntdll.so` under a switch that is on: one that only
/// lacks room loads nothing and lets the files beside it go, and one that
/// is no binary is said to be unknown.
#[test]
fn a_replaced_ntdll_reads_as_what_it_holds_of_the_switch() {
    type Set = fn(&Install, bool) -> Report;
    let shader: Set = |i, on| i.set_shader(on.then_some(ShaderCacheSize::Gb5));
    let ray_tracing: Set = |i, on| i.set_ray_tracing(on);
    let no_room = with_room(&shipped_for(Intel), 39);
    let frames: Set = |i, on| i.set_frame_generation(on);
    for set in [shader, ray_tracing, frames] {
        for (ntdll, known) in [(&no_room[..], true), (b"a note", false)] {
            let install = Install::without_arm();
            set(&install, true);
            put(&install.files.intel.ntdll.installed, ntdll);
            let with_library = install.held(Intel);
            let report = set(&install, false);
            let before = &report.files[0].before;
            assert_eq!(*before == FileState::Original, known, "{report:#?}");
            assert_eq!(
                matches!(before, FileState::Unrecognised { .. }),
                !known,
                "{report:#?}"
            );
            assert_eq!(install.settings(Intel).is_none(), known, "{report:#?}");
            let left = if known {
                [Some(ntdll.to_vec()), None, None]
            } else {
                with_library
            };
            assert_eq!(install.held(Intel), left, "{report:#?}");
        }
    }
}

#[test]
fn a_switch_that_fails_leaves_the_other_as_it_was() {
    for cpu_on in [true, false] {
        let install = Install::new();
        if cpu_on {
            install.set_cpu(true);
        } else {
            install.set_shader(Some(ShaderCacheSize::Gb5));
        }
        // An earlier library, so the change writes every file.
        put(&install.files.intel.library, &testing::earlier(Intel));
        let before = install.held(Intel);
        let signer = RefusesOne {
            inner: &install.signer,
            refuse: "ntdll",
        };
        // The unsigned ntdll.so makes both switches write it.
        install.signer.contents.lock().unwrap().clear();
        let limits = crate::shader_cache::probe::Limits::new(&install.mac);
        let failed = if cpu_on {
            let size = Some(ShaderCacheSize::Gb5);
            crate::shader_cache::set(&install.files, size, &limits, &signer).files[0].clone()
        } else {
            crate::rosetta_cpu::set(&install.files.intel, true, &signer).files[0].clone()
        };
        assert!(
            matches!(failed.outcome, Outcome::Failed { .. }),
            "{failed:#?}"
        );
        assert_eq!(install.held(Intel), before, "CPU switch on: {cpu_on}");
    }
}

#[test]
fn settings_that_cannot_be_written_stop_the_change_before_anything_else() {
    use std::os::unix::fs::PermissionsExt;
    let install = Install::new();
    let dir = install.files.intel.settings.parent().unwrap().to_owned();
    let before = install.snapshot();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let report = install.set_cpu(true);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(&report.files[2].outcome, Outcome::Failed { reason } if reason.ends_with("nothing was changed")),
        "{report:#?}"
    );
    assert_eq!(report.files[0].outcome, Outcome::Unchanged);
    assert_eq!(report.files[1].outcome, Outcome::Unchanged);
    assert_eq!(install.snapshot(), before);
}

#[test]
fn settings_that_cannot_be_read_stop_either_switch() {
    let install = Install::new();
    fs::create_dir(&install.files.intel.settings).unwrap();
    let cpu = install.set_cpu(true);
    assert!(
        matches!(&cpu.files[2].outcome, Outcome::Refused { reason } if reason.contains("could not be read")),
        "{cpu:#?}"
    );
    assert!(matches!(cpu.files[2].after, FileState::Unrecognised { .. }));
    install.set_shader(Some(ShaderCacheSize::Gb5));
    assert_eq!(
        install.held(Intel),
        [Some(shipped_for(Intel)), None, None],
        "Intel bottles are left out"
    );
    assert_eq!(
        install.settings(Arm).as_deref(),
        Some("shader_cache_mib=5120\n")
    );
}

/// `data`, a library built here, as codesign leaves it signed under
/// `identifier`: a signature blob of its own length ending the file, and
/// __LINKEDIT and the signature command grown to hold it.
fn signed_as(data: &[u8], identifier: &str) -> Vec<u8> {
    let read = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let blob = [b"made-up signature for ".as_slice(), identifier.as_bytes()].concat();
    let mut out = data.to_vec();
    let mut at = HEADER_LEN;
    for _ in 0..read(16) {
        let (cmd, size) = (read(at), read(at + 4) as usize);
        if cmd == 0x19 && &data[at + 8..at + 18] == b"__LINKEDIT" {
            for field in [at + 32, at + 48] {
                out[field..field + 8].copy_from_slice(&(blob.len() as u64).to_le_bytes());
            }
        }
        if cmd == crate::macho::LC_CODE_SIGNATURE {
            out[at + 12..at + 16].copy_from_slice(&(blob.len() as u32).to_le_bytes());
        }
        at += size;
    }
    out.extend(&blob);
    out
}

#[test]
fn a_library_signed_under_another_identifier_than_the_apps_is_the_same_build() {
    let install = Install::new();
    let folder = &install.files.intel;
    let bundled = folder.bundled.clone().unwrap();
    // The app signs its copy as "cuvee-<hash>"; the engine signs the
    // installed one as "cuvee", so the two signatures differ in length.
    put(
        &bundled,
        &signed_as(&current(Intel), "cuvee-0123456789abcdef"),
    );
    put(&folder.library, &signed_as(&current(Intel), "cuvee"));
    install.sign(&folder.library);
    assert_eq!(folder.library().state(&install.signer), FileState::Patched);
    // A library whose code differs is another build, signed alike or not.
    let mut other = signed_as(&current(Intel), "cuvee");
    let code = Image::parse(&other).unwrap().sections[0].offset as usize;
    other[code] ^= 1;
    put(&folder.library, &other);
    assert_eq!(
        folder.library().state(&install.signer),
        FileState::PatchedEarlierIdentity
    );
}

#[test]
fn only_a_dylib_for_its_processor_and_name_is_a_folders_library() {
    let install = Install::new();
    let is_library = |data: &[u8], arch| install.folder(arch).library().is_in(data);
    let mut program = library(Intel, &[0xc3]);
    program[12..16].copy_from_slice(&2_u32.to_le_bytes());
    for (data, intel, arm) in [
        (library(Intel, &[0xc3]), true, false),
        (library(Arm, &[0xc3]), false, true),
        // Each other's name.
        (library_named(&[0xc3], library_name(Arm)), false, false),
        (library_named(&[0xc3], "@loader_path/cuvee"), false, false),
        // A universal file, though of its processor alone.
        (universal(&[library(Intel, &[0xc3])]), false, false),
        (program, false, false),
        (shipped_for(Intel), false, false),
        (b"no library".to_vec(), false, false),
    ] {
        assert_eq!(is_library(&data, Intel), intel);
        assert_eq!(is_library(&data, Arm), arm);
    }
}

#[test]
fn only_a_dylib_for_both_processors_under_its_name_is_the_one_for_d3dmetal() {
    let install = Install::new();
    let slice = |name, cpu| for_cpu(library_named(&[0xc3], name), cpu);
    let own = |cpu| slice(D3DMETAL_NAME, cpu);
    let other = |cpu| slice("@loader_path/cuvee.dylib", cpu);
    let (intel, arm) = (CPU_TYPE_X86_64, CPU_TYPE_ARM64);
    for (data, is) in [
        (d3dmetal_of(&[0xc3]), true),
        (universal(&[own(arm), own(intel)]), true),
        (own(intel), false),
        (universal(&[own(intel)]), false),
        (universal(&[own(intel), own(intel)]), false),
        (universal(&[own(intel), own(arm), own(arm)]), false),
        (universal(&[own(intel), other(arm)]), false),
        (universal(&[other(intel), own(arm)]), false),
    ] {
        assert_eq!(install.files.arm.d3dmetal().is_in(&data), is);
    }
}
