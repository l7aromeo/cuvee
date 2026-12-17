use super::*;

const PATH: &[u8] = b"/usr/lib/libMTLHud.dylib";

#[test]
fn the_mac_driver_is_known_by_its_file_name() {
    assert!(is_mac_driver(b"winemac.so"));
    assert!(!is_mac_driver(b"winemac.drv"));
    assert!(!is_mac_driver(b"winex11.so"));
    assert!(!is_mac_driver(b""));
}

#[test]
fn a_bundle_among_the_system_s_drivers_is_a_gpu_driver() {
    assert!(is_gpu_driver(
        b"/System/Library/Extensions/AGXMetalG16X.bundle/Contents/MacOS/AGXMetalG16X"
    ));
    assert!(is_gpu_driver(
        b"/System/Library/Extensions/AppleParavirtGPUMetalIOGPUFamily.bundle/Contents/MacOS/AppleParavirtGPUMetalIOGPUFamily"
    ));
    assert!(!is_gpu_driver(
        b"/System/Library/Frameworks/Metal.framework/Versions/A/Metal"
    ));
    assert!(!is_gpu_driver(
        b"/Library/Extensions/Other.bundle/Contents/MacOS/Other"
    ));
    assert!(!is_gpu_driver(
        b"/System/Library/Extensions/libsomething.dylib"
    ));
}

#[test]
fn the_hud_is_known_by_its_file_name_wherever_it_lies() {
    assert!(is_hud(b"/usr/lib/libMTLHud.dylib"));
    assert!(is_hud(
        b"/System/Volumes/Preboot/Cryptexes/Rosetta/usr/lib/libMTLHud.dylib"
    ));
    assert!(!is_hud(b"/usr/lib/libMTLHud.dylib.old"));
    assert!(!is_hud(b"/usr/lib/xlibMTLHud.dylib"));
}

#[test]
fn the_path_is_found_in_either_section() {
    let strings = b"MTL_HUD_ENABLED\0/usr/lib/libMTLHud.dylib\0MTL_HUD_PATH\0";
    assert_eq!(library(&[strings]).as_deref(), Some(PATH));
    let constants = b"\x01\x02\0/usr/lib/libMTLHud.dylib\0\xff";
    assert_eq!(library(&[b"nothing\0", constants]).as_deref(), Some(PATH));
}

#[test]
fn no_path_finds_none() {
    assert_eq!(library(&[b"MTL_HUD_ENABLED\0"]), None);
    assert_eq!(library(&[]), None);
}

#[test]
fn two_paths_find_none() {
    let twice: &[u8] = b"/usr/lib/libMTLHud.dylib\0/opt/libMTLHud.dylib\0";
    assert_eq!(library(&[twice]), None);
    assert_eq!(
        library(&[b"/usr/lib/libMTLHud.dylib\0", b"/usr/lib/libMTLHud.dylib\0"]),
        None
    );
}

#[test]
fn a_name_that_is_not_a_path_to_the_library_is_not_the_path() {
    assert_eq!(library(&[b"libMTLHud.dylib\0"]), None);
    assert_eq!(library(&[b"/usr/lib/libMTLHud.dylib.old\0"]), None);
    assert_eq!(library(&[b"/usr/lib/xlibMTLHud.dylib\0"]), None);
}

#[test]
fn it_loads_once_the_gpus_are_listed_when_asked_and_not_loaded() {
    assert!(loads(true, Some(b"1"), false));
    assert!(loads(true, Some(b"2"), false));
}

#[test]
fn it_leaves_the_hud_to_metal_before_the_gpus_are_listed() {
    assert!(!loads(false, Some(b"1"), false));
}

#[test]
fn it_loads_nothing_already_loaded() {
    assert!(!loads(true, Some(b"1"), true));
}

#[test]
fn it_loads_nothing_unless_the_variable_asks() {
    assert!(!loads(true, None, false));
    assert!(!loads(true, Some(b"0"), false));
    assert!(!loads(true, Some(b""), false));
}
