//! The images dyld loads into the process, read through their Mach-O load
//! commands (`<mach-o/loader.h>`), which neither `libc` nor `mach2` declares.

use std::ffi::CStr;

use mach2::loader::mach_header_64;

/// `struct load_command`.
#[repr(C)]
pub(crate) struct LoadCommand {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
}

/// `struct segment_command_64`.
#[repr(C)]
pub(crate) struct SegmentCommand {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
    pub(crate) segname: [u8; 16],
    pub(crate) vmaddr: u64,
    pub(crate) vmsize: u64,
    pub(crate) fileoff: u64,
    pub(crate) filesize: u64,
    pub(crate) maxprot: i32,
    pub(crate) initprot: i32,
    pub(crate) nsects: u32,
    pub(crate) flags: u32,
}

/// `struct section_64`.
#[repr(C)]
pub(crate) struct Section {
    pub(crate) sectname: [u8; 16],
    pub(crate) segname: [u8; 16],
    pub(crate) addr: u64,
    pub(crate) size: u64,
    pub(crate) offset: u32,
    pub(crate) align: u32,
    pub(crate) reloff: u32,
    pub(crate) nreloc: u32,
    pub(crate) flags: u32,
    pub(crate) reserved1: u32,
    pub(crate) reserved2: u32,
    pub(crate) reserved3: u32,
}

/// `struct dylib_command`, up to the name's offset from its start.
#[repr(C)]
struct DylibCommand {
    cmd: u32,
    cmdsize: u32,
    name: u32,
}

/// Load command types.
pub(crate) const LC_SEGMENT_64: u32 = 0x19;
const LC_ID_DYLIB: u32 = 0xd;

/// The section that holds an image's code.
const TEXT_SEGMENT: &[u8] = b"__TEXT\0";
const TEXT_SECTION: &[u8] = b"__text\0";

/// An image loaded in the process: its header, and how far it lies from the
/// addresses its load commands give.
#[derive(Clone, Copy)]
pub(crate) struct Image {
    header: *const mach_header_64,
    slide: isize,
}

impl Image {
    /// # Safety
    ///
    /// `header` and `slide` are those dyld gives for an image, which stays
    /// loaded for as long as this is used.
    pub(crate) unsafe fn new(header: *const mach_header_64, slide: isize) -> Self {
        Self { header, slide }
    }

    /// Where what the image places at `address` lies in this process.
    pub(crate) fn at(self, address: u64) -> u64 {
        address.wrapping_add_signed(self.slide as i64)
    }

    /// The image's load commands.
    pub(crate) fn load_commands(self) -> impl Iterator<Item = *const LoadCommand> {
        // SAFETY: `new`'s contract: the header of a loaded image; its load
        // commands follow it and `ncmds` counts them.
        let count = unsafe { (*self.header).ncmds };
        // SAFETY: as above.
        let mut command = unsafe { self.header.add(1) }.cast::<LoadCommand>();
        (0..count).map(move |_| {
            let current = command;
            // SAFETY: each command's `cmdsize` leads to the next.
            command = unsafe { command.cast::<u8>().add((*command).cmdsize as usize) }.cast();
            current
        })
    }

    /// The image's segments.
    pub(crate) fn segments(self) -> impl Iterator<Item = *const SegmentCommand> {
        self.load_commands()
            // SAFETY: a load command of the image's own.
            .filter(|command| unsafe { (**command).cmd } == LC_SEGMENT_64)
            .map(<*const LoadCommand>::cast)
    }

    /// The sections of all the image's segments, in order.
    pub(crate) fn sections(self) -> impl Iterator<Item = &'static Section> {
        self.segments().flat_map(|segment| {
            // SAFETY: the segment's sections follow it, `nsects` of them, in
            // the load commands, which stay mapped and unchanged with the
            // image (`new`'s contract).
            unsafe {
                std::slice::from_raw_parts(
                    segment.add(1).cast::<Section>(),
                    (*segment).nsects as usize,
                )
            }
        })
    }

    /// The name the image gives itself; `None` for a program.
    pub(crate) fn install_name(self) -> Option<&'static CStr> {
        self.load_commands().find_map(|command| {
            // SAFETY: a load command of the image's own, read as the type
            // its `cmd` names; the NUL-terminated name lies in the command,
            // which stays mapped with the image.
            unsafe {
                ((*command).cmd == LC_ID_DYLIB).then(|| {
                    let name = (*command.cast::<DylibCommand>()).name as usize;
                    CStr::from_ptr(command.cast::<u8>().add(name).cast())
                })
            }
        })
    }

    /// The image's code and the address it runs at.
    pub(crate) fn text(self) -> Option<(u64, &'static [u8])> {
        let section = self.sections().find(|section| {
            section.segname.starts_with(TEXT_SEGMENT) && section.sectname.starts_with(TEXT_SECTION)
        })?;
        let address = self.at(section.addr);
        // SAFETY: the section is mapped readable where the image says, for
        // as long as the image is loaded, and code is never written.
        let code =
            unsafe { std::slice::from_raw_parts(address as *const u8, section.size as usize) };
        Some((address, code))
    }
}
