//! VRAM-resident ring buffers for software mesh-shader emulation on RDNA 1 / GFX10.

#![cfg(windows)]

use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_CPU_PAGE_PROPERTY_UNKNOWN, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_MEMORY_POOL_UNKNOWN, D3D12_RESOURCE_DESC,
    D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12Device,
    ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};

const VERTS_BYTES: u64 = 64 * 1024 * 1024;
const INDICES_BYTES: u64 = 16 * 1024 * 1024;
const PRIMS_BYTES: u64 = 16 * 1024 * 1024;
const ALIGN: u64 = 256;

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

    fn alloc(&mut self, bytes: u64) -> Option<u64> {
        let need = (bytes.max(ALIGN) + ALIGN - 1) & !(ALIGN - 1);
        if need > self.size {
            return None;
        }
        if self.cursor + need > self.size {
            self.cursor = 0;
        }
        let va = self.base_va + self.cursor;
        self.cursor += need;
        Some(va)
    }
}

struct Pool {
    verts: Ring,
    indices: Ring,
    prims: Ring,
}

static POOL: OnceLock<Option<Mutex<Pool>>> = OnceLock::new();

pub(crate) struct Allocation {
    pub(crate) verts_res: ID3D12Resource,
    pub(crate) indices_res: ID3D12Resource,
    pub(crate) verts_va: u64,
    pub(crate) indices_va: u64,
    pub(crate) prims_va: u64,
}

pub(crate) fn alloc(verts_bytes: u64, indices_bytes: u64, prims_bytes: u64) -> Option<Allocation> {
    let lock = POOL
        .get_or_init(|| {
            let host = crate::host::host()?;
            let verts = Ring::new(&host.device, VERTS_BYTES)?;
            let indices = Ring::new(&host.device, INDICES_BYTES)?;
            let prims = Ring::new(&host.device, PRIMS_BYTES)?;
            Some(Mutex::new(Pool {
                verts,
                indices,
                prims,
            }))
        })
        .as_ref()?;
    let mut pool = lock.lock().ok()?;
    let verts_va = pool.verts.alloc(verts_bytes)?;
    let indices_va = pool.indices.alloc(indices_bytes)?;
    let prims_va = pool.prims.alloc(prims_bytes.max(ALIGN))?;
    Some(Allocation {
        verts_res: pool.verts.res.clone(),
        indices_res: pool.indices.res.clone(),
        verts_va,
        indices_va,
        prims_va,
    })
}
