//! Cuvee's frame generator on D3D12: the objects it makes and the commands
//! it records, as [`cuvee_ngx::generator`] decides them.
//!
//! It records into the caller's command lists and never submits, waits or
//! creates a queue. All of its work runs on the queue that executes those
//! lists, in recording order.
//!
//! It reads the game's textures only by copying them into its own, with no
//! barrier on the game's beyond the state the caller names. Each output is
//! written by a copy and left in the state it was in.

use std::ffi::c_void;
use std::ptr;

use cuvee_ngx::dxgi::Family;
use cuvee_ngx::dxil::Pass;
use cuvee_ngx::generator::{
    self, FIRST_ROOT_UAV, Generate, Inputs, MAX_PHASES, ROOT_CONSTANTS, ROOT_UAVS, Refusal,
    SET_SIZE, SETS, STAMPS_PER_FRAME, Schedule, Shape, Texture,
};

use crate::d3d12::*;

/// `E_NOTIMPL`: inputs the generator cannot handle. The caller should hand
/// those frames to another generator rather than fail them.
pub const E_UNSUPPORTED: HResult = 0x8000_4001_u32 as HResult;
/// `E_INVALIDARG`.
pub const E_INVALIDARG: HResult = 0x8007_0057_u32 as HResult;
/// `E_POINTER`: a required object was null.
pub const E_POINTER: HResult = 0x8000_4003_u32 as HResult;

fn refused(refusal: Refusal) -> HResult {
    match refusal {
        Refusal::Unsupported => E_UNSUPPORTED,
        Refusal::InvalidArgument => E_INVALIDARG,
    }
}

/// Fails with `hr` when it is a failure.
fn check(hr: HResult) -> Result<(), HResult> {
    if hr < 0 { Err(hr) } else { Ok(()) }
}

/// Calls method `$method` of the COM object `$object` with the arguments
/// given. Only inside `unsafe`: the object must be live and of the type its
/// pointer says.
macro_rules! com {
    ($object:expr, $method:ident $(, $arg:expr)* $(,)?) => {{
        let object = $object;
        ((*(*object).vtbl).$method)(object $(, $arg)*)
    }};
}

/// One real frame's inputs, as NGX's DLSSG parameters give them.
#[derive(Clone, Copy, Debug)]
pub struct FrameInputs {
    /// `DLSSG.Backbuffer`, or `DLSSG.HUDLess` when the game gives it.
    pub colour: *mut Resource,
    /// `DLSSG.Depth`.
    pub depth: *mut Resource,
    /// `DLSSG.MVecs`, pointing from a pixel to where it was.
    pub motion: *mut Resource,
    /// A UI layer laid over every phase (alpha is coverage), or null.
    pub ui: *mut Resource,
    /// `DLSSG.MvecScaleX` and `Y`: motion vector units to pixels.
    pub motion_scale: (f32, f32),
    /// `DLSSG.DepthInverted`: larger depth is nearer.
    pub depth_inverted: bool,
    /// The `D3D12_RESOURCE_STATES` all four are in when the generate's list runs.
    pub state: i32,
}

/// What `resource` is, as the generator needs it.
///
/// # Safety
/// `resource` is a live `ID3D12Resource`.
unsafe fn describe(resource: *mut Resource) -> Texture {
    let mut desc = ResourceDesc::default();
    // SAFETY: the caller's contract; GetDesc writes the description to the
    // place given as its second argument.
    unsafe { com!(resource, get_desc, &raw mut desc) };
    Texture {
        plain: desc.dimension == RESOURCE_DIMENSION_TEXTURE2D
            && desc.depth_or_array_size == 1
            && desc.mip_levels == 1
            && desc.sample_count == 1,
        width: desc.width,
        height: desc.height,
        format: desc.format,
    }
}

/// The descriptions of a frame's inputs.
///
/// # Safety
/// Each non-null resource in `inputs` is live.
unsafe fn describe_inputs(inputs: &FrameInputs) -> Result<Inputs, HResult> {
    if inputs.colour.is_null() || inputs.depth.is_null() || inputs.motion.is_null() {
        return Err(E_POINTER);
    }
    // SAFETY: the caller's contract, for each resource checked non-null.
    unsafe {
        Ok(Inputs {
            colour: describe(inputs.colour),
            depth: describe(inputs.depth),
            motion: describe(inputs.motion),
            ui: (!inputs.ui.is_null()).then(|| describe(inputs.ui)),
        })
    }
}

/// Releases a COM object if there is one, and forgets it.
///
/// # Safety
/// `object` is null or a live COM object this code holds a reference to.
unsafe fn release<T>(object: &mut *mut T) {
    if !object.is_null() {
        // SAFETY: the caller's contract; every interface begins with
        // IUnknown's methods.
        unsafe { com!(object.cast::<Unknown>(), release) };
    }
    *object = ptr::null_mut();
}

/// A transition barrier over all of `resource`, unless the states match.
///
/// # Safety
/// `list` is a command list open for recording; `resource` is live.
unsafe fn transition(
    list: *mut GraphicsCommandList,
    resource: *mut Resource,
    before: i32,
    after: i32,
) {
    if before == after {
        return;
    }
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
    // SAFETY: the caller's contract.
    unsafe { com!(list, resource_barrier, 1, &raw const barrier) };
}

/// A UAV barrier over every UAV: each pass reads what the one before wrote.
///
/// # Safety
/// `list` is a command list open for recording.
unsafe fn uav_barrier(list: *mut GraphicsCommandList) {
    let barrier = ResourceBarrier {
        kind: RESOURCE_BARRIER_TYPE_UAV,
        flags: 0,
        of: BarrierOf {
            uav: UavBarrier {
                resource: ptr::null_mut(),
            },
        },
    };
    // SAFETY: the caller's contract.
    unsafe { com!(list, resource_barrier, 1, &raw const barrier) };
}

/// Copies `source`, in `state`, into one of the generator's input copies,
/// which the passes otherwise read, and returns both to their states.
///
/// # Safety
/// `list` is open for recording; both resources are live and alike.
unsafe fn copy_in(
    list: *mut GraphicsCommandList,
    state: i32,
    source: *mut Resource,
    copy: *mut Resource,
) {
    // SAFETY: the caller's contract.
    unsafe {
        transition(list, source, state, state::COPY_SOURCE);
        transition(
            list,
            copy,
            state::NON_PIXEL_SHADER_RESOURCE,
            state::COPY_DEST,
        );
        com!(list, copy_resource, copy, source);
        transition(
            list,
            copy,
            state::COPY_DEST,
            state::NON_PIXEL_SHADER_RESOURCE,
        );
        transition(list, source, state::COPY_SOURCE, state);
    }
}

/// The generator: its textures, buffers, pipelines and descriptors, and
/// its [`Schedule`].
pub struct Generator {
    device: *mut Device,
    shape: Shape,
    schedule: Schedule,
    inputs: Option<FrameInputs>,
    root_signature: *mut Unknown,
    pipelines: [*mut Unknown; Pass::ALL.len()],
    heap: *mut DescriptorHeap,
    gpu_start: GpuDescriptorHandle,
    increment: u32,
    /// Copies of the inputs, two slots, which alternate frame by frame.
    colour: [*mut Resource; 2],
    depth: [*mut Resource; 2],
    motion: [*mut Resource; 2],
    ui: *mut Resource,
    /// Each phase's frame, which the passes write and copy-outs read.
    phases: [*mut Resource; MAX_PHASES],
    root_uavs: [*mut Resource; ROOT_UAVS],
    queries: *mut Unknown,
    stamps: *mut Resource,
    /// The readback of `stamps`, mapped for the generator's life.
    stamps_cpu: *mut u64,
}

impl Generator {
    /// Makes a generator on `device`, sized and typed from `first`. Later
    /// inputs must have the same sizes and formats; make a new generator
    /// when they change.
    ///
    /// # Safety
    /// `device` is a live `ID3D12Device`, and each non-null resource in
    /// `first` a live resource of it.
    pub unsafe fn new(device: *mut Device, first: &FrameInputs) -> Result<Self, HResult> {
        if device.is_null() {
            return Err(E_POINTER);
        }
        // SAFETY: the caller's contract.
        let described = unsafe { describe_inputs(first)? };
        let shape = Shape::new(&described).map_err(refused)?;
        // SAFETY: the caller's contract; the generator keeps the device
        // until it is dropped.
        unsafe { com!(device.cast::<Unknown>(), add_ref) };
        let mut generator = Self {
            device,
            shape,
            schedule: Schedule::default(),
            inputs: None,
            root_signature: ptr::null_mut(),
            pipelines: [ptr::null_mut(); Pass::ALL.len()],
            heap: ptr::null_mut(),
            gpu_start: GpuDescriptorHandle::default(),
            increment: 0,
            colour: [ptr::null_mut(); 2],
            depth: [ptr::null_mut(); 2],
            motion: [ptr::null_mut(); 2],
            ui: ptr::null_mut(),
            phases: [ptr::null_mut(); MAX_PHASES],
            root_uavs: [ptr::null_mut(); ROOT_UAVS],
            queries: ptr::null_mut(),
            stamps: ptr::null_mut(),
            stamps_cpu: ptr::null_mut(),
        };
        // SAFETY: the device is live; on failure, drop releases what was made.
        unsafe { generator.make()? };
        Ok(generator)
    }

    /// Makes every object the generator records with.
    ///
    /// # Safety
    /// `self.device` is live.
    unsafe fn make(&mut self) -> Result<(), HResult> {
        let device = self.device;
        let shape = self.shape;
        // SAFETY: the device is live (the caller's contract). Each call is
        // given pointers to locals that outlive it and a place for the
        // object it makes, which self then holds and releases on drop.
        unsafe {
            let root = Pass::Clear.dxil();
            check(com!(
                device,
                create_root_signature,
                0,
                root.as_ptr().cast(),
                root.len(),
                &IID_ROOT_SIGNATURE,
                (&raw mut self.root_signature).cast()
            ))?;
            for (pass, pipeline) in Pass::ALL.iter().zip(self.pipelines.iter_mut()) {
                let code = pass.dxil();
                let desc = ComputePipelineStateDesc {
                    root_signature: self.root_signature,
                    cs: ShaderBytecode {
                        bytecode: code.as_ptr().cast(),
                        length: code.len(),
                    },
                    node_mask: 0,
                    cached_pso: ShaderBytecode {
                        bytecode: ptr::null(),
                        length: 0,
                    },
                    flags: 0,
                };
                check(com!(
                    device,
                    create_compute_pipeline_state,
                    &raw const desc,
                    &IID_PIPELINE_STATE,
                    (pipeline as *mut *mut Unknown).cast()
                ))?;
            }
            for slot in 0..2 {
                self.colour[slot] = self.texture(
                    shape.colour.typeless,
                    false,
                    state::NON_PIXEL_SHADER_RESOURCE,
                )?;
                self.depth[slot] = self.texture(
                    shape.depth.typeless,
                    false,
                    state::NON_PIXEL_SHADER_RESOURCE,
                )?;
                self.motion[slot] = self.texture(
                    shape.motion.typeless,
                    false,
                    state::NON_PIXEL_SHADER_RESOURCE,
                )?;
            }
            if let Some(ui) = shape.ui {
                self.ui = self.texture(ui.typeless, false, state::NON_PIXEL_SHADER_RESOURCE)?;
            }
            for i in 0..MAX_PHASES {
                self.phases[i] =
                    self.texture(shape.colour.typeless, true, state::UNORDERED_ACCESS)?;
            }
            for (i, size) in shape.root_uav_sizes().into_iter().enumerate() {
                self.root_uavs[i] = self.buffer(
                    HEAP_TYPE_DEFAULT,
                    size,
                    RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                    state::COMMON,
                )?;
            }
            let stamp_count = u32::try_from(generator::GPU_RING).unwrap_or(0) * STAMPS_PER_FRAME;
            let query_desc = QueryHeapDesc {
                kind: QUERY_HEAP_TYPE_TIMESTAMP,
                count: stamp_count,
                node_mask: 0,
            };
            check(com!(
                device,
                create_query_heap,
                &raw const query_desc,
                &IID_QUERY_HEAP,
                (&raw mut self.queries).cast()
            ))?;
            let stamp_bytes = u64::from(stamp_count) * size_of::<u64>() as u64;
            self.stamps = self.buffer(HEAP_TYPE_READBACK, stamp_bytes, 0, state::COPY_DEST)?;
            let mut mapped: *mut c_void = ptr::null_mut();
            check(com!(self.stamps, map, 0, ptr::null(), &raw mut mapped))?;
            self.stamps_cpu = mapped.cast();
            for i in 0..stamp_count as usize {
                self.stamps_cpu.add(i).write_volatile(0);
            }
            let heap_desc = DescriptorHeapDesc {
                kind: DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                num_descriptors: SETS * SET_SIZE,
                flags: DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                node_mask: 0,
            };
            check(com!(
                device,
                create_descriptor_heap,
                &raw const heap_desc,
                &IID_DESCRIPTOR_HEAP,
                (&raw mut self.heap).cast()
            ))?;
            let mut cpu_start = CpuDescriptorHandle::default();
            com!(
                self.heap,
                get_cpu_descriptor_handle_for_heap_start,
                &raw mut cpu_start
            );
            com!(
                self.heap,
                get_gpu_descriptor_handle_for_heap_start,
                &raw mut self.gpu_start
            );
            self.increment = com!(
                device,
                get_descriptor_handle_increment_size,
                DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV
            );
            self.write_sets(cpu_start);
        }
        Ok(())
    }

    /// Writes both descriptor sets, once. Set s reads slot s as the newest
    /// frame and the other slot as the previous one: t0 to t5 are previous
    /// and newest colour, depth and motion, t6 the UI layer, t7 the newest
    /// colour, and u0 to u2 the phases. Without a UI layer the composite
    /// pass is skipped, and t6 still names a valid texture.
    ///
    /// # Safety
    /// The device, heap and textures are live.
    unsafe fn write_sets(&self, cpu_start: CpuDescriptorHandle) {
        let shape = self.shape;
        let place = |i: u32| CpuDescriptorHandle {
            ptr: cpu_start.ptr + i as usize * self.increment as usize,
        };
        let srv = |resource: *mut Resource, family: Family, i: u32| {
            let desc = ShaderResourceViewDesc {
                format: family.view,
                view_dimension: SRV_DIMENSION_TEXTURE2D,
                shader_4_component_mapping: DEFAULT_SHADER_4_COMPONENT_MAPPING,
                of: SrvOf {
                    texture2d: Tex2dSrv {
                        most_detailed_mip: 0,
                        mip_levels: 1,
                        plane_slice: 0,
                        resource_min_lod_clamp: 0.0,
                    },
                },
            };
            // SAFETY: the caller's contract; the view is written into the heap.
            unsafe {
                com!(
                    self.device,
                    create_shader_resource_view,
                    resource,
                    &raw const desc,
                    place(i)
                )
            };
        };
        for set in 0..SETS {
            let (base, newest, previous) = (set * SET_SIZE, set as usize, (set ^ 1) as usize);
            srv(self.colour[previous], shape.colour, base);
            srv(self.colour[newest], shape.colour, base + 1);
            srv(self.depth[previous], shape.depth, base + 2);
            srv(self.depth[newest], shape.depth, base + 3);
            srv(self.motion[previous], shape.motion, base + 4);
            srv(self.motion[newest], shape.motion, base + 5);
            match shape.ui {
                Some(ui) => srv(self.ui, ui, base + 6),
                None => srv(self.colour[newest], shape.colour, base + 6),
            }
            srv(self.colour[newest], shape.colour, base + 7);
            for (i, phase) in self.phases.iter().enumerate() {
                let desc = UnorderedAccessViewDesc {
                    format: shape.colour.view,
                    view_dimension: UAV_DIMENSION_TEXTURE2D,
                    of: UavOf {
                        texture2d: Tex2dUav {
                            mip_slice: 0,
                            plane_slice: 0,
                        },
                    },
                };
                let at = place(base + 8 + i as u32);
                // SAFETY: the caller's contract; the view is written into the heap.
                unsafe {
                    com!(
                        self.device,
                        create_unordered_access_view,
                        *phase,
                        ptr::null_mut(),
                        &raw const desc,
                        at
                    )
                };
            }
        }
    }

    /// A texture of the generator's size, in `state`.
    ///
    /// # Safety
    /// The device is live.
    unsafe fn texture(&self, format: i32, uav: bool, state: i32) -> Result<*mut Resource, HResult> {
        let desc = ResourceDesc {
            dimension: RESOURCE_DIMENSION_TEXTURE2D,
            alignment: 0,
            width: u64::from(self.shape.width),
            height: self.shape.height,
            depth_or_array_size: 1,
            mip_levels: 1,
            format,
            sample_count: 1,
            sample_quality: 0,
            layout: 0,
            flags: if uav {
                RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                0
            },
        };
        // SAFETY: the caller's contract.
        unsafe { self.committed(HEAP_TYPE_DEFAULT, &desc, state) }
    }

    /// A buffer of `size` bytes on `heap`, in `state`.
    ///
    /// # Safety
    /// The device is live.
    unsafe fn buffer(
        &self,
        heap: i32,
        size: u64,
        flags: i32,
        state: i32,
    ) -> Result<*mut Resource, HResult> {
        let desc = ResourceDesc {
            dimension: RESOURCE_DIMENSION_BUFFER,
            alignment: 0,
            width: size,
            height: 1,
            depth_or_array_size: 1,
            mip_levels: 1,
            format: 0,
            sample_count: 1,
            sample_quality: 0,
            layout: TEXTURE_LAYOUT_ROW_MAJOR,
            flags,
        };
        // SAFETY: the caller's contract.
        unsafe { self.committed(heap, &desc, state) }
    }

    /// # Safety
    /// The device is live.
    unsafe fn committed(
        &self,
        heap: i32,
        desc: &ResourceDesc,
        state: i32,
    ) -> Result<*mut Resource, HResult> {
        let properties = HeapProperties {
            kind: heap,
            cpu_page_property: 0,
            memory_pool_preference: 0,
            creation_node_mask: 1,
            visible_node_mask: 1,
        };
        let mut resource: *mut Resource = ptr::null_mut();
        // SAFETY: the caller's contract; the arguments are locals that
        // outlive the call.
        check(unsafe {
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
        })?;
        Ok(resource)
    }

    /// Takes this real frame's inputs. They are read when the generate's
    /// list runs.
    ///
    /// # Safety
    /// Each non-null resource in `inputs` is a live resource of the device,
    /// and stays live until the lists of the generate that reads it have run.
    pub unsafe fn set_inputs(&mut self, inputs: &FrameInputs) -> Result<(), HResult> {
        // SAFETY: the caller's contract.
        let described = unsafe { describe_inputs(inputs)? };
        self.shape.check(&described).map_err(refused)?;
        self.inputs = Some(*inputs);
        self.schedule.set_inputs();
        Ok(())
    }

    /// Records into `list` copies of this frame's inputs, then a phase at
    /// each of `t`, each between the previous real frame (0) and this one
    /// (1). After [`Self::new`] or [`Self::reset`] there is no previous
    /// frame, so every phase is this frame.
    ///
    /// # Safety
    /// `list` is a graphics command list of the device, open for recording,
    /// which executes on a queue after every list of earlier generates.
    pub unsafe fn generate(
        &mut self,
        list: *mut GraphicsCommandList,
        t: &[f32],
    ) -> Result<(), HResult> {
        if list.is_null() {
            return Err(E_POINTER);
        }
        let inputs = self.inputs.ok_or(E_INVALIDARG)?;
        let ui = !inputs.ui.is_null() && !self.ui.is_null();
        let plan = self.schedule.generate(t.len(), ui).map_err(refused)?;
        // SAFETY: the caller's contract for the list and inputs; the
        // generator's own objects live as long as it does.
        unsafe { self.record(list, &inputs, &plan, t) };
        Ok(())
    }

    /// # Safety
    /// As [`Self::generate`].
    unsafe fn record(
        &mut self,
        list: *mut GraphicsCommandList,
        inputs: &FrameInputs,
        plan: &Generate,
        t: &[f32],
    ) {
        let slot = plan.slot;
        let state = inputs.state;
        // Zeros mark the stamps as not yet run. The slot's last frame ran
        // GPU_RING generates ago and has finished.
        let stamp = plan.stamp as usize;
        // SAFETY: the caller's contract. The stamps are mapped for the
        // generator's life, and `stamp + 1` is inside the ring.
        unsafe {
            self.stamps_cpu.add(stamp).write_volatile(0);
            self.stamps_cpu.add(stamp + 1).write_volatile(0);
            com!(
                list,
                end_query,
                self.queries,
                QUERY_TYPE_TIMESTAMP,
                plan.stamp
            );
            copy_in(list, state, inputs.colour, self.colour[slot]);
            copy_in(list, state, inputs.depth, self.depth[slot]);
            copy_in(list, state, inputs.motion, self.motion[slot]);
            if plan.ui {
                copy_in(list, state, inputs.ui, self.ui);
            }
            match &plan.passes {
                None => {
                    for &phase in &self.phases[..t.len()] {
                        transition(list, phase, state::UNORDERED_ACCESS, state::COPY_DEST);
                        transition(
                            list,
                            self.colour[slot],
                            state::NON_PIXEL_SHADER_RESOURCE,
                            state::COPY_SOURCE,
                        );
                        com!(list, copy_resource, phase, self.colour[slot]);
                        transition(
                            list,
                            self.colour[slot],
                            state::COPY_SOURCE,
                            state::NON_PIXEL_SHADER_RESOURCE,
                        );
                        transition(list, phase, state::COPY_DEST, state::UNORDERED_ACCESS);
                    }
                }
                Some(passes) => {
                    com!(list, set_descriptor_heaps, 1, &raw const self.heap);
                    com!(list, set_compute_root_signature, self.root_signature);
                    let table = GpuDescriptorHandle {
                        ptr: self.gpu_start.ptr
                            + slot as u64 * u64::from(SET_SIZE) * u64::from(self.increment),
                    };
                    com!(list, set_compute_root_descriptor_table, 1, table);
                    for (i, &uav) in self.root_uavs.iter().enumerate() {
                        let address = com!(uav, get_gpu_virtual_address);
                        com!(
                            list,
                            set_compute_root_unordered_access_view,
                            FIRST_ROOT_UAV + i as u32,
                            address
                        );
                    }
                    let constants =
                        self.shape
                            .constants(t, inputs.motion_scale, inputs.depth_inverted);
                    com!(
                        list,
                        set_compute_root_32bit_constants,
                        0,
                        ROOT_CONSTANTS as u32,
                        constants.as_ptr().cast(),
                        0
                    );
                    let (x, y) = self.shape.groups();
                    for &pass in passes {
                        com!(list, set_pipeline_state, self.pipelines[pass as usize]);
                        com!(list, dispatch, x, y, 1);
                        uav_barrier(list);
                    }
                }
            }
            com!(
                list,
                end_query,
                self.queries,
                QUERY_TYPE_TIMESTAMP,
                plan.stamp + 1
            );
            com!(
                list,
                resolve_query_data,
                self.queries,
                QUERY_TYPE_TIMESTAMP,
                plan.stamp,
                STAMPS_PER_FRAME,
                self.stamps,
                u64::from(plan.stamp) * size_of::<u64>() as u64
            );
        }
    }

    /// Records into `list` a copy of phase `phase` (an index into the last
    /// generate's `t`) into `output`, which is in `output_state` when the
    /// list runs and is left in it.
    ///
    /// # Safety
    /// `list` is open for recording and executes after the generate's list
    /// on the same queue; `output` is a live resource of the device.
    pub unsafe fn copy_out(
        &mut self,
        list: *mut GraphicsCommandList,
        phase: usize,
        output: *mut Resource,
        output_state: i32,
    ) -> Result<(), HResult> {
        if list.is_null() || output.is_null() {
            return Err(E_POINTER);
        }
        self.schedule.check_phase(phase).map_err(refused)?;
        // SAFETY: the caller's contract.
        let described = unsafe { describe(output) };
        self.shape.check_output(&described).map_err(refused)?;
        let frame = self.phases[phase];
        // SAFETY: the caller's contract; the phase's texture is the generator's.
        unsafe {
            transition(list, frame, state::UNORDERED_ACCESS, state::COPY_SOURCE);
            transition(list, output, output_state, state::COPY_DEST);
            com!(list, copy_resource, output, frame);
            transition(list, output, state::COPY_DEST, output_state);
            transition(list, frame, state::COPY_SOURCE, state::UNORDERED_ACCESS);
        }
        Ok(())
    }

    /// GPU time, in milliseconds, of the work the generate
    /// [`generator::GPU_LAG`] calls back recorded (its copies and passes;
    /// copy-outs are not counted), read without waiting. `frequency` is the
    /// timestamp frequency of the queue the lists run on. None when that
    /// generate has not run yet, or there is none.
    pub fn last_gpu_ms(&self, frequency: u64) -> Result<Option<f32>, HResult> {
        if frequency == 0 {
            return Err(E_INVALIDARG);
        }
        let Some(stamp) = self.schedule.lagged_stamp() else {
            return Ok(None);
        };
        // SAFETY: the stamps are mapped for the generator's life, and
        // `stamp + 1` is inside the ring. The GPU writes them; volatile
        // reads see what it last wrote.
        let (start, end) = unsafe {
            (
                self.stamps_cpu.add(stamp as usize).read_volatile(),
                self.stamps_cpu.add(stamp as usize + 1).read_volatile(),
            )
        };
        Ok(generator::gpu_ms(start, end, frequency))
    }

    /// Forgets the previous real frame (`DLSSG.Reset`), so the next
    /// generate starts over.
    pub fn reset(&mut self) {
        self.schedule.reset();
    }
}

impl Drop for Generator {
    /// Releases everything the generator made. The GPU must have finished
    /// every list that used it.
    fn drop(&mut self) {
        // SAFETY: each pointer is null or an object this generator made or
        // took a reference to, released once and then forgotten.
        unsafe {
            for pipeline in &mut self.pipelines {
                release(pipeline);
            }
            for texture in self
                .colour
                .iter_mut()
                .chain(&mut self.depth)
                .chain(&mut self.motion)
            {
                release(texture);
            }
            for texture in self.phases.iter_mut().chain(&mut self.root_uavs) {
                release(texture);
            }
            if !self.stamps_cpu.is_null() {
                com!(self.stamps, unmap, 0, ptr::null());
            }
            release(&mut self.stamps);
            release(&mut self.queries);
            release(&mut self.ui);
            release(&mut self.heap);
            release(&mut self.root_signature);
            release(&mut self.device);
        }
    }
}
