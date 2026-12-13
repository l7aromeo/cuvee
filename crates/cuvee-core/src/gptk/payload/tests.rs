//! Payload trees built in a temporary folder in the shape the scripts found
//! in Apple's image, with made-up file contents; one is also put into a
//! synthetic disk image. Nothing here is Apple's.

use std::os::unix::fs::symlink;

use super::*;
use crate::dmg::Attached;
use crate::dmg::testing::make_image;
use crate::testing::tempdir;

/// A verifier that accepts every framework, or refuses every one.
struct Accept;
struct Refuse;
/// A verifier that refuses only CrossArchitecture.
struct RefuseCross;

impl Verifier for Accept {
    fn verify_apple(&self, framework: &Path) -> Result<(), String> {
        assert!(
            [FRAMEWORK, CROSS_FRAMEWORK]
                .iter()
                .any(|name| framework.ends_with(Path::new(EXTERNAL).join(name)))
        );
        Ok(())
    }
}

impl Verifier for RefuseCross {
    fn verify_apple(&self, framework: &Path) -> Result<(), String> {
        if framework.ends_with(CROSS_FRAMEWORK) {
            Err("made-up refusal".into())
        } else {
            Ok(())
        }
    }
}

/// A GPTK 4.0 beta 4 payload under `root/x/lib`, with the Arm half.
fn arm_payload_tree(root: &Path, dlss: &str) -> PathBuf {
    let lib = payload_tree(root, "x", dlss);
    let cross = lib.join(EXTERNAL).join(CROSS_FRAMEWORK);
    fs::create_dir_all(cross.join("Versions/A")).unwrap();
    fs::write(cross.join("Versions/A/CrossArchitecture"), b"made-up code").unwrap();
    for (dir, extension) in [(ARM_WINDOWS_DIR, "dll"), (ARM_UNIX_DIR, "so")] {
        let folder = lib.join(WINE).join(dir);
        fs::create_dir_all(&folder).unwrap();
        for module in GPTK_4_MODULES.iter().chain([&dlss, &CROSS_MODULE]) {
            fs::write(
                folder.join(format!("{module}.{extension}")),
                module.as_bytes(),
            )
            .unwrap();
        }
    }
    lib
}

/// Records the frameworks it is asked about.
#[derive(Default)]
struct Asked(std::sync::Mutex<Vec<PathBuf>>);

impl Verifier for Asked {
    fn verify_apple(&self, framework: &Path) -> Result<(), String> {
        self.0.lock().unwrap().push(framework.to_path_buf());
        Ok(())
    }
}

#[test]
fn the_arm_half_is_recognised_whole_and_both_frameworks_checked() {
    let dir = tempdir();
    let lib = arm_payload_tree(dir.path(), NVNGX_ON_METALFX);
    let asked = Asked::default();
    let payload = Payload::open(dir.path(), &asked).unwrap();
    assert!(payload.arm && payload.nvngx_on_metalfx);
    assert_eq!(
        *asked.0.lock().unwrap(),
        [
            lib.join(EXTERNAL).join(FRAMEWORK),
            lib.join(EXTERNAL).join(CROSS_FRAMEWORK)
        ]
    );
    // Without it, only D3DMetal is asked about.
    let dir = tempdir();
    payload_tree(dir.path(), "x", NVNGX);
    let asked = Asked::default();
    assert!(!Payload::open(dir.path(), &asked).unwrap().arm);
    assert_eq!(asked.0.lock().unwrap().len(), 1);
}

#[test]
fn a_cross_architecture_apple_did_not_sign_is_refused() {
    let dir = tempdir();
    arm_payload_tree(dir.path(), NVNGX);
    assert_eq!(
        Payload::open(dir.path(), &RefuseCross).unwrap_err(),
        PayloadError::NotApple {
            framework: CROSS_FRAMEWORK,
            why: "made-up refusal".into()
        }
    );
}

#[test]
fn half_an_arm_half_is_refused() {
    for (gone, present, absent) in [
        (
            format!("{EXTERNAL}/{CROSS_FRAMEWORK}"),
            "wine/aarch64-windows",
            "external/CrossArchitecture.framework",
        ),
        (
            format!("{WINE}/{ARM_WINDOWS_DIR}"),
            "external/CrossArchitecture.framework",
            "wine/aarch64-windows",
        ),
        (
            format!("{WINE}/{ARM_UNIX_DIR}"),
            "external/CrossArchitecture.framework",
            "wine/aarch64-unix",
        ),
    ] {
        let error = refused(|root| {
            let lib = arm_payload_tree(root, NVNGX);
            fs::remove_dir_all(lib.join(&gone)).unwrap();
        });
        assert_eq!(
            error,
            PayloadError::HalfArm {
                present: present.into(),
                absent: absent.into()
            },
            "{gone}"
        );
    }
}

#[test]
fn an_arm_folder_unlike_its_release_is_refused() {
    let lacks = refused(|root| {
        let lib = arm_payload_tree(root, NVNGX);
        fs::remove_file(
            lib.join(WINE)
                .join(ARM_UNIX_DIR)
                .join("libcrossarchitecture.so"),
        )
        .unwrap();
    });
    assert_eq!(
        lacks,
        PayloadError::Lacks {
            folder: "wine/aarch64-unix".into(),
            name: "libcrossarchitecture.so".into()
        }
    );
    let unknown = refused(|root| {
        let lib = arm_payload_tree(root, NVNGX);
        fs::write(
            lib.join(WINE).join(ARM_WINDOWS_DIR).join("atidxx64.dll"),
            b"x",
        )
        .unwrap();
    });
    assert_eq!(
        unknown,
        PayloadError::Unknown {
            folder: "wine/aarch64-windows".into(),
            name: "atidxx64.dll".into()
        }
    );
    let dlss = refused(|root| {
        let lib = arm_payload_tree(root, NVNGX);
        let folder = lib.join(WINE).join(ARM_WINDOWS_DIR);
        fs::rename(
            folder.join("nvngx.dll"),
            folder.join("nvngx-on-metalfx.dll"),
        )
        .unwrap();
    });
    assert_eq!(
        dlss,
        PayloadError::Lacks {
            folder: "wine/aarch64-windows".into(),
            name: "DLSS under the same name as its other side".into()
        }
    );
}

impl Verifier for Refuse {
    fn verify_apple(&self, _: &Path) -> Result<(), String> {
        Err("made-up refusal".into())
    }
}

/// A GPTK 4.0 payload under `root/<nested>/lib`, DLSS under `dlss`.
fn payload_tree(root: &Path, nested: &str, dlss: &str) -> PathBuf {
    payload_of(root, nested, GPTK_4_MODULES, dlss)
}

/// A payload of `modules` under `root/<nested>/lib`, DLSS under `dlss`.
fn payload_of(root: &Path, nested: &str, modules: &[&str], dlss: &str) -> PathBuf {
    let lib = root.join(nested).join(LIB);
    let framework = lib.join(EXTERNAL).join(FRAMEWORK);
    fs::create_dir_all(framework.join("Versions/A")).unwrap();
    fs::write(framework.join("Versions/A/D3DMetal"), b"made-up code").unwrap();
    symlink("A", framework.join("Versions/Current")).unwrap();
    symlink("Versions/Current/D3DMetal", framework.join("D3DMetal")).unwrap();
    fs::write(lib.join(EXTERNAL).join(SHARED_LIBRARY), b"made-up library").unwrap();
    for (dir, extension) in [(WINDOWS_DIR, "dll"), (UNIX_DIR, "so")] {
        let folder = lib.join(WINE).join(dir);
        fs::create_dir_all(&folder).unwrap();
        for module in modules.iter().chain([&dlss]) {
            fs::write(
                folder.join(format!("{module}.{extension}")),
                module.as_bytes(),
            )
            .unwrap();
        }
    }
    lib
}

fn refused(build: impl FnOnce(&Path)) -> PayloadError {
    let dir = tempdir();
    build(dir.path());
    Payload::open(dir.path(), &Accept).unwrap_err()
}

/// `count` nested folders, so that `lib` below them is listed at depth
/// `count + 1`.
fn nested(count: usize) -> String {
    (0..count)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
fn a_payload_is_found_by_content_however_deep_it_sits() {
    let deepest = nested(MAX_DEPTH - 1);
    for nested in ["", "Evaluation environment/redist", &deepest] {
        let dir = tempdir();
        let lib = payload_tree(dir.path(), nested, NVNGX_ON_METALFX);
        let payload = Payload::open(dir.path(), &Accept).unwrap();
        assert_eq!(payload.external(), lib.join(EXTERNAL), "{nested}");
        assert_eq!(payload.wine(), lib.join(WINE));
        assert!(payload.nvngx_on_metalfx);
    }
}

#[test]
fn a_payload_below_the_search_depth_is_not_found() {
    let error = refused(|root| {
        payload_tree(root, &nested(MAX_DEPTH), NVNGX_ON_METALFX);
    });
    assert_eq!(error, PayloadError::Missing(EXTERNAL));
}

#[test]
fn dlss_under_its_own_name_needs_no_rename() {
    let dir = tempdir();
    payload_tree(dir.path(), "x", NVNGX);
    assert!(!Payload::open(dir.path(), &Accept).unwrap().nvngx_on_metalfx);
}

#[test]
fn a_framework_apple_did_not_sign_is_refused() {
    let dir = tempdir();
    payload_tree(dir.path(), "x", NVNGX);
    assert_eq!(
        Payload::open(dir.path(), &Refuse).unwrap_err(),
        PayloadError::NotApple {
            framework: FRAMEWORK,
            why: "made-up refusal".into()
        }
    );
}

#[test]
fn a_missing_or_doubled_folder_is_refused() {
    assert_eq!(refused(|_| {}), PayloadError::Missing(EXTERNAL));
    assert_eq!(
        refused(|root| {
            payload_tree(root, "x", NVNGX);
            fs::remove_dir_all(root.join("x/lib/wine")).unwrap();
        }),
        PayloadError::Missing(WINE)
    );
    assert_eq!(
        refused(|root| {
            payload_tree(root, "one", NVNGX);
            payload_tree(root, "two", NVNGX);
        }),
        PayloadError::Several(EXTERNAL)
    );
    assert_eq!(
        refused(|root| {
            payload_tree(root, "one", NVNGX);
            fs::create_dir_all(root.join("two/lib/wine")).unwrap();
        }),
        PayloadError::Several(WINE)
    );
    assert_eq!(
        refused(|root| {
            payload_tree(root, "one", NVNGX);
            fs::rename(root.join("one/lib/wine"), root.join("wine-elsewhere")).unwrap();
            fs::create_dir_all(root.join("two/lib")).unwrap();
            fs::rename(root.join("wine-elsewhere"), root.join("two/lib/wine")).unwrap();
        }),
        PayloadError::Apart
    );
}

#[test]
fn folders_named_alike_outside_a_lib_folder_do_not_count() {
    let dir = tempdir();
    payload_tree(dir.path(), "x", NVNGX);
    fs::create_dir_all(dir.path().join("docs/external")).unwrap();
    fs::create_dir_all(dir.path().join("wine")).unwrap();
    assert!(Payload::open(dir.path(), &Accept).is_ok());
}

#[test]
fn links_are_not_followed_in_the_search() {
    let dir = tempdir();
    payload_tree(dir.path(), "x", NVNGX);
    symlink(dir.path().join("x"), dir.path().join("loop")).unwrap();
    assert!(Payload::open(dir.path(), &Accept).is_ok());
}

#[test]
fn an_unknown_name_is_refused_naming_it() {
    let cases: [(&str, &str); 4] = [
        ("x/lib/external", "Extra.framework"),
        ("x/lib/wine", "x86_64-linux"),
        ("x/lib/wine/x86_64-windows", "d3d9.dll"),
        ("x/lib/wine/x86_64-unix", "d3d11.dll"),
    ];
    for (folder, name) in cases {
        let error = refused(|root| {
            payload_tree(root, "x", NVNGX);
            fs::write(root.join(folder).join(name), b"").unwrap();
        });
        let shown = folder.trim_start_matches("x/lib/");
        assert_eq!(
            error,
            PayloadError::Unknown {
                folder: shown.into(),
                name: name.into()
            },
            "{folder}/{name}"
        );
        assert!(error.to_string().contains(name));
    }
}

#[test]
fn a_missing_name_is_refused_naming_it() {
    let cases: [(&str, &str); 4] = [
        ("x/lib/external", SHARED_LIBRARY),
        ("x/lib/wine", UNIX_DIR),
        ("x/lib/wine/x86_64-windows", "d3d12core.dll"),
        ("x/lib/wine/x86_64-unix", "dxgi.so"),
    ];
    for (folder, name) in cases {
        let error = refused(|root| {
            payload_tree(root, "x", NVNGX);
            let path = root.join(folder).join(name);
            if path.is_dir() {
                fs::remove_dir_all(path).unwrap();
            } else {
                fs::remove_file(path).unwrap();
            }
        });
        assert_eq!(
            error,
            PayloadError::Lacks {
                folder: folder.trim_start_matches("x/lib/").into(),
                name: name.into()
            },
            "{folder}/{name}"
        );
    }
}

#[test]
fn each_known_release_s_whole_set_is_accepted() {
    for modules in MODULE_SETS {
        for dlss in [NVNGX, NVNGX_ON_METALFX] {
            let dir = tempdir();
            payload_of(dir.path(), "x", modules, dlss);
            let payload = Payload::open(dir.path(), &Accept).unwrap();
            assert_eq!(
                payload.nvngx_on_metalfx,
                dlss == NVNGX_ON_METALFX,
                "{modules:?}"
            );
        }
    }
}

#[test]
fn a_gptk_3_set_lacking_one_of_its_own_modules_names_it() {
    let error = refused(|root| {
        payload_of(root, "x", GPTK_3_MODULES, NVNGX);
        fs::remove_file(root.join("x/lib/wine/x86_64-windows/atidxx64.dll")).unwrap();
    });
    // d3d11, d3d12, dxgi and nvapi64 are in both sets: too few to tell.
    assert_eq!(
        error,
        PayloadError::NoKnownSet {
            folder: "wine/x86_64-windows".into()
        }
    );
    let error = refused(|root| {
        payload_of(root, "x", GPTK_3_MODULES, NVNGX);
        fs::remove_file(root.join("x/lib/wine/x86_64-windows/dxgi.dll")).unwrap();
    });
    assert_eq!(
        error,
        PayloadError::Lacks {
            folder: "wine/x86_64-windows".into(),
            name: "dxgi.dll".into()
        }
    );
}

#[test]
fn dlls_of_two_releases_are_refused_as_no_known_set() {
    for (modules, other) in [(GPTK_4_MODULES, "atidxx64"), (GPTK_3_MODULES, "d3d12core")] {
        let error = refused(|root| {
            payload_of(root, "x", modules, NVNGX);
            fs::write(
                root.join("x/lib/wine/x86_64-windows")
                    .join(format!("{other}.dll")),
                b"",
            )
            .unwrap();
        });
        assert_eq!(
            error,
            PayloadError::NoKnownSet {
                folder: "wine/x86_64-windows".into()
            },
            "{other}"
        );
        assert!(error.to_string().contains("no one GPTK release"));
    }
}

#[test]
fn unix_sides_of_another_release_are_refused_naming_one() {
    let error = refused(|root| {
        payload_of(root, "x", GPTK_3_MODULES, NVNGX);
        let unix = root.join("x/lib/wine/x86_64-unix");
        fs::remove_file(unix.join("atidxx64.so")).unwrap();
        fs::write(unix.join("d3d10.so"), b"").unwrap();
    });
    assert_eq!(
        error,
        PayloadError::Unknown {
            folder: "wine/x86_64-unix".into(),
            name: "d3d10.so".into()
        }
    );
}

#[test]
fn an_unknown_dll_beside_a_gptk_3_set_is_named_itself() {
    // Named after atidxx64.dll, which a check against GPTK 4.0's set would
    // name first.
    let error = refused(|root| {
        payload_of(root, "x", GPTK_3_MODULES, NVNGX);
        fs::write(root.join("x/lib/wine/x86_64-windows/dxcore.dll"), b"").unwrap();
    });
    assert_eq!(
        error,
        PayloadError::Unknown {
            folder: "wine/x86_64-windows".into(),
            name: "dxcore.dll".into()
        }
    );
}

#[test]
fn dlss_must_be_there_once_and_named_alike_on_both_sides() {
    let neither = refused(|root| {
        payload_tree(root, "x", NVNGX);
        fs::remove_file(root.join("x/lib/wine/x86_64-windows/nvngx.dll")).unwrap();
    });
    let both = refused(|root| {
        payload_tree(root, "x", NVNGX);
        fs::write(
            root.join("x/lib/wine/x86_64-windows/nvngx-on-metalfx.dll"),
            b"",
        )
        .unwrap();
    });
    for error in [neither, both] {
        assert_eq!(
            error,
            PayloadError::Lacks {
                folder: "wine/x86_64-windows".into(),
                name: "exactly one of nvngx.dll and nvngx-on-metalfx.dll".into()
            }
        );
    }
    let mixed = refused(|root| {
        payload_tree(root, "x", NVNGX);
        let unix = root.join("x/lib/wine/x86_64-unix");
        fs::rename(unix.join("nvngx.so"), unix.join("nvngx-on-metalfx.so")).unwrap();
    });
    assert_eq!(
        mixed,
        PayloadError::Lacks {
            folder: "wine/x86_64-unix".into(),
            name: "DLSS under the same name as its other side".into()
        }
    );
}

#[test]
fn finder_notes_are_ignored() {
    let dir = tempdir();
    let lib = payload_tree(dir.path(), "x", NVNGX);
    fs::write(lib.join(EXTERNAL).join(FINDER_NOTES), b"").unwrap();
    fs::write(lib.join(WINE).join(WINDOWS_DIR).join(FINDER_NOTES), b"").unwrap();
    assert!(Payload::open(dir.path(), &Accept).is_ok());
}

#[test]
fn a_folder_that_cannot_be_read_is_reported_at_the_top_and_skipped_below() {
    let dir = tempdir();
    let error = Payload::open(&dir.path().join("absent"), &Accept).unwrap_err();
    assert!(matches!(error, PayloadError::Read(_)), "{error:?}");

    payload_tree(dir.path(), "x", NVNGX);
    let locked = dir.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let result = Payload::open(dir.path(), &Accept);
    fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn an_unreadable_payload_folder_is_refused() {
    let dir = tempdir();
    let lib = payload_tree(dir.path(), "x", NVNGX);
    let wine = lib.join(WINE).join(WINDOWS_DIR);
    fs::set_permissions(&wine, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    let result = Payload::open(dir.path(), &Accept);
    fs::set_permissions(&wine, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert!(matches!(result, Err(PayloadError::Read(_))), "{result:?}");
}

#[test]
fn a_payload_is_copied_out_with_its_links_and_modes() {
    let dir = tempdir();
    let lib = payload_tree(dir.path(), "x", NVNGX);
    let dylib = lib.join(EXTERNAL).join(SHARED_LIBRARY);
    fs::set_permissions(&dylib, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let payload = Payload::open(dir.path(), &Accept).unwrap();
    let to = dir.path().join("staging");
    payload.copy_to(&to).unwrap();
    let framework = to.join(EXTERNAL).join(FRAMEWORK);
    assert_eq!(
        fs::read_link(framework.join("Versions/Current")).unwrap(),
        Path::new("A")
    );
    assert_eq!(
        fs::read(framework.join("D3DMetal")).unwrap(),
        b"made-up code"
    );
    let mode = fs::metadata(to.join(EXTERNAL).join(SHARED_LIBRARY))
        .unwrap()
        .permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o755
    );
    assert_eq!(
        fs::read(to.join(WINE).join(WINDOWS_DIR).join("nvngx.dll")).unwrap(),
        b"nvngx"
    );

    let again = payload.copy_to(&to).unwrap_err();
    assert!(matches!(again, PayloadError::Copy(_)), "{again:?}");
    let blocked = dir.path().join("file");
    fs::write(&blocked, b"").unwrap();
    let error = payload.copy_to(&blocked.join("staging")).unwrap_err();
    assert!(matches!(error, PayloadError::Copy(_)), "{error:?}");
}

#[test]
fn a_payload_is_opened_and_copied_from_an_attached_image() {
    let dir = tempdir();
    let image = make_image(dir.path(), "GPTK", |source| {
        payload_tree(source, "redist", NVNGX_ON_METALFX);
    });
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    let payload = Payload::open(attached.mount_point(), &Accept).unwrap();
    assert!(payload.nvngx_on_metalfx);
    let to = dir.path().join("staging");
    payload.copy_to(&to).unwrap();
    attached.detach().unwrap();
    assert!(
        to.join(EXTERNAL)
            .join(FRAMEWORK)
            .join("Versions/Current")
            .is_symlink()
    );
}

/// A payload with the Arm half opened from an image in `dir`, which is then
/// ejected elsewhere, as macOS or another app may while Cuvee copies.
fn opened_then_ejected(dir: &Path) -> Payload {
    let image = make_image(dir, "GPTK", |source| {
        arm_payload_tree(source, NVNGX_ON_METALFX);
    });
    let attached = Attached::attach(&image, &dir.join("mounts")).unwrap();
    let payload = Payload::open(attached.mount_point(), &Accept).unwrap();
    assert!(payload.arm);
    attached.detach().unwrap();
    payload
}

#[test]
fn opening_an_image_ejected_since_it_was_attached_says_so() {
    let dir = tempdir();
    let image = make_image(dir.path(), "GPTK", |source| {
        arm_payload_tree(source, NVNGX_ON_METALFX);
    });
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    crate::dmg::detach(attached.mount_point()).unwrap();
    assert_eq!(
        Payload::open_attached(&attached, &Accept),
        Err(PayloadError::Ejected)
    );
}

#[test]
fn an_image_still_attached_is_refused_for_what_it_holds() {
    let dir = tempdir();
    let image = make_image(dir.path(), "GPTK", |source| {
        fs::create_dir_all(source.join("lib")).unwrap();
    });
    let attached = Attached::attach(&image, &dir.path().join("mounts")).unwrap();
    assert_eq!(
        Payload::open_attached(&attached, &Accept),
        Err(PayloadError::Missing(EXTERNAL))
    );
    attached.detach().unwrap();
}

#[test]
fn copying_from_an_image_ejected_since_it_was_opened_says_so() {
    let dir = tempdir();
    let payload = opened_then_ejected(dir.path());
    assert_eq!(
        payload.copy_to(&dir.path().join("staging")),
        Err(PayloadError::Ejected)
    );
}

#[test]
fn copying_cross_architecture_from_an_image_ejected_since_it_was_opened_says_so() {
    let dir = tempdir();
    let payload = opened_then_ejected(dir.path());
    assert_eq!(
        payload.copy_cross_to(&dir.path().join("cross")),
        Err(PayloadError::Ejected)
    );
}

#[test]
fn codesign_accepts_what_apple_signed_and_nothing_re_signed() {
    let dir = tempdir();
    // A copy of a binary Apple signed, and the same one signed ad hoc.
    let apple = dir.path().join("true");
    fs::copy("/usr/bin/true", &apple).unwrap();
    assert_eq!(Codesign.verify_apple(&apple), Ok(()));
    let ad_hoc = dir.path().join("true-ad-hoc");
    fs::copy("/usr/bin/true", &ad_hoc).unwrap();
    crate::patch::Signer::sign(&Codesign, &ad_hoc, None).unwrap();
    assert!(Codesign.verify_apple(&ad_hoc).is_err());
    let unsigned = dir.path().join("plain");
    fs::write(&unsigned, b"made up").unwrap();
    assert!(Codesign.verify_apple(&unsigned).is_err());
}
