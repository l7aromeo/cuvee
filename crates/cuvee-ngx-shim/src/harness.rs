//! D3D12 on the device Apple's D3DMetal makes outside Wine, for tests that
//! drive [`crate::interp`] as the DLL does, on a Mac's GPU, with no bottle.
//!
//! D3DMetal's library exports `D3D12CreateDevice` and its objects follow
//! `d3d12.h`'s vtables, called with the C convention. This module makes a
//! device, a queue, a command list and a fence, and moves texels in and out
//! of textures. It is test support: every failure is an [`Error`] naming
//! the call.

use std::ffi::{CString, c_void};
use std::path::Path;
use std::ptr;

use crate::d3d12::*;

/// A failed call, by name, and its result.
#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn check(hr: HResult, what: &str) -> Result<(), Error> {
    if hr < 0 {
        Err(Error(format!("{what} failed: 0x{hr:08x}")))
    } else {
        Ok(())
    }
}

macro_rules! com {
    ($object:expr, $method:ident $(, $arg:expr)* $(,)?) => {{
        let object = $object;
        ((*(*object).vtbl).$method)(object $(, $arg)*)
    }};
}

/// `D3D_FEATURE_LEVEL_11_0`, the lowest D3D12 accepts.
const FEATURE_LEVEL_11_0: i32 = 0xb000;

type CreateDevice =
    unsafe extern "C" fn(*mut c_void, i32, *const Guid, *mut *mut c_void) -> HResult;

/// A D3DMetal device with one queue, one command list and a fence.
pub struct D3dMetal {
    pub device: *mut Device,
    pub queue: *mut CommandQueue,
    allocator: *mut CommandAllocator,
    pub list: *mut GraphicsCommandList,
    fence: *mut Fence,
    fence_value: u64,
    /// Every texture made here, with its description, for its footprint.
    textures: Vec<(*mut Resource, ResourceDesc)>,
}

impl D3dMetal {
    /// Opens D3DMetal's library at `library` (the `D3DMetal` file inside
    /// `D3DMetal.framework/Versions/A`) and makes a device on it.
    pub fn open(library: &Path) -> Result<Self, Error> {
        let path = CString::new(library.as_os_str().as_encoded_bytes())
            .map_err(|_| Error(format!("{} holds a NUL", library.display())))?;
        // SAFETY: dlopen takes a NUL-terminated path. The handle is never
        // closed (see Drop).
        let handle = unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() {
            return Err(Error(format!("cannot open {}", library.display())));
        }
        let mut d3d = Self {
            device: ptr::null_mut(),
            queue: ptr::null_mut(),
            allocator: ptr::null_mut(),
            list: ptr::null_mut(),
            fence: ptr::null_mut(),
            fence_value: 0,
            textures: Vec::new(),
        };
        // SAFETY: the symbol, when present, is D3D12CreateDevice, which has
        // this signature. Each method is called on the object just made,
        // with locals that outlive the call; drop releases what was made.
        unsafe {
            let symbol = libc::dlsym(handle, c"D3D12CreateDevice".as_ptr());
            if symbol.is_null() {
                return Err(Error("D3DMetal exports no D3D12CreateDevice".into()));
            }
            let create: CreateDevice = std::mem::transmute::<*mut c_void, CreateDevice>(symbol);
            check(
                create(
                    ptr::null_mut(),
                    FEATURE_LEVEL_11_0,
                    &IID_DEVICE,
                    (&raw mut d3d.device).cast(),
                ),
                "D3D12CreateDevice",
            )?;
            let queue_desc = CommandQueueDesc::default();
            check(
                com!(
                    d3d.device,
                    create_command_queue,
                    &raw const queue_desc,
                    &IID_COMMAND_QUEUE,
                    (&raw mut d3d.queue).cast()
                ),
                "CreateCommandQueue",
            )?;
            check(
                com!(
                    d3d.device,
                    create_command_allocator,
                    COMMAND_LIST_TYPE_DIRECT,
                    &IID_COMMAND_ALLOCATOR,
                    (&raw mut d3d.allocator).cast()
                ),
                "CreateCommandAllocator",
            )?;
            check(
                com!(
                    d3d.device,
                    create_command_list,
                    0,
                    COMMAND_LIST_TYPE_DIRECT,
                    d3d.allocator,
                    ptr::null_mut(),
                    &IID_GRAPHICS_COMMAND_LIST,
                    (&raw mut d3d.list).cast()
                ),
                "CreateCommandList",
            )?;
            check(
                com!(
                    d3d.device,
                    create_fence,
                    0,
                    0,
                    &IID_FENCE,
                    (&raw mut d3d.fence).cast()
                ),
                "CreateFence",
            )?;
        }
        Ok(d3d)
    }

    /// The queue's timestamp frequency, in ticks a second.
    pub fn timestamp_frequency(&self) -> Result<u64, Error> {
        let mut frequency = 0;
        // SAFETY: the queue is live; the frequency is written to a local.
        let hr = unsafe { com!(self.queue, get_timestamp_frequency, &raw mut frequency) };
        check(hr, "GetTimestampFrequency")?;
        Ok(frequency)
    }

    fn committed(
        &self,
        heap: i32,
        desc: &ResourceDesc,
        state: i32,
    ) -> Result<*mut Resource, Error> {
        let properties = HeapProperties {
            kind: heap,
            creation_node_mask: 1,
            visible_node_mask: 1,
            ..HeapProperties::default()
        };
        let mut resource: *mut Resource = ptr::null_mut();
        // SAFETY: the device is live; the arguments are locals that outlive the call.
        let hr = unsafe {
            com!(
                self.device,
                create_committed_resource,
                &raw const properties,
                0,
                desc,
                state,
                ptr::null(),
                &IID_RESOURCE,
                (&raw mut resource).cast()
            )
        };
        check(hr, "CreateCommittedResource")?;
        Ok(resource)
    }

    /// A `width` x `height` texture in COMMON, made for UAVs if `uav`.
    pub fn texture(
        &mut self,
        width: u32,
        height: u32,
        format: i32,
        uav: bool,
    ) -> Result<*mut Resource, Error> {
        let desc = ResourceDesc {
            dimension: RESOURCE_DIMENSION_TEXTURE2D,
            width: u64::from(width),
            height,
            depth_or_array_size: 1,
            mip_levels: 1,
            format,
            sample_count: 1,
            flags: if uav {
                RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                0
            },
            ..ResourceDesc::default()
        };
        let texture = self.committed(HEAP_TYPE_DEFAULT, &desc, state::COMMON)?;
        self.textures.push((texture, desc));
        Ok(texture)
    }

    fn buffer(&self, heap: i32, size: u64) -> Result<*mut Resource, Error> {
        let desc = ResourceDesc {
            dimension: RESOURCE_DIMENSION_BUFFER,
            width: size,
            height: 1,
            depth_or_array_size: 1,
            mip_levels: 1,
            sample_count: 1,
            layout: TEXTURE_LAYOUT_ROW_MAJOR,
            ..ResourceDesc::default()
        };
        let state = if heap == HEAP_TYPE_UPLOAD {
            state::GENERIC_READ
        } else {
            state::COPY_DEST
        };
        self.committed(heap, &desc, state)
    }

    /// The layout of a texture made by [`Self::texture`] in a buffer.
    fn footprint(&self, texture: *mut Resource) -> Result<(ResourceDesc, PlacedFootprint), Error> {
        let desc = self
            .textures
            .iter()
            .find(|(t, _)| *t == texture)
            .map(|(_, desc)| *desc)
            .ok_or_else(|| Error("not a texture of this harness".into()))?;
        let mut footprint = PlacedFootprint::default();
        let (mut rows, mut row_size, mut total) = (0u32, 0u64, 0u64);
        // SAFETY: the device is live; every pointer is to a local.
        unsafe {
            com!(
                self.device,
                get_copyable_footprints,
                &raw const desc,
                0,
                1,
                0,
                &raw mut footprint,
                &raw mut rows,
                &raw mut row_size,
                &raw mut total
            );
        }
        Ok((desc, footprint))
    }

    fn barrier(&self, resource: *mut Resource, before: i32, after: i32) {
        let barrier = ResourceBarrier {
            kind: RESOURCE_BARRIER_TYPE_TRANSITION,
            flags: 0,
            of: BarrierOf {
                transition: TransitionBarrier {
                    resource,
                    subresource: RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    before,
                    after,
                },
            },
        };
        // SAFETY: the list is live and open; the barrier is a local.
        unsafe { com!(self.list, resource_barrier, 1, &raw const barrier) };
    }

    /// Runs what the list holds, waits for the GPU, and opens the list again.
    pub fn submit_and_wait(&mut self) -> Result<(), Error> {
        self.fence_value += 1;
        // SAFETY: every object is live; the list is open, closed here, run,
        // waited for, then reset with its allocator once the GPU is done.
        unsafe {
            check(com!(self.list, close), "Close")?;
            let lists = [self.list];
            com!(self.queue, execute_command_lists, 1, lists.as_ptr());
            check(
                com!(self.queue, signal, self.fence, self.fence_value),
                "Signal",
            )?;
            while com!(self.fence, get_completed_value) < self.fence_value {
                std::hint::spin_loop();
            }
            check(com!(self.allocator, reset), "allocator Reset")?;
            check(
                com!(self.list, reset, self.allocator, ptr::null_mut()),
                "list Reset",
            )?;
        }
        Ok(())
    }

    /// Fills `texture` with `texels`, rows of `width * bytes_per_texel`
    /// bytes with no padding, and leaves it in COMMON.
    pub fn upload(
        &mut self,
        texture: *mut Resource,
        texels: &[u8],
        bytes_per_texel: usize,
    ) -> Result<(), Error> {
        let (desc, footprint) = self.footprint(texture)?;
        let row = desc.width as usize * bytes_per_texel;
        if texels.len() != row * desc.height as usize {
            return Err(Error(format!(
                "{} bytes for a {}x{} texture",
                texels.len(),
                desc.width,
                desc.height
            )));
        }
        let pitch = footprint.footprint.row_pitch as usize;
        let staging = self.buffer(HEAP_TYPE_UPLOAD, (pitch * desc.height as usize) as u64)?;
        // SAFETY: the buffer is live and mapped while each row is copied into
        // it at its pitch; it is released once the copy has run.
        unsafe {
            let mut mapped: *mut c_void = ptr::null_mut();
            check(com!(staging, map, 0, ptr::null(), &raw mut mapped), "Map")?;
            for (y, src) in texels.chunks_exact(row).enumerate() {
                ptr::copy_nonoverlapping(src.as_ptr(), mapped.cast::<u8>().add(y * pitch), row);
            }
            com!(staging, unmap, 0, ptr::null());
            let destination = TextureCopyLocation {
                resource: texture,
                kind: TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                of: CopyLocationOf {
                    subresource_index: 0,
                },
            };
            let source = TextureCopyLocation {
                resource: staging,
                kind: TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                of: CopyLocationOf {
                    placed_footprint: footprint,
                },
            };
            self.barrier(texture, state::COMMON, state::COPY_DEST);
            com!(
                self.list,
                copy_texture_region,
                &raw const destination,
                0,
                0,
                0,
                &raw const source,
                ptr::null()
            );
            self.barrier(texture, state::COPY_DEST, state::COMMON);
            let done = self.submit_and_wait();
            com!(staging.cast::<Unknown>(), release);
            done
        }
    }

    /// The texels of `texture`, in COMMON, as rows of
    /// `width * bytes_per_texel` bytes with no padding.
    pub fn download(
        &mut self,
        texture: *mut Resource,
        bytes_per_texel: usize,
    ) -> Result<Vec<u8>, Error> {
        let (desc, footprint) = self.footprint(texture)?;
        let row = desc.width as usize * bytes_per_texel;
        let pitch = footprint.footprint.row_pitch as usize;
        let readback = self.buffer(HEAP_TYPE_READBACK, (pitch * desc.height as usize) as u64)?;
        // SAFETY: as upload, the other way: the copy runs before the buffer
        // is mapped and read.
        unsafe {
            let destination = TextureCopyLocation {
                resource: readback,
                kind: TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                of: CopyLocationOf {
                    placed_footprint: footprint,
                },
            };
            let source = TextureCopyLocation {
                resource: texture,
                kind: TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                of: CopyLocationOf {
                    subresource_index: 0,
                },
            };
            self.barrier(texture, state::COMMON, state::COPY_SOURCE);
            com!(
                self.list,
                copy_texture_region,
                &raw const destination,
                0,
                0,
                0,
                &raw const source,
                ptr::null()
            );
            self.barrier(texture, state::COPY_SOURCE, state::COMMON);
            let done = self.submit_and_wait();
            let mut texels = Vec::with_capacity(row * desc.height as usize);
            if done.is_ok() {
                let mut mapped: *mut c_void = ptr::null_mut();
                check(
                    com!(readback, map, 0, ptr::null(), &raw mut mapped),
                    "Map readback",
                )?;
                for y in 0..desc.height as usize {
                    texels.extend_from_slice(std::slice::from_raw_parts(
                        mapped.cast::<u8>().add(y * pitch),
                        row,
                    ));
                }
                com!(readback, unmap, 0, ptr::null());
            }
            com!(readback.cast::<Unknown>(), release);
            done.map(|()| texels)
        }
    }
}

impl Drop for D3dMetal {
    fn drop(&mut self) {
        // SAFETY: each object is null or one this harness made, released
        // once; the GPU is idle after the last submit_and_wait.
        unsafe {
            for (texture, _) in self.textures.drain(..) {
                com!(texture.cast::<Unknown>(), release);
            }
            for object in [
                self.fence.cast::<Unknown>(),
                self.list.cast(),
                self.allocator.cast(),
                self.queue.cast(),
                self.device.cast(),
            ] {
                if !object.is_null() {
                    com!(object, release);
                }
            }
        }
        // The library stays open: D3DMetal's threads may outlive its objects,
        // and unloading their code under them would end the process.
    }
}
