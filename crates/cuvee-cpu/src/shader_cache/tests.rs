use super::*;

/// Where the made-up code, stubs, pointers and function lie.
const TEXT: u64 = 0x7ff8_1000_0000;
const STUBS: u64 = TEXT + 0x10_0000;
const POINTERS: u64 = TEXT + 0x2000_0000;
const FUNCTION: u64 = 0x7ffc_2000_0608;

/// Memory as pieces at addresses; a read outside them fails.
#[derive(Default)]
struct Memory(Vec<(u64, Vec<u8>)>);

impl Memory {
    fn with(mut self, address: u64, bytes: &[u8]) -> Self {
        self.0.push((address, bytes.to_vec()));
        self
    }

    fn pointer(self, address: u64, value: u64) -> Self {
        self.with(address, &value.to_le_bytes())
    }

    fn read(&self, address: u64, into: &mut [u8]) -> bool {
        self.0.iter().any(|(start, bytes)| {
            let Some(from) = address.checked_sub(*start).map(|o| o as usize) else {
                return false;
            };
            let Some(found) = bytes.get(from..from + into.len()) else {
                return false;
            };
            into.copy_from_slice(found);
            true
        })
    }

    fn find(&self, code: Code, text: &[u8]) -> Result<u64, Unsupported> {
        find_pointer(code, text, TEXT, FUNCTION, |at, into| self.read(at, into))
    }
}

/// The displacement from `from` to `to`.
fn displacement(from: u64, to: u64) -> [u8; 4] {
    i32::try_from(to.wrapping_sub(from) as i64)
        .unwrap()
        .to_le_bytes()
}

/// An x86_64 branch at `at` with `opcode`, to `to`.
fn x86_64_branch(opcode: u8, at: u64, to: u64) -> Vec<u8> {
    [&[opcode][..], &displacement(at + 5, to)].concat()
}

/// An x86_64 stub at `at` that jumps through `pointer`, with the bytes of
/// the next one after it.
fn x86_64_stub_at(at: u64, pointer: u64) -> Vec<u8> {
    [
        &[0xff, 0x25][..],
        &displacement(at + 6, pointer),
        &[0xcc; 10],
    ]
    .concat()
}

/// Code that calls the stub after a few other bytes.
fn x86_64_text(opcode: u8) -> Vec<u8> {
    [
        vec![0x90; 3],
        x86_64_branch(opcode, TEXT + 3, STUBS),
        vec![0xc3],
    ]
    .concat()
}

#[test]
fn only_metals_own_limit_is_raised() {
    let limit = Limit::new(5 * 1024 * MIB).unwrap();
    assert_eq!(limit.bytes(), 5_368_709_120);
    assert_eq!(limit.instead_of(1_073_741_824), Some(5_368_709_120));
    for asked in [0, 1_073_741_823, 1_073_741_825, 5_368_709_120] {
        assert_eq!(limit.instead_of(asked), None, "{asked}");
    }
}

#[test]
fn a_limit_is_above_metals_own_and_at_most_50_gib() {
    assert_eq!(Limit::new(1_073_741_824), None);
    assert_eq!(
        Limit::new(1_073_741_825).map(Limit::bytes),
        Some(1_073_741_825)
    );
    assert_eq!(Limit::new(53_687_091_200), Some(Limit::LARGEST));
    assert_eq!(Limit::new(53_687_091_201), None);
}

#[test]
fn x86_64_calls_and_jumps_lead_to_the_pointer() {
    let memory = Memory::default()
        .with(STUBS, &x86_64_stub_at(STUBS, POINTERS))
        .pointer(POINTERS, FUNCTION);
    for opcode in [0xe8, 0xe9] {
        assert_eq!(
            memory.find(Code::X86_64, &x86_64_text(opcode)),
            Ok(POINTERS),
            "{opcode:#x}"
        );
    }
    assert_eq!(
        memory.find(Code::X86_64, &x86_64_text(0xea)),
        Err(Unsupported::NoCall)
    );
}

/// A stub before the code, reached with a negative displacement.
#[test]
fn x86_64_displacements_are_signed() {
    let stub = TEXT - 0x1000;
    let pointer = TEXT - 0x2_0000;
    let memory = Memory::default()
        .with(stub, &x86_64_stub_at(stub, pointer))
        .pointer(pointer, FUNCTION);
    assert_eq!(
        memory.find(Code::X86_64, &x86_64_branch(0xe8, TEXT, stub)),
        Ok(pointer)
    );
}

#[test]
fn a_call_to_another_function_or_to_no_stub_is_not_taken() {
    let text = x86_64_text(0xe8);
    for memory in [
        // Nothing to read at the stub.
        Memory::default().pointer(POINTERS, FUNCTION),
        // No jump through a pointer there.
        Memory::default()
            .with(STUBS, &[0x90; 16])
            .pointer(POINTERS, FUNCTION),
        // The pointer cannot be read.
        Memory::default().with(STUBS, &x86_64_stub_at(STUBS, POINTERS)),
        // It leads to another function.
        Memory::default()
            .with(STUBS, &x86_64_stub_at(STUBS, POINTERS))
            .pointer(POINTERS, FUNCTION + 1),
    ] {
        assert_eq!(memory.find(Code::X86_64, &text), Err(Unsupported::NoCall));
    }
}

#[test]
fn an_unaligned_pointer_is_not_taken() {
    let memory = Memory::default()
        .with(STUBS, &x86_64_stub_at(STUBS, POINTERS + 4))
        .pointer(POINTERS + 4, FUNCTION);
    assert_eq!(
        memory.find(Code::X86_64, &x86_64_text(0xe8)),
        Err(Unsupported::NoCall)
    );
}

/// A stub inside the code itself is a function of Metal's own.
#[test]
fn a_call_within_the_code_is_not_followed() {
    let inside = TEXT + 5;
    let mut text = x86_64_branch(0xe8, TEXT, inside);
    text.extend(x86_64_stub_at(inside, POINTERS));
    let memory = Memory::default()
        .with(TEXT, &text)
        .pointer(POINTERS, FUNCTION);
    assert_eq!(memory.find(Code::X86_64, &text), Err(Unsupported::NoCall));
}

/// The first address after the code is already outside it.
#[test]
fn a_stub_right_after_the_code_is_followed() {
    let stub = TEXT + 5;
    let memory = Memory::default()
        .with(stub, &x86_64_stub_at(stub, POINTERS))
        .pointer(POINTERS, FUNCTION);
    assert_eq!(
        memory.find(Code::X86_64, &x86_64_branch(0xe8, TEXT, stub)),
        Ok(POINTERS)
    );
}

#[test]
fn several_calls_through_one_pointer_are_one() {
    let second = STUBS + 0x40;
    let text = [
        x86_64_branch(0xe8, TEXT, STUBS),
        x86_64_branch(0xe8, TEXT + 5, STUBS),
        x86_64_branch(0xe8, TEXT + 10, second),
    ]
    .concat();
    let memory = Memory::default()
        .with(STUBS, &x86_64_stub_at(STUBS, POINTERS))
        .with(second, &x86_64_stub_at(second, POINTERS))
        .pointer(POINTERS, FUNCTION);
    assert_eq!(memory.find(Code::X86_64, &text), Ok(POINTERS));
}

#[test]
fn several_pointers_are_refused() {
    let second = STUBS + 0x40;
    let text = [
        x86_64_branch(0xe8, TEXT, STUBS),
        x86_64_branch(0xe8, TEXT + 5, second),
    ]
    .concat();
    let memory = Memory::default()
        .with(STUBS, &x86_64_stub_at(STUBS, POINTERS))
        .with(second, &x86_64_stub_at(second, POINTERS + 8))
        .pointer(POINTERS, FUNCTION)
        .pointer(POINTERS + 8, FUNCTION);
    assert_eq!(
        memory.find(Code::X86_64, &text),
        Err(Unsupported::SeveralPointers)
    );
}

/// A direct call would go round the pointer, so one is refused even where
/// another call goes through it.
#[test]
fn a_direct_call_is_refused() {
    let function = TEXT + 0x50_0000;
    let text = [
        x86_64_branch(0xe8, TEXT, STUBS),
        x86_64_branch(0xe8, TEXT + 5, function),
    ]
    .concat();
    let memory = Memory::default()
        .with(STUBS, &x86_64_stub_at(STUBS, POINTERS))
        .pointer(POINTERS, function);
    assert_eq!(
        find_pointer(Code::X86_64, &text, TEXT, function, |at, into| memory
            .read(at, into)),
        Err(Unsupported::Direct)
    );
}

#[test]
fn code_shorter_than_a_call_holds_none() {
    for code in [Code::X86_64, Code::Arm64] {
        assert_eq!(Memory::default().find(code, &[]), Err(Unsupported::NoCall));
        assert_eq!(
            Memory::default().find(code, &[0xe8, 0, 0]),
            Err(Unsupported::NoCall)
        );
    }
}

/// `words` as the bytes of arm64 code.
fn arm64(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// `bl` (or `b`, without `link`) at `at` to `to`.
fn arm64_branch(link: bool, at: u64, to: u64) -> u32 {
    let distance = (to.wrapping_sub(at) as i64 / 4) as u32 & 0x03ff_ffff;
    if link {
        0x9400_0000 | distance
    } else {
        0x1400_0000 | distance
    }
}

/// `adrp x<register>` at `at` to the page of `to`.
fn adrp_at(register: u32, at: u64, to: u64) -> u32 {
    let pages = ((to >> 12) as i64 - (at >> 12) as i64) as u32;
    0x9000_0000 | (pages & 3) << 29 | (pages >> 2 & 0x7_ffff) << 5 | register
}

/// `add x<to>, x<from>, #offset`.
fn add(to: u32, from: u32, offset: u32) -> u32 {
    0x9100_0000 | offset << 10 | from << 5 | to
}

/// `ldr x<to>, [x<from>, #offset]`.
fn ldr(to: u32, from: u32, offset: u32) -> u32 {
    0xf940_0000 | (offset / 8) << 10 | from << 5 | to
}

/// `br x<register>` and `braa x<register>, x17`.
fn br(register: u32) -> u32 {
    0xd61f_0000 | register << 5
}
fn braa(register: u32) -> u32 {
    0xd71f_0800 | register << 5 | 17
}

/// Where the arm64 pointer lies: its offset in the page takes part of it.
const ARM64_POINTER: u64 = POINTERS + 0xa20;

/// What the search answers for code that calls `stub`, whose jump goes
/// through the pointer at `pointer`.
fn find_arm64(stub: &[u32], pointer: u64) -> Result<u64, Unsupported> {
    let text = arm64(&[0xd503_201f, arm64_branch(true, TEXT + 4, STUBS)]);
    Memory::default()
        .with(STUBS, &arm64(stub))
        .pointer(pointer, FUNCTION)
        .find(Code::Arm64, &text)
}

#[test]
fn arm64_stubs_lead_to_the_pointer() {
    let adrp = adrp_at(17, STUBS, ARM64_POINTER);
    for (shape, stub) in [
        (
            "signed",
            [adrp, add(17, 17, 0xa20), ldr(16, 17, 0), braa(16)],
        ),
        (
            "split",
            [adrp, add(17, 17, 0xa00), ldr(16, 17, 0x20), br(16)],
        ),
        ("plain", [adrp, ldr(16, 17, 0xa20), br(16), 0]),
    ] {
        assert_eq!(
            find_arm64(&stub, ARM64_POINTER),
            Ok(ARM64_POINTER),
            "{shape}"
        );
    }
}

#[test]
fn arm64_pages_are_found_in_both_directions() {
    for pointer in [
        STUBS + 0x1000,
        STUBS + 0x2000,
        STUBS + 0x3000,
        STUBS + 0x7fff_f000,
        STUBS - 0x1000,
        STUBS - 0x8000_0000,
    ] {
        let stub = [adrp_at(17, STUBS, pointer), ldr(16, 17, 0), br(16), 0];
        assert_eq!(find_arm64(&stub, pointer), Ok(pointer), "{pointer:#x}");
    }
}

/// The page is counted from the stub's own page, not from the stub.
#[test]
fn arm64_stubs_lie_anywhere_in_their_page() {
    let stub = STUBS + 0xff4;
    let text = arm64(&[arm64_branch(true, TEXT, stub)]);
    let code = [
        adrp_at(17, stub, ARM64_POINTER),
        ldr(16, 17, 0xa20),
        br(16),
        0,
    ];
    let memory = Memory::default()
        .with(stub, &arm64(&code))
        .pointer(ARM64_POINTER, FUNCTION);
    assert_eq!(memory.find(Code::Arm64, &text), Ok(ARM64_POINTER));
}

#[test]
fn arm64_branches_reach_both_ways_with_and_without_link() {
    for link in [true, false] {
        for stub in [TEXT - 0x800, TEXT + 0x7f_0000, TEXT - 0x800_0000] {
            let text = arm64(&[arm64_branch(link, TEXT, stub)]);
            let code = [
                adrp_at(17, stub, ARM64_POINTER),
                ldr(16, 17, 0xa20),
                br(16),
                0,
            ];
            let memory = Memory::default()
                .with(stub, &arm64(&code))
                .pointer(ARM64_POINTER, FUNCTION);
            assert_eq!(
                memory.find(Code::Arm64, &text),
                Ok(ARM64_POINTER),
                "{link} {stub:#x}"
            );
        }
    }
}

#[test]
fn arm64_code_that_is_no_stub_is_not_taken() {
    let adrp = adrp_at(17, STUBS, ARM64_POINTER);
    let nop = 0xd503_201f;
    for (what, stub) in [
        ("no adrp", [nop, ldr(16, 17, 0xa20), br(16), 0]),
        ("no ldr", [adrp, nop, br(16), 0]),
        (
            "ldr from another register",
            [adrp, ldr(16, 15, 0xa20), br(16), 0],
        ),
        (
            "add from another register",
            [adrp, add(17, 15, 0xa20), ldr(16, 17, 0), br(16)],
        ),
        (
            "ldr from another register than add's",
            [adrp, add(15, 17, 0xa20), ldr(16, 17, 0), br(16)],
        ),
        ("no jump", [adrp, ldr(16, 17, 0xa20), nop, 0]),
        (
            "jump to another register",
            [adrp, ldr(16, 17, 0xa20), br(15), 0],
        ),
        (
            "signed jump to another register",
            [adrp, add(17, 17, 0xa20), ldr(16, 17, 0), braa(15)],
        ),
    ] {
        assert_eq!(
            find_arm64(&stub, ARM64_POINTER),
            Err(Unsupported::NoCall),
            "{what}"
        );
    }
}

/// Whole addresses are compared: a signature in the high bits is no match,
/// as a changed pointer would then fail Metal's check of it.
#[test]
fn a_signed_pointer_is_not_taken() {
    let stub = [
        adrp_at(17, STUBS, ARM64_POINTER),
        ldr(16, 17, 0xa20),
        br(16),
        0,
    ];
    let text = arm64(&[arm64_branch(true, TEXT, STUBS)]);
    let memory = Memory::default()
        .with(STUBS, &arm64(&stub))
        .pointer(ARM64_POINTER, FUNCTION | 0x2a << 48);
    assert_eq!(memory.find(Code::Arm64, &text), Err(Unsupported::NoCall));
}

/// D3DMetal's folder for Metal's cache, as its strings give it.
const D3DMETAL_FOLDER: &[u8] = b"%s/d3dm/%s/shaders.cache/";

/// The folder D3DMetal's format gives, or `None` when it is refused.
fn folder(format: &[u8]) -> Option<Folder> {
    Folder::parse(format)
}

#[test]
fn d3dmetal_s_format_is_a_folder() {
    let found = folder(D3DMETAL_FOLDER);
    assert_eq!(found.as_ref().map(Folder::format), Some(D3DMETAL_FOLDER));
}

#[test]
fn a_format_not_shaped_as_d3dmetal_s_is_refused() {
    for format in [
        &b""[..],
        b"%s",
        b"%s/d3dm/shaders.cache/",
        b"%s/d3dm/%s/%s/shaders.cache/",
        b"%d/d3dm/%s/shaders.cache/",
        b"%s/d3dm/%s/shaders.cache/%%",
        b"/d3dm/%s/%s/shaders.cache/",
        b"%s/d3dm/%s/shaders.cache",
        b"%s/d3dm/%s/other/",
        b"%s/d 3dm/%s/shaders.cache/",
        b"%s/d3dm/%s/shaders.cache/\n",
        b"%s/d3dm/%s\0/shaders.cache/",
        b"%s/d3dm/%s/shaders.cach\xc3\xa9/",
    ] {
        assert_eq!(
            folder(format),
            None,
            "{:?}",
            String::from_utf8_lossy(format)
        );
    }
}

/// The user's cache folder as `confstr` gives it, with its last slash.
const CACHE: &[u8] = b"/var/folders/ab/cd/C/";

#[test]
fn the_folder_is_the_cache_folder_then_the_program_s_name() {
    let path = folder(D3DMETAL_FOLDER).and_then(|f| f.path(CACHE, b"Game.exe"));
    assert_eq!(
        path.as_deref(),
        Some(&b"/var/folders/ab/cd/C/d3dm/Game.exe/shaders.cache/"[..])
    );
}

#[test]
fn a_cache_folder_without_its_last_slash_gives_the_same_folder() {
    let format = folder(D3DMETAL_FOLDER);
    let with = format.as_ref().and_then(|f| f.path(CACHE, b"Game.exe"));
    let without = format.and_then(|f| f.path(b"/var/folders/ab/cd/C", b"Game.exe"));
    assert!(with.is_some());
    assert_eq!(with, without);
}

#[test]
fn a_name_or_cache_folder_that_would_leave_the_folder_gives_none() {
    let format = folder(D3DMETAL_FOLDER);
    assert!(format.is_some());
    for (cache, program) in [
        (CACHE, &b""[..]),
        (CACHE, b"."),
        (CACHE, b".."),
        (CACHE, b"sub/Game.exe"),
        (CACHE, b"Game\0.exe"),
        (&b""[..], b"Game.exe"),
        (b"/", b"Game.exe"),
        (b"var/folders/C/", b"Game.exe"),
        (b"/var/fol\0ders/C/", b"Game.exe"),
    ] {
        assert_eq!(
            format.as_ref().and_then(|f| f.path(cache, program)),
            None,
            "{:?} {:?}",
            String::from_utf8_lossy(cache),
            String::from_utf8_lossy(program)
        );
    }
}

#[test]
fn the_folder_is_set_before_wine_s_mac_driver_only_where_d3dmetal_runs() {
    assert!(sets_folder(b"winemac.so", Some(b"d3dmetal")));
    assert!(is_mac_driver(b"winemac.so"));
    for image in [&b"win32u.so"[..], b"winemac.so.bak", b"Metal", b""] {
        assert!(!is_mac_driver(image), "{}", String::from_utf8_lossy(image));
    }
    for (image, backend) in [
        (&b"winemac.so"[..], None),
        (b"winemac.so", Some(&b"dxmt"[..])),
        (b"winemac.so", Some(b"D3DMetal")),
        (b"winemac.so", Some(b"d3dmetal ")),
        (b"winemac.so", Some(b"")),
        (b"win32u.so", Some(b"d3dmetal")),
        (b"winemac.so.bak", Some(b"d3dmetal")),
        (b"Metal", Some(b"d3dmetal")),
    ] {
        assert!(
            !sets_folder(image, backend),
            "{:?} {:?}",
            String::from_utf8_lossy(image),
            backend.map(String::from_utf8_lossy)
        );
    }
}
