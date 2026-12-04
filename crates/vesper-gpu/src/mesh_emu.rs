//! VRAM-resident ring buffers and GPU indirect-arg translator for software
//! mesh-shader emulation on RDNA 1 / GFX10.

#![cfg(windows)]

use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_CPU_PAGE_PROPERTY_UNKNOWN, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_MEMORY_POOL_UNKNOWN,
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
    D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
    D3D12_SHADER_BYTECODE, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12Device, ID3D12PipelineState,
    ID3D12Resource, ID3D12RootSignature,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::core::s;

const VERTS_BYTES: u64 = 64 * 1024 * 1024;
const INDICES_BYTES: u64 = 16 * 1024 * 1024;
const PRIMS_BYTES: u64 = 16 * 1024 * 1024;
const INDIRECT_BYTES: u64 = 1024 * 1024;
const ALIGN: u64 = 256;

const INDIRECT_PREP_HLSL: &str = r#"
#define RS "RootConstants(num32BitConstants=6, b0), SRV(t0), SRV(t1), UAV(u0)"
cbuffer Params : register(b0) {
    uint src_off;
    uint cnt_off;
    uint has_count;
    uint rec_idx;
    uint cap_groups;
    uint max_prims;
};
ByteAddressBuffer args_buf : register(t0);
ByteAddressBuffer cnt_buf : register(t1);
RWByteAddressBuffer out_buf : register(u0);

[RootSignature(RS)]
[numthreads(1, 1, 1)]
void main() {
    uint3 g = args_buf.Load3(src_off);
    uint gx = (g.y == 0 || g.z == 0) ? 0u : min(g.x, cap_groups);
    if (has_count != 0) {
        uint c = cnt_buf.Load(cnt_off);
        if (rec_idx >= c) {
            gx = 0;
        }
    }
    out_buf.Store3(0, uint3(gx, 1, 1));
    uint idx_cnt = gx * max_prims * 3;
    uint inst_cnt = (gx > 0) ? 1 : 0;
    out_buf.Store4(16, uint4(idx_cnt, inst_cnt, 0, 0));
    out_buf.Store(32, 0);
}
"#;

pub(crate) struct IndirectPrep {
    pub(crate) root: ID3D12RootSignature,
    pub(crate) pso: ID3D12PipelineState,
}

static INDIRECT_PREP: OnceLock<Option<IndirectPrep>> = OnceLock::new();

pub(crate) fn indirect_prep() -> Option<&'static IndirectPrep> {
    INDIRECT_PREP
        .get_or_init(|| {
            let host = crate::host::host()?;
            let mut code: Option<ID3DBlob> = None;
            let mut errors: Option<ID3DBlob> = None;
            // SAFETY: valid HLSL source slice and output blob pointers.
            let compiled = unsafe {
                D3DCompile(
                    INDIRECT_PREP_HLSL.as_ptr().cast(),
                    INDIRECT_PREP_HLSL.len(),
                    s!("mesh_emu_indirect_prep"),
                    None,
                    None,
                    s!("main"),
                    s!("cs_5_1"),
                    0,
                    0,
                    &mut code,
                    Some(&mut errors),
                )
            };
            if let Err(e) = compiled {
                if let Some(errors) = errors {
                    // SAFETY: blob owns its buffer bytes.
                    let text = unsafe {
                        std::slice::from_raw_parts(
                            errors.GetBufferPointer().cast::<u8>(),
                            errors.GetBufferSize(),
                        )
                    };
                    tracing::warn!(
                        "mesh-emu indirect prep HLSL compile failed: {}",
                        String::from_utf8_lossy(text)
                    );
                } else {
                    tracing::warn!("mesh-emu indirect prep HLSL compile failed: {e}");
                }
                return None;
            }
            let code = code?;
            // SAFETY: compiled DXBC blob contains an embedded root signature.
            unsafe {
                let bytes = std::slice::from_raw_parts(
                    code.GetBufferPointer().cast::<u8>(),
                    code.GetBufferSize(),
                );
                let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes).ok()?;
                let pso: ID3D12PipelineState = host
                    .device
                    .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::ManuallyDrop::new(Some(root.clone())),
                        CS: D3D12_SHADER_BYTECODE {
                            pShaderBytecode: bytes.as_ptr().cast(),
                            BytecodeLength: bytes.len(),
                        },
                        ..Default::default()
                    })
                    .ok()?;
                Some(IndirectPrep { root, pso })
            }
        })
        .as_ref()
}

struct Ring {
    res: ID3D12Resource,
    base_va: u64,
    size: u64,
    cursor: u64,
}

impl Ring {
    fn new(device: &ID3D12Device, size: u64) -> Option<Self> {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
            MemoryPoolPreference: D3D12_MEMORY_POOL_UNKNOWN,
            CreationNodeMask: 0,
            VisibleNodeMask: 0,
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Alignment: 0,
            Width: size,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        };
        let mut res: Option<ID3D12Resource> = None;
        // SAFETY: valid device, heap properties, and resource description.
        unsafe {
            device
                .CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                    None,
                    &mut res,
                )
                .ok()?;
        }
        let res = res?;
        // SAFETY: committed buffer resource always has a valid GPU VA.
        let base_va = unsafe { res.GetGPUVirtualAddress() };
        Some(Self {
            res,
            base_va,
            size,
            cursor: 0,
        })
    }

    fn alloc(&mut self, bytes: u64) -> Option<(u64, u64)> {
        let need = (bytes.max(ALIGN) + ALIGN - 1) & !(ALIGN - 1);
        if need > self.size {
            return None;
        }
        if self.cursor + need > self.size {
            self.cursor = 0;
        }
        let offset = self.cursor;
        let va = self.base_va + offset;
        self.cursor += need;
        Some((va, offset))
    }
}

struct Pool {
    verts: Ring,
    indices: Ring,
    prims: Ring,
    indirect: Ring,
}

static POOL: OnceLock<Option<Mutex<Pool>>> = OnceLock::new();

pub(crate) struct Allocation {
    pub(crate) verts_res: ID3D12Resource,
    pub(crate) indices_res: ID3D12Resource,
    pub(crate) indirect_res: ID3D12Resource,
    pub(crate) verts_va: u64,
    pub(crate) indices_va: u64,
    pub(crate) prims_va: u64,
    pub(crate) indirect_va: u64,
    pub(crate) verts_offset: u64,
    pub(crate) indices_offset: u64,
    pub(crate) indirect_offset: u64,
}

pub(crate) fn alloc(verts_bytes: u64, indices_bytes: u64, prims_bytes: u64) -> Option<Allocation> {
    let lock = POOL
        .get_or_init(|| {
            let host = crate::host::host()?;
            let verts = Ring::new(&host.device, VERTS_BYTES)?;
            let indices = Ring::new(&host.device, INDICES_BYTES)?;
            let prims = Ring::new(&host.device, PRIMS_BYTES)?;
            let indirect = Ring::new(&host.device, INDIRECT_BYTES)?;
            Some(Mutex::new(Pool {
                verts,
                indices,
                prims,
                indirect,
            }))
        })
        .as_ref()?;
    let mut pool = lock.lock().ok()?;
    let (verts_va, verts_offset) = pool.verts.alloc(verts_bytes)?;
    let (indices_va, indices_offset) = pool.indices.alloc(indices_bytes)?;
    let (prims_va, _) = pool.prims.alloc(prims_bytes.max(ALIGN))?;
    let (indirect_va, indirect_offset) = pool.indirect.alloc(ALIGN)?;
    Some(Allocation {
        verts_res: pool.verts.res.clone(),
        indices_res: pool.indices.res.clone(),
        indirect_res: pool.indirect.res.clone(),
        verts_va,
        indices_va,
        prims_va,
        indirect_va,
        verts_offset,
        indices_offset,
        indirect_offset,
    })
}

struct Readback {
    res: ID3D12Resource,
    ptr: usize,
    stride: u32,
    has_data: bool,
    dumps_left: u32,
}

static READBACK: OnceLock<Option<Mutex<Readback>>> = OnceLock::new();
static DUMP_TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(crate) fn maybe_dump(
    l: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    alloc: &Allocation,
    verts_bytes: u64,
    indices_bytes: u64,
    vertex_stride: u32,
) {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    if !*ENABLED.get_or_init(|| std::env::var_os("VESPER_MESH_EMU_DUMP").is_some_and(|v| v == "1")) {
        return;
    }
    let tick = DUMP_TICK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if tick >= 2 && tick % 100 != 0 {
        return;
    }
    let Some(lock) = READBACK.get_or_init(|| {
        use windows::Win32::Graphics::Direct3D12::*;
        let host = crate::host::host()?;
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_READBACK,
            CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
            MemoryPoolPreference: D3D12_MEMORY_POOL_UNKNOWN,
            CreationNodeMask: 0,
            VisibleNodeMask: 0,
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Alignment: 0,
            Width: 4096,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_UNKNOWN,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_NONE,
        };
        let mut res: Option<ID3D12Resource> = None;
        unsafe {
            host.device
                .CreateCommittedResource(
                    &heap,
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    None,
                    &mut res,
                )
                .ok()?;
        }
        let res = res?;
        let mut mapped: *mut std::ffi::c_void = std::ptr::null_mut();
        unsafe { res.Map(0, None, Some(&mut mapped)).ok()? };
        Some(Mutex::new(Readback {
            res,
            ptr: mapped as usize,
            stride: 16,
            has_data: false,
            dumps_left: 5,
        }))
    }).as_ref() else {
        return;
    };
    let Ok(mut rb) = lock.lock() else { return };
    if rb.dumps_left == 0 {
        return;
    }
    if rb.has_data {
        let base = rb.ptr as *const u8;
        let ind = unsafe { std::slice::from_raw_parts(base.add(3072) as *const u32, 10) };
        let idx0 = unsafe { std::slice::from_raw_parts(base.add(2048) as *const u32, 12) };
        let v0 = unsafe { std::slice::from_raw_parts(base as *const f32, 4) };
        tracing::warn!("mesh-emu dump: idx0={:?} v0={:?}", idx0, v0);
        if ind[0] > 0 {
            let idx_all = unsafe { std::slice::from_raw_parts(base.add(2048) as *const u32, 255) };
            if let Some((t, tri)) = idx_all
                .chunks_exact(3)
                .enumerate()
                .find(|(_, c)| c[0] != c[1] && c[1] != c[2] && c[0] != c[2])
            {
                let stride = rb.stride.max(16) as usize;
                let rows = (stride / 16).max(1);
                let mut any_row = false;
                for r in 0..rows {
                    let off0 = (tri[0] as usize).saturating_mul(stride) + r * 16;
                    if off0 + 16 <= 2048 {
                        let f0 = unsafe { std::slice::from_raw_parts(base.add(off0) as *const f32, 4) };
                        if r == 0 || f0.iter().any(|&x| x.is_finite() && x != 0.0) {
                            any_row = true;
                            let mut verts_str = String::new();
                            for &vi in tri {
                                let off = (vi as usize).saturating_mul(stride) + r * 16;
                                if off + 16 <= 2048 {
                                    let f = unsafe { std::slice::from_raw_parts(base.add(off) as *const f32, 4) };
                                    let inv_w = if f[3] != 0.0 { 1.0 / f[3] } else { 0.0 };
                                    verts_str.push_str(&format!(
                                        "v{vi}=({:.3},{:.3},{:.3},{:.3}) ndc=({:.2},{:.2},{:.3}) ",
                                        f[0], f[1], f[2], f[3], f[0] * inv_w, f[1] * inv_w, f[2] * inv_w
                                    ));
                                } else {
                                    verts_str.push_str(&format!("v{vi}=OOB "));
                                }
                            }
                            tracing::warn!(
                                "mesh-emu dump: stride={} row={} tri#{t}={:?} {}",
                                stride, r, tri, verts_str
                            );
                        }
                    }
                }
                if any_row {
                    rb.dumps_left -= 1;
                    if rb.dumps_left == 0 {
                        return;
                    }
                }
            }
        }
    }
    use windows::Win32::Graphics::Direct3D12::*;
    let mk = |res: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES| {
        D3D12_RESOURCE_BARRIER {
            Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
            Anonymous: D3D12_RESOURCE_BARRIER_0 {
                Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                    pResource: std::mem::ManuallyDrop::new(Some(res.clone())),
                    Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                    StateBefore: before,
                    StateAfter: after,
                }),
            },
        }
    };
    let to_src = [
        mk(&alloc.verts_res, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_SOURCE),
        mk(&alloc.indices_res, D3D12_RESOURCE_STATE_INDEX_BUFFER, D3D12_RESOURCE_STATE_COPY_SOURCE),
    ];
    let back = [
        mk(&alloc.verts_res, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
        mk(&alloc.indices_res, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_INDEX_BUFFER),
    ];
    unsafe {
        l.ResourceBarrier(&to_src);
        l.CopyBufferRegion(&rb.res, 0, &alloc.verts_res, alloc.verts_offset, verts_bytes.min(2048));
        l.CopyBufferRegion(&rb.res, 2048, &alloc.indices_res, alloc.indices_offset, indices_bytes.min(1024));
        l.ResourceBarrier(&back);
    }
    rb.stride = vertex_stride;
    rb.has_data = true;
}