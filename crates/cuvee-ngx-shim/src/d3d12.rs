//! The D3D12 the layer calls: interface identifiers, the structures it
//! passes, and the vtables of the methods it uses, laid out as Microsoft's
//! `d3d12.h` and `dxgiformat.h` lay them out.
//!
//! Only types and constants live here. Methods are `extern "system"`: the
//! Windows x64 convention in the DLL, and C on the Mac, where the test
//! harness calls D3DMetal's D3D12 outside Wine. Every structure has the same
//! layout on both, since none holds a `long`. A method that returns a
//! structure takes the place to write it as its second argument and returns
//! that place, as the Windows C++ convention does for member functions
//! (D3DMetal follows it too).
//!
//! Every vtable slot number is `d3d12.h`'s declaration order, and was
//! checked against D3DMetal's exported method names when Cuvee's generator
//! was first run through it. The assertions at the end hold each method at
//! that slot and each structure at its `d3d12.h` size.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};

/// A COM result: negative on failure.
pub type HResult = i32;

/// A COM interface or class identifier.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
    Guid {
        data1,
        data2,
        data3,
        data4,
    }
}

/// `IID_ID3D12Device` (d3d12.h).
pub const IID_DEVICE: Guid = guid(
    0x189819f1,
    0x1db6,
    0x4b57,
    [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
);
/// `IID_ID3D12CommandQueue` (d3d12.h).
pub const IID_COMMAND_QUEUE: Guid = guid(
    0x0ec870a6,
    0x5d7e,
    0x4c22,
    [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed],
);
/// `IID_ID3D12CommandAllocator` (d3d12.h).
pub const IID_COMMAND_ALLOCATOR: Guid = guid(
    0x6102dee4,
    0xaf59,
    0x4b09,
    [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24],
);
/// `IID_ID3D12GraphicsCommandList` (d3d12.h).
pub const IID_GRAPHICS_COMMAND_LIST: Guid = guid(
    0x5b160d0f,
    0xac1b,
    0x4185,
    [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55],
);
/// `IID_ID3D12Fence` (d3d12.h).
pub const IID_FENCE: Guid = guid(
    0x0a753dcf,
    0xc4d8,
    0x4b91,
    [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
);
/// `IID_ID3D12RootSignature` (d3d12.h).
pub const IID_ROOT_SIGNATURE: Guid = guid(
    0xc54a6b66,
    0x72df,
    0x4ee8,
    [0x8b, 0xe5, 0xa9, 0x46, 0xa1, 0x42, 0x92, 0x14],
);
/// `IID_ID3D12PipelineState` (d3d12.h).
pub const IID_PIPELINE_STATE: Guid = guid(
    0x765a30f3,
    0xf624,
    0x4c6f,
    [0xa8, 0x28, 0xac, 0xe9, 0x48, 0x62, 0x24, 0x45],
);
/// `IID_ID3D12DescriptorHeap` (d3d12.h).
pub const IID_DESCRIPTOR_HEAP: Guid = guid(
    0x8efb471d,
    0x616c,
    0x4f49,
    [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
);
/// `IID_ID3D12QueryHeap` (d3d12.h).
pub const IID_QUERY_HEAP: Guid = guid(
    0x0d9658ae,
    0xed45,
    0x469e,
    [0xa6, 0x1d, 0x97, 0x0e, 0xc5, 0x83, 0xca, 0xb4],
);
/// `IID_ID3D12Resource` (d3d12.h).
pub const IID_RESOURCE: Guid = guid(
    0x696442be,
    0xa72e,
    0x4059,
    [0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad],
);

/// `D3D12_HEAP_PROPERTIES`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct HeapProperties {
    pub kind: i32,
    pub cpu_page_property: i32,
    pub memory_pool_preference: i32,
    pub creation_node_mask: u32,
    pub visible_node_mask: u32,
}

/// `D3D12_RESOURCE_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceDesc {
    pub dimension: i32,
    pub alignment: u64,
    pub width: u64,
    pub height: u32,
    pub depth_or_array_size: u16,
    pub mip_levels: u16,
    pub format: i32,
    pub sample_count: u32,
    pub sample_quality: u32,
    pub layout: i32,
    pub flags: i32,
}

/// `D3D12_SUBRESOURCE_FOOTPRINT`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SubresourceFootprint {
    pub format: i32,
    pub width: u32,
    pub height: u32,
    pub depth: u32,
    pub row_pitch: u32,
}

/// `D3D12_PLACED_SUBRESOURCE_FOOTPRINT`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PlacedFootprint {
    pub offset: u64,
    pub footprint: SubresourceFootprint,
}

/// The union in `D3D12_TEXTURE_COPY_LOCATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub union CopyLocationOf {
    pub placed_footprint: PlacedFootprint,
    pub subresource_index: u32,
}

/// `D3D12_TEXTURE_COPY_LOCATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TextureCopyLocation {
    pub resource: *mut Resource,
    pub kind: i32,
    pub of: CopyLocationOf,
}

/// `D3D12_RESOURCE_TRANSITION_BARRIER`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TransitionBarrier {
    pub resource: *mut Resource,
    pub subresource: u32,
    pub before: i32,
    pub after: i32,
}

/// `D3D12_RESOURCE_UAV_BARRIER`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UavBarrier {
    pub resource: *mut Resource,
}

/// The union in `D3D12_RESOURCE_BARRIER`.
#[repr(C)]
#[derive(Clone, Copy)]
pub union BarrierOf {
    pub transition: TransitionBarrier,
    pub uav: UavBarrier,
}

/// `D3D12_RESOURCE_BARRIER`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ResourceBarrier {
    pub kind: i32,
    pub flags: i32,
    pub of: BarrierOf,
}

/// `D3D12_TEX2D_SRV`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Tex2dSrv {
    pub most_detailed_mip: u32,
    pub mip_levels: u32,
    pub plane_slice: u32,
    pub resource_min_lod_clamp: f32,
}

/// The union in `D3D12_SHADER_RESOURCE_VIEW_DESC`; its largest member,
/// `D3D12_BUFFER_SRV`, is three 8-byte words.
#[repr(C)]
#[derive(Clone, Copy)]
pub union SrvOf {
    pub texture2d: Tex2dSrv,
    pub size: [u64; 3],
}

/// `D3D12_SHADER_RESOURCE_VIEW_DESC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ShaderResourceViewDesc {
    pub format: i32,
    pub view_dimension: i32,
    pub shader_4_component_mapping: u32,
    pub of: SrvOf,
}

/// `D3D12_TEX2D_UAV`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Tex2dUav {
    pub mip_slice: u32,
    pub plane_slice: u32,
}

/// The union in `D3D12_UNORDERED_ACCESS_VIEW_DESC`; its largest member,
/// `D3D12_BUFFER_UAV`, is four 8-byte words.
#[repr(C)]
#[derive(Clone, Copy)]
pub union UavOf {
    pub texture2d: Tex2dUav,
    pub size: [u64; 4],
}

/// `D3D12_UNORDERED_ACCESS_VIEW_DESC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnorderedAccessViewDesc {
    pub format: i32,
    pub view_dimension: i32,
    pub of: UavOf,
}

/// `D3D12_SHADER_BYTECODE`, and `D3D12_CACHED_PIPELINE_STATE`, which has
/// the same layout.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ShaderBytecode {
    pub bytecode: *const c_void,
    pub length: usize,
}

/// `D3D12_COMPUTE_PIPELINE_STATE_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ComputePipelineStateDesc {
    pub root_signature: *mut Unknown,
    pub cs: ShaderBytecode,
    pub node_mask: u32,
    pub cached_pso: ShaderBytecode,
    pub flags: i32,
}

/// `D3D12_DESCRIPTOR_HEAP_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DescriptorHeapDesc {
    pub kind: i32,
    pub num_descriptors: u32,
    pub flags: i32,
    pub node_mask: u32,
}

/// `D3D12_QUERY_HEAP_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct QueryHeapDesc {
    pub kind: i32,
    pub count: u32,
    pub node_mask: u32,
}

/// `D3D12_COMMAND_QUEUE_DESC`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandQueueDesc {
    pub kind: i32,
    pub priority: i32,
    pub flags: i32,
    pub node_mask: u32,
}

/// `D3D12_RANGE`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Range {
    pub begin: usize,
    pub end: usize,
}

/// `D3D12_CPU_DESCRIPTOR_HANDLE`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuDescriptorHandle {
    pub ptr: usize,
}

/// `D3D12_GPU_DESCRIPTOR_HANDLE`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuDescriptorHandle {
    pub ptr: u64,
}

// Formats (dxgiformat.h) and enumerations (d3d12.h) the layer names.

/// `DXGI_FORMAT` values.
pub mod format {
    pub const R32G32B32A32_TYPELESS: i32 = 1;
    pub const R32G32B32A32_FLOAT: i32 = 2;
    pub const R16G16B16A16_TYPELESS: i32 = 9;
    pub const R16G16B16A16_FLOAT: i32 = 10;
    pub const R32G32_TYPELESS: i32 = 15;
    pub const R32G32_FLOAT: i32 = 16;
    pub const R32G8X24_TYPELESS: i32 = 19;
    pub const D32_FLOAT_S8X24_UINT: i32 = 20;
    pub const R32_FLOAT_X8X24_TYPELESS: i32 = 21;
    pub const R10G10B10A2_TYPELESS: i32 = 23;
    pub const R10G10B10A2_UNORM: i32 = 24;
    pub const R11G11B10_FLOAT: i32 = 26;
    pub const R8G8B8A8_TYPELESS: i32 = 27;
    pub const R8G8B8A8_UNORM: i32 = 28;
    pub const R8G8B8A8_UNORM_SRGB: i32 = 29;
    pub const R16G16_TYPELESS: i32 = 33;
    pub const R16G16_FLOAT: i32 = 34;
    pub const R32_TYPELESS: i32 = 39;
    pub const D32_FLOAT: i32 = 40;
    pub const R32_FLOAT: i32 = 41;
    pub const R24G8_TYPELESS: i32 = 44;
    pub const D24_UNORM_S8_UINT: i32 = 45;
    pub const R24_UNORM_X8_TYPELESS: i32 = 46;
    pub const B8G8R8A8_UNORM: i32 = 87;
    pub const B8G8R8A8_TYPELESS: i32 = 90;
    pub const B8G8R8A8_UNORM_SRGB: i32 = 91;
}

/// `D3D12_RESOURCE_STATES` values.
pub mod state {
    pub const COMMON: i32 = 0;
    pub const UNORDERED_ACCESS: i32 = 0x8;
    pub const NON_PIXEL_SHADER_RESOURCE: i32 = 0x40;
    pub const COPY_DEST: i32 = 0x400;
    pub const COPY_SOURCE: i32 = 0x800;
    pub const GENERIC_READ: i32 = 0xab3;
}

/// `D3D12_HEAP_TYPE_DEFAULT`, `_UPLOAD` and `_READBACK`.
pub const HEAP_TYPE_DEFAULT: i32 = 1;
pub const HEAP_TYPE_UPLOAD: i32 = 2;
pub const HEAP_TYPE_READBACK: i32 = 3;
/// `D3D12_RESOURCE_DIMENSION_BUFFER` and `_TEXTURE2D`.
pub const RESOURCE_DIMENSION_BUFFER: i32 = 1;
pub const RESOURCE_DIMENSION_TEXTURE2D: i32 = 3;
/// `D3D12_TEXTURE_LAYOUT_ROW_MAJOR`, which every buffer has.
pub const TEXTURE_LAYOUT_ROW_MAJOR: i32 = 1;
/// `D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS`.
pub const RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS: i32 = 4;
/// `D3D12_SRV_DIMENSION_TEXTURE2D` and `D3D12_UAV_DIMENSION_TEXTURE2D`.
pub const SRV_DIMENSION_TEXTURE2D: i32 = 4;
pub const UAV_DIMENSION_TEXTURE2D: i32 = 4;
/// `D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING`: each channel reads itself.
pub const DEFAULT_SHADER_4_COMPONENT_MAPPING: u32 = 0x1688;
/// `D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV`.
pub const DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV: i32 = 0;
/// `D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE`.
pub const DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE: i32 = 1;
/// `D3D12_RESOURCE_BARRIER_TYPE_TRANSITION` and `_UAV`.
pub const RESOURCE_BARRIER_TYPE_TRANSITION: i32 = 0;
pub const RESOURCE_BARRIER_TYPE_UAV: i32 = 2;
/// `D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES`.
pub const RESOURCE_BARRIER_ALL_SUBRESOURCES: u32 = 0xffff_ffff;
/// `D3D12_QUERY_HEAP_TYPE_TIMESTAMP` and `D3D12_QUERY_TYPE_TIMESTAMP`.
pub const QUERY_HEAP_TYPE_TIMESTAMP: i32 = 1;
pub const QUERY_TYPE_TIMESTAMP: i32 = 2;
/// `D3D12_COMMAND_LIST_TYPE_DIRECT`.
pub const COMMAND_LIST_TYPE_DIRECT: i32 = 0;
/// `D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX` and `_PLACED_FOOTPRINT`.
pub const TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX: i32 = 0;
pub const TEXTURE_COPY_TYPE_PLACED_FOOTPRINT: i32 = 1;

// Interfaces: each is a pointer to its vtable. A vtable lists the methods
// the layer calls by name; the slots between them are `Skip` arrays.

/// A vtable slot the layer never calls.
pub type Skip = *const c_void;

macro_rules! interface {
    ($(#[$doc:meta])* $name:ident, $vtbl:ident) => {
        $(#[$doc])*
        #[repr(C)]
        pub struct $name {
            pub vtbl: *const $vtbl,
        }
    };
}

interface!(
    /// `IUnknown`, and every interface the layer only creates, binds and
    /// releases: root signatures, pipeline states, query heaps.
    Unknown,
    UnknownVtbl
);

/// `IUnknown`'s methods, which begin every vtable.
#[repr(C)]
pub struct UnknownVtbl {
    pub query_interface:
        unsafe extern "system" fn(*mut Unknown, *const Guid, *mut *mut c_void) -> HResult,
    pub add_ref: unsafe extern "system" fn(*mut Unknown) -> u32,
    pub release: unsafe extern "system" fn(*mut Unknown) -> u32,
}

/// `ID3D12Object`'s four methods (private data, name).
type ObjectSlots = [Skip; 4];

interface!(
    /// `ID3D12Device`.
    Device,
    DeviceVtbl
);

#[repr(C)]
pub struct DeviceVtbl {
    pub unknown: UnknownVtbl,
    pub object: ObjectSlots,
    pub get_node_count: unsafe extern "system" fn(*mut Device) -> u32,
    pub create_command_queue: unsafe extern "system" fn(
        *mut Device,
        *const CommandQueueDesc,
        *const Guid,
        *mut *mut c_void,
    ) -> HResult,
    pub create_command_allocator:
        unsafe extern "system" fn(*mut Device, i32, *const Guid, *mut *mut c_void) -> HResult,
    pub create_graphics_pipeline_state: Skip,
    pub create_compute_pipeline_state: unsafe extern "system" fn(
        *mut Device,
        *const ComputePipelineStateDesc,
        *const Guid,
        *mut *mut c_void,
    ) -> HResult,
    pub create_command_list: unsafe extern "system" fn(
        *mut Device,
        u32,
        i32,
        *mut CommandAllocator,
        *mut Unknown,
        *const Guid,
        *mut *mut c_void,
    ) -> HResult,
    pub check_feature_support: Skip,
    pub create_descriptor_heap: unsafe extern "system" fn(
        *mut Device,
        *const DescriptorHeapDesc,
        *const Guid,
        *mut *mut c_void,
    ) -> HResult,
    pub get_descriptor_handle_increment_size: unsafe extern "system" fn(*mut Device, i32) -> u32,
    pub create_root_signature: unsafe extern "system" fn(
        *mut Device,
        u32,
        *const c_void,
        usize,
        *const Guid,
        *mut *mut c_void,
    ) -> HResult,
    pub create_constant_buffer_view: Skip,
    pub create_shader_resource_view: unsafe extern "system" fn(
        *mut Device,
        *mut Resource,
        *const ShaderResourceViewDesc,
        CpuDescriptorHandle,
    ),
    pub create_unordered_access_view: unsafe extern "system" fn(
        *mut Device,
        *mut Resource,
        *mut Resource,
        *const UnorderedAccessViewDesc,
        CpuDescriptorHandle,
    ),
    /// Render target and depth views, samplers, descriptor copies,
    /// allocation info and custom heap properties.
    pub skip_20_26: [Skip; 7],
    pub create_committed_resource: unsafe extern "system" fn(
        *mut Device,
        *const HeapProperties,
        i32,
        *const ResourceDesc,
        i32,
        *const c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> HResult,
    /// Heaps, placed and reserved resources, shared handles, residency.
    pub skip_28_35: [Skip; 8],
    pub create_fence:
        unsafe extern "system" fn(*mut Device, u64, i32, *const Guid, *mut *mut c_void) -> HResult,
    pub get_device_removed_reason: unsafe extern "system" fn(*mut Device) -> HResult,
    pub get_copyable_footprints: unsafe extern "system" fn(
        *mut Device,
        *const ResourceDesc,
        u32,
        u32,
        u64,
        *mut PlacedFootprint,
        *mut u32,
        *mut u64,
        *mut u64,
    ),
    pub create_query_heap: unsafe extern "system" fn(
        *mut Device,
        *const QueryHeapDesc,
        *const Guid,
        *mut *mut c_void,
    ) -> HResult,
}

interface!(
    /// `ID3D12Resource`.
    Resource,
    ResourceVtbl
);

#[repr(C)]
pub struct ResourceVtbl {
    pub unknown: UnknownVtbl,
    pub object: ObjectSlots,
    pub get_device: Skip,
    pub map:
        unsafe extern "system" fn(*mut Resource, u32, *const Range, *mut *mut c_void) -> HResult,
    pub unmap: unsafe extern "system" fn(*mut Resource, u32, *const Range),
    pub get_desc: unsafe extern "system" fn(*mut Resource, *mut ResourceDesc) -> *mut ResourceDesc,
    pub get_gpu_virtual_address: unsafe extern "system" fn(*mut Resource) -> u64,
}

interface!(
    /// `ID3D12DescriptorHeap`.
    DescriptorHeap,
    DescriptorHeapVtbl
);

#[repr(C)]
pub struct DescriptorHeapVtbl {
    pub unknown: UnknownVtbl,
    pub object: ObjectSlots,
    pub get_device: Skip,
    pub get_desc: Skip,
    pub get_cpu_descriptor_handle_for_heap_start:
        unsafe extern "system" fn(
            *mut DescriptorHeap,
            *mut CpuDescriptorHandle,
        ) -> *mut CpuDescriptorHandle,
    pub get_gpu_descriptor_handle_for_heap_start:
        unsafe extern "system" fn(
            *mut DescriptorHeap,
            *mut GpuDescriptorHandle,
        ) -> *mut GpuDescriptorHandle,
}

interface!(
    /// `ID3D12CommandAllocator`.
    CommandAllocator,
    CommandAllocatorVtbl
);

#[repr(C)]
pub struct CommandAllocatorVtbl {
    pub unknown: UnknownVtbl,
    pub object: ObjectSlots,
    pub get_device: Skip,
    pub reset: unsafe extern "system" fn(*mut CommandAllocator) -> HResult,
}

interface!(
    /// `ID3D12Fence`.
    Fence,
    FenceVtbl
);

#[repr(C)]
pub struct FenceVtbl {
    pub unknown: UnknownVtbl,
    pub object: ObjectSlots,
    pub get_device: Skip,
    pub get_completed_value: unsafe extern "system" fn(*mut Fence) -> u64,
}

interface!(
    /// `ID3D12CommandQueue`.
    CommandQueue,
    CommandQueueVtbl
);

#[repr(C)]
pub struct CommandQueueVtbl {
    pub unknown: UnknownVtbl,
    pub object: ObjectSlots,
    pub get_device: Skip,
    /// Tile mappings.
    pub skip_8_9: [Skip; 2],
    pub execute_command_lists:
        unsafe extern "system" fn(*mut CommandQueue, u32, *const *mut GraphicsCommandList),
    /// Markers and events.
    pub skip_11_13: [Skip; 3],
    pub signal: unsafe extern "system" fn(*mut CommandQueue, *mut Fence, u64) -> HResult,
    pub wait: Skip,
    pub get_timestamp_frequency: unsafe extern "system" fn(*mut CommandQueue, *mut u64) -> HResult,
}

interface!(
    /// `ID3D12GraphicsCommandList`.
    GraphicsCommandList,
    GraphicsCommandListVtbl
);

#[repr(C)]
pub struct GraphicsCommandListVtbl {
    pub unknown: UnknownVtbl,
    pub object: ObjectSlots,
    /// `ID3D12DeviceChild::GetDevice` and `ID3D12CommandList::GetType`.
    pub skip_7_8: [Skip; 2],
    pub close: unsafe extern "system" fn(*mut GraphicsCommandList) -> HResult,
    pub reset: unsafe extern "system" fn(
        *mut GraphicsCommandList,
        *mut CommandAllocator,
        *mut Unknown,
    ) -> HResult,
    /// ClearState and the two draws.
    pub skip_11_13: [Skip; 3],
    pub dispatch: unsafe extern "system" fn(*mut GraphicsCommandList, u32, u32, u32),
    pub copy_buffer_region: Skip,
    pub copy_texture_region: unsafe extern "system" fn(
        *mut GraphicsCommandList,
        *const TextureCopyLocation,
        u32,
        u32,
        u32,
        *const TextureCopyLocation,
        *const c_void,
    ),
    pub copy_resource:
        unsafe extern "system" fn(*mut GraphicsCommandList, *mut Resource, *mut Resource),
    /// Tiles, resolves, input assembly, rasteriser and output merger state.
    pub skip_18_24: [Skip; 7],
    pub set_pipeline_state: unsafe extern "system" fn(*mut GraphicsCommandList, *mut Unknown),
    pub resource_barrier:
        unsafe extern "system" fn(*mut GraphicsCommandList, u32, *const ResourceBarrier),
    pub execute_bundle: Skip,
    pub set_descriptor_heaps:
        unsafe extern "system" fn(*mut GraphicsCommandList, u32, *const *mut DescriptorHeap),
    pub set_compute_root_signature:
        unsafe extern "system" fn(*mut GraphicsCommandList, *mut Unknown),
    pub set_graphics_root_signature: Skip,
    pub set_compute_root_descriptor_table:
        unsafe extern "system" fn(*mut GraphicsCommandList, u32, GpuDescriptorHandle),
    /// The graphics table and the single constants.
    pub skip_32_34: [Skip; 3],
    pub set_compute_root_32bit_constants:
        unsafe extern "system" fn(*mut GraphicsCommandList, u32, u32, *const c_void, u32),
    /// Graphics constants and the compute and graphics root CBVs and SRVs.
    pub skip_36_40: [Skip; 5],
    pub set_compute_root_unordered_access_view:
        unsafe extern "system" fn(*mut GraphicsCommandList, u32, u64),
    /// The graphics root UAV, buffers, targets, clears, discards and BeginQuery.
    pub skip_42_52: [Skip; 11],
    pub end_query: unsafe extern "system" fn(*mut GraphicsCommandList, *mut Unknown, i32, u32),
    pub resolve_query_data: unsafe extern "system" fn(
        *mut GraphicsCommandList,
        *mut Unknown,
        i32,
        u32,
        u32,
        *mut Resource,
        u64,
    ),
}

/// One vtable entry's size: a function pointer.
const SLOT: usize = size_of::<Skip>();

macro_rules! slots {
    ($vtbl:ident { $($method:ident = $slot:expr),* $(,)? }) => {
        $(const _: () = assert!(offset_of!($vtbl, $method) == $slot * SLOT);)*
    };
}

// The slots each method has in d3d12.h, as Cuvee's generator first called
// them through D3DMetal.
slots!(UnknownVtbl { query_interface = 0, add_ref = 1, release = 2 });
slots!(DeviceVtbl {
    get_node_count = 7,
    create_command_queue = 8,
    create_command_allocator = 9,
    create_compute_pipeline_state = 11,
    create_command_list = 12,
    create_descriptor_heap = 14,
    get_descriptor_handle_increment_size = 15,
    create_root_signature = 16,
    create_shader_resource_view = 18,
    create_unordered_access_view = 19,
    create_committed_resource = 27,
    create_fence = 36,
    get_device_removed_reason = 37,
    get_copyable_footprints = 38,
    create_query_heap = 39,
});
slots!(ResourceVtbl { map = 8, unmap = 9, get_desc = 10, get_gpu_virtual_address = 11 });
slots!(DescriptorHeapVtbl {
    get_cpu_descriptor_handle_for_heap_start = 9,
    get_gpu_descriptor_handle_for_heap_start = 10,
});
slots!(CommandAllocatorVtbl { reset = 8 });
slots!(FenceVtbl { get_completed_value = 8 });
slots!(CommandQueueVtbl { execute_command_lists = 10, signal = 14, get_timestamp_frequency = 16 });
slots!(GraphicsCommandListVtbl {
    close = 9,
    reset = 10,
    dispatch = 14,
    copy_texture_region = 16,
    copy_resource = 17,
    set_pipeline_state = 25,
    resource_barrier = 26,
    set_descriptor_heaps = 28,
    set_compute_root_signature = 29,
    set_compute_root_descriptor_table = 31,
    set_compute_root_32bit_constants = 35,
    set_compute_root_unordered_access_view = 41,
    end_query = 53,
    resolve_query_data = 54,
});

// The structures' sizes in d3d12.h, on 64-bit Windows and on the Mac alike.
const _: () = assert!(size_of::<Guid>() == 16);
const _: () = assert!(size_of::<HeapProperties>() == 20);
const _: () = assert!(size_of::<ResourceDesc>() == 56);
const _: () = assert!(offset_of!(ResourceDesc, format) == 32);
const _: () = assert!(size_of::<PlacedFootprint>() == 32);
const _: () = assert!(size_of::<TextureCopyLocation>() == 48);
const _: () = assert!(offset_of!(TextureCopyLocation, of) == 16);
const _: () = assert!(size_of::<ResourceBarrier>() == 32);
const _: () = assert!(offset_of!(ResourceBarrier, of) == 8);
const _: () = assert!(size_of::<ShaderResourceViewDesc>() == 40);
const _: () = assert!(offset_of!(ShaderResourceViewDesc, of) == 16);
const _: () = assert!(size_of::<UnorderedAccessViewDesc>() == 40);
const _: () = assert!(offset_of!(UnorderedAccessViewDesc, of) == 8);
const _: () = assert!(size_of::<ComputePipelineStateDesc>() == 56);
const _: () = assert!(offset_of!(ComputePipelineStateDesc, cached_pso) == 32);
const _: () = assert!(size_of::<DescriptorHeapDesc>() == 16);
const _: () = assert!(size_of::<QueryHeapDesc>() == 12);
const _: () = assert!(size_of::<CommandQueueDesc>() == 16);
