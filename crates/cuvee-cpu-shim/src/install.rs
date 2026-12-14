//! What the library does when `ntdll.so` loads it, before Wine's own code
//! runs: announce the features, put the handler and the hooks in place.

use std::ffi::{CStr, c_char};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use cuvee_cpu::cpuid::{self, IDENTIFYING_LEAVES, Row, TABLE_BYTES, TABLE_COUNT};
use cuvee_cpu::memory::{PAGE_SIZE, Protection};
use cuvee_cpu::service::{self, THUNK_LEN};

use crate::darwin::{self, LoadCommand, Nlist, Section, SegmentCommand};
use crate::{handler, hooks, state};

/// The kernel's page size on Apple silicon. Rosetta's tables sit in its
/// runtime's text, whose pages can be made writable only whole.
const KERNEL_PAGE: u64 = 0x4000;

/// The file Rosetta's runtime, and so its CPUID tables, is mapped from.
const ROSETTA_RUNTIME: &[u8] = b"/libRosettaRuntime";

/// The library `cuvee.dylib` is loaded by.
const NTDLL: &[u8] = b"/ntdll.so";

/// `CUVEE_CPU_TRACE` set: say what was installed, and the counts at exit.
static TRACE: AtomicBool = AtomicBool::new(false);

/// The constructor dyld runs once `ntdll.so` and this library are bound,
/// before `ntdll.so`'s own initialisers.
#[used]
// SAFETY: __mod_init_func holds pointers to `extern "C" fn()` that dyld calls
// once at load; this is one.
#[unsafe(link_section = "__DATA,__mod_init_func")]
static CONSTRUCTOR: extern "C" fn() = constructor;

extern "C" fn constructor() {
    // A panic must not print from inside Wine; with panic = "abort" the
    // process then ends.
    std::panic::set_hook(Box::new(|_| {}));
    TRACE.store(
        std::env::var_os("CUVEE_CPU_TRACE").is_some(),
        Ordering::Relaxed,
    );
    cuvee_cpu::insn::prepare();
    state::keep_spare_slots();
    state::reserve_for_threads();
    let features = announce_features();
    let ntdll = find_ntdll();
    let (imports, services) = match ntdll {
        Some(image) => (rebind_imports(image), hook_services(image)),
        None => (0, 0),
    };
    if TRACE.load(Ordering::Relaxed) {
        eprintln!(
            "cuvee: features {features}, ntdll.so {}, imports rebound {imports}, system calls hooked {services}",
            if ntdll.is_some() {
                "found"
            } else {
                "not found"
            }
        );
        // SAFETY: registers a plain function to run at exit.
        unsafe { libc::atexit(report_counts) };
    }
}

extern "C" fn report_counts() {
    let count = |c: &std::sync::atomic::AtomicU64| c.load(Ordering::Relaxed);
    eprintln!(
        "cuvee: pid {} ran {}, breakpoint hits {}, one-instruction steps {}, passed to Wine {}",
        std::process::id(),
        count(&handler::RAN),
        count(&handler::HITS),
        count(&handler::STEPS),
        count(&handler::PASSED)
    );
}

/// CPUID's answer for `leaf`.
fn cpuid(leaf: u32) -> Row {
    // SAFETY: CPUID exists on every x86-64 processor, and Rosetta runs it.
    #[allow(unused_unsafe)]
    let r = unsafe { std::arch::x86_64::__cpuid_count(leaf, 0) };
    [r.eax, r.ebx, r.ecx, r.edx]
}

/// Announces the features in both of Rosetta's tables; says what happened.
fn announce_features() -> &'static str {
    let answers: [Row; IDENTIFYING_LEAVES.len()] =
        std::array::from_fn(|i| cpuid(IDENTIFYING_LEAVES[i]));
    let mut tables = [0_u64; TABLE_COUNT + 1];
    let mut found = 0;
    let mut address = 0;
    while let Some(region) = darwin::region_from(address) {
        if region.protection.with(Protection::READ) == region.protection
            && is_rosetta_runtime(region.start)
        {
            // SAFETY: the kernel reports the whole region readable and mapped
            // from Rosetta's runtime file, which stays mapped for the life of
            // the process; nothing writes it while this reads.
            let bytes = unsafe {
                std::slice::from_raw_parts(region.start as *const u8, region.size as usize)
            };
            for &offset in cpuid::find_tables(bytes, &answers).as_slice() {
                if let Some(slot) = tables.get_mut(found) {
                    *slot = region.start + offset as u64;
                    found += 1;
                }
            }
        }
        address = region.start.saturating_add(region.size);
        if region.size == 0 || address == u64::MAX {
            break;
        }
    }
    if found != TABLE_COUNT {
        return "not announced: Rosetta's tables were not found as expected";
    }
    for &table in &tables[..found] {
        // SAFETY: `table` is a readable table of TABLE_BYTES found above.
        let mut bytes: [u8; TABLE_BYTES] = unsafe { (table as *const [u8; TABLE_BYTES]).read() };
        if cpuid::announce(&mut bytes).is_err() {
            return "not announced: a table lacks leaf 7 or 0x80000001";
        }
        if !write_text(table, &bytes) {
            return "not announced: a table could not be written";
        }
    }
    "announced"
}

/// Whether the region at `address` is mapped from Rosetta's runtime.
fn is_rosetta_runtime(address: u64) -> bool {
    /// `PROC_PIDPATHINFO_MAXSIZE`.
    const PATH_MAX: usize = 4 * 1024;
    let mut path = [0_u8; PATH_MAX];
    // SAFETY: the kernel writes at most `PATH_MAX` bytes into the buffer.
    let len = unsafe {
        libc::proc_regionfilename(
            libc::getpid(),
            address,
            path.as_mut_ptr().cast(),
            PATH_MAX as u32,
        )
    };
    len > 0 && path[..len as usize].ends_with(ROSETTA_RUNTIME)
}

/// Writes `bytes` over read-only memory at `address`, with the pages
/// holding it made writable from `first` to `end`, then put back.
///
/// # Safety
///
/// Nothing but this write changes the bytes, and nothing runs code in those
/// pages while they are writable: this runs in the constructor, before Wine
/// has started a thread.
unsafe fn write_protected(address: u64, bytes: &[u8], first: u64, end: u64, copy: bool) -> bool {
    let original = darwin::protection_of(first);
    let writable = Protection::READ.with(Protection::WRITE);
    // SAFETY: the pages only gain write access until the write is done.
    if !unsafe { darwin::protect(first, end - first, writable, copy) } {
        return false;
    }
    // SAFETY: the range was made writable just above; the caller's contract
    // says nothing else writes it.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), address as *mut u8, bytes.len()) };
    // SAFETY: puts the pages back to the protection they had.
    unsafe { darwin::protect(first, end - first, original, false) }
}

/// Writes `bytes` over a CPUID table in Rosetta's runtime: its kernel pages
/// become a private copy, written, then read-only again. CPUID reads the
/// table at every use, so the change is seen.
fn write_text(address: u64, bytes: &[u8]) -> bool {
    let first = address & !(KERNEL_PAGE - 1);
    let end = (address + bytes.len() as u64).next_multiple_of(KERNEL_PAGE);
    // SAFETY: the constructor runs before any other thread; CPUID reads the
    // table, never runs it.
    unsafe { write_protected(address, bytes, first, end, true) }
}

/// Writes one pointer in a read-only data page of `ntdll.so`. One 4 KiB
/// page, the unit Rosetta honours.
fn write_pointer(slot: *mut usize, value: usize) -> bool {
    let address = slot as u64;
    let first = address & !(PAGE_SIZE - 1);
    // SAFETY: the constructor runs before Wine reads its imports or its
    // system-call table.
    unsafe {
        write_protected(
            address,
            &value.to_ne_bytes(),
            first,
            first + PAGE_SIZE,
            false,
        )
    }
}

/// An image loaded in the process.
#[derive(Clone, Copy)]
struct Image {
    header: *const mach2::loader::mach_header_64,
    slide: isize,
    name: *const c_char,
}

/// The `ntdll.so` that loaded this library.
fn find_ntdll() -> Option<Image> {
    // SAFETY: dyld's image list; each index below the count has a header,
    // a slide and a NUL-terminated name.
    unsafe {
        (0..mach2::dyld::_dyld_image_count()).find_map(|i| {
            let name = mach2::dyld::_dyld_get_image_name(i);
            let ends = !name.is_null() && CStr::from_ptr(name).to_bytes().ends_with(NTDLL);
            ends.then(|| Image {
                header: mach2::dyld::_dyld_get_image_header(i).cast(),
                slide: mach2::dyld::_dyld_get_image_vmaddr_slide(i),
                name,
            })
        })
    }
}

/// The load commands of an image.
fn load_commands(image: Image) -> impl Iterator<Item = *const LoadCommand> {
    // SAFETY: dyld gave the header of a mapped image; its load commands
    // follow it and `ncmds` counts them.
    let count = unsafe { (*image.header).ncmds };
    // SAFETY: as above.
    let mut command = unsafe { image.header.add(1) }.cast::<LoadCommand>();
    (0..count).map(move |_| {
        let current = command;
        // SAFETY: each command's `cmdsize` leads to the next.
        command = unsafe { command.cast::<u8>().add((*command).cmdsize as usize) }.cast();
        current
    })
}

/// Points `ntdll.so`'s imports of `sigaction`, `mprotect`, `mmap` and
/// `munmap` at the shim's, eager or lazy, found by name through the
/// indirect symbol table. Returns how many slots it rebound.
fn rebind_imports(image: Image) -> usize {
    let wanted: [(&CStr, &AtomicUsize, usize); 4] = [
        (
            c"sigaction",
            &handler::REAL_SIGACTION,
            handler::sigaction as *const () as usize,
        ),
        (
            c"mprotect",
            &handler::REAL_MPROTECT,
            handler::mprotect as *const () as usize,
        ),
        (
            c"mmap",
            &handler::REAL_MMAP,
            handler::mmap as *const () as usize,
        ),
        (
            c"munmap",
            &handler::REAL_MUNMAP,
            handler::munmap as *const () as usize,
        ),
    ];
    for (name, real, _) in &wanted {
        // SAFETY: dlsym with a NUL-terminated name.
        real.store(
            unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) } as usize,
            Ordering::Release,
        );
    }
    if wanted
        .iter()
        .any(|(_, real, _)| real.load(Ordering::Acquire) == 0)
    {
        return 0;
    }
    let mut symtab = None;
    let mut dysymtab = None;
    let mut linkedit = None;
    for command in load_commands(image) {
        // SAFETY: a load command from the image's header, of the type its
        // `cmd` names.
        unsafe {
            match (*command).cmd {
                darwin::LC_SYMTAB => symtab = Some(command.cast::<darwin::SymtabCommand>()),
                darwin::LC_DYSYMTAB => dysymtab = Some(command.cast::<darwin::DysymtabCommand>()),
                darwin::LC_SEGMENT_64 => {
                    let segment = command.cast::<SegmentCommand>();
                    if (*segment).segname.starts_with(b"__LINKEDIT\0") {
                        linkedit = Some(segment);
                    }
                }
                _ => {}
            }
        }
    }
    let (Some(symtab), Some(dysymtab), Some(linkedit)) = (symtab, dysymtab, linkedit) else {
        return 0;
    };
    // SAFETY: the three commands are the image's own; __LINKEDIT is mapped
    // at its address plus the slide, and the symbol, string and indirect
    // tables lie in it at their file offsets.
    let (symbols, strings, indirect) = unsafe {
        let base =
            ((*linkedit).vmaddr as isize + image.slide - (*linkedit).fileoff as isize) as *const u8;
        (
            base.add((*symtab).symoff as usize).cast::<Nlist>(),
            base.add((*symtab).stroff as usize).cast::<c_char>(),
            base.add((*dysymtab).indirectsymoff as usize).cast::<u32>(),
        )
    };
    let mut rebound = 0;
    for command in load_commands(image) {
        // SAFETY: as above.
        if unsafe { (*command).cmd } != darwin::LC_SEGMENT_64 {
            continue;
        }
        let segment = command.cast::<SegmentCommand>();
        // SAFETY: the sections follow their segment command.
        let sections = unsafe { segment.add(1) }.cast::<Section>();
        // SAFETY: `nsects` counts them.
        for s in 0..unsafe { (*segment).nsects } as usize {
            // SAFETY: as above.
            let section = unsafe { &*sections.add(s) };
            let kind = section.flags & darwin::SECTION_TYPE;
            if kind != darwin::S_LAZY_SYMBOL_POINTERS && kind != darwin::S_NON_LAZY_SYMBOL_POINTERS
            {
                continue;
            }
            for k in 0..(section.size / 8) as usize {
                // SAFETY: a pointer section's `reserved1` is its first entry in
                // the indirect table, which holds one entry per pointer.
                let symbol = unsafe { indirect.add(section.reserved1 as usize + k).read() };
                if symbol & (darwin::INDIRECT_SYMBOL_LOCAL | darwin::INDIRECT_SYMBOL_ABS) != 0 {
                    continue;
                }
                // SAFETY: an indirect entry is a symbol index, whose name is a
                // NUL-terminated string in the string table.
                let name = unsafe {
                    CStr::from_ptr(strings.add((*symbols.add(symbol as usize)).n_strx as usize))
                };
                let Some(name) = name.to_bytes().strip_prefix(b"_") else {
                    continue;
                };
                let Some((_, _, ours)) = wanted.iter().find(|(w, _, _)| w.to_bytes() == name)
                else {
                    continue;
                };
                let slot = (section.addr as isize + image.slide) as *mut usize;
                // SAFETY: k is within the section's pointers.
                if write_pointer(unsafe { slot.add(k) }, *ours) {
                    rebound += 1;
                }
            }
        }
    }
    rebound
}

/// Replaces five entries of Wine's system-call table. Returns how many.
fn hook_services(image: Image) -> usize {
    // SAFETY: the image's own name, NUL-terminated; RTLD_NOLOAD only finds
    // the loaded image.
    let handle = unsafe { libc::dlopen(image.name, libc::RTLD_NOLOAD | libc::RTLD_LAZY) };
    if handle.is_null() {
        return 0;
    }
    // SAFETY: dlsym with NUL-terminated names in a live handle.
    let symbol = |name: &CStr| unsafe { libc::dlsym(handle, name.as_ptr()) } as usize;
    hooks::QUERY_THREAD.store(symbol(c"NtQueryInformationThread"), Ordering::Release);
    let descriptor = symbol(c"KeServiceDescriptorTable") as *const usize;
    if descriptor.is_null() {
        return 0;
    }
    // SAFETY: KeServiceDescriptorTable starts with the table's address, a
    // counter table and the number of entries.
    let (table, limit) = unsafe { (descriptor.read() as *mut usize, descriptor.add(2).read()) };
    if table.is_null() {
        return 0;
    }
    // SAFETY: the table holds `limit` function pointers.
    let entries: Vec<u64> = (0..limit)
        .map(|i| unsafe { table.add(i).read() } as u64)
        .collect();
    let code_at = |entry: u64| {
        let mut code = [0; THUNK_LEN];
        (handler::copy_from(entry, &mut code) == THUNK_LEN).then_some(code)
    };
    let wanted: [(&CStr, &AtomicUsize, usize); 5] = [
        (
            c"NtSetContextThread",
            &hooks::SET_CONTEXT,
            hooks::set_context as *const () as usize,
        ),
        (
            c"NtGetContextThread",
            &hooks::GET_CONTEXT,
            hooks::get_context as *const () as usize,
        ),
        (
            c"NtContinue",
            &hooks::CONTINUE,
            hooks::continue_ as *const () as usize,
        ),
        (
            c"NtContinueEx",
            &hooks::CONTINUE_EX,
            hooks::continue_ex as *const () as usize,
        ),
        (
            c"NtTerminateThread",
            &hooks::TERMINATE,
            hooks::terminate as *const () as usize,
        ),
    ];
    let mut hooked = 0;
    for (name, original, ours) in wanted {
        let function = symbol(name) as u64;
        let Some(index) = (function != 0)
            .then(|| service::entry_of(&entries, function, code_at))
            .flatten()
        else {
            continue;
        };
        original.store(entries[index] as usize, Ordering::Release);
        // SAFETY: `index` is below `limit`.
        if write_pointer(unsafe { table.add(index) }, ours) {
            hooked += 1;
        }
    }
    hooked
}
