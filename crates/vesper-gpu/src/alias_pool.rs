//! Single-heap conflict-graph aliasing pool for transient GPU-written textures
//! (render targets, depth-stencil buffers, and UAV textures) placed over shared
//! console physical pages (`VESPER_ALIAS_RT_POOL`, on by default; `0` off).
//!
//! Console titles map one physical page section into many transient texture
//! virtual addresses, reusing the same physical pages across non-overlapping
//! render passes while issuing enhanced barriers with `LAYOUT_UNDEFINED` /
//! `FLAG_DISCARD` on pass activation. Giving each placed texture an independent
//! `CreateCommittedResource` multiplies VRAM and WDDM commit by the title's
//! virtual aliasing factor (often 4x-5x).
//!
//! Proof of lifetime disjointness:
//! - If two GPU-written resources `A` and `B` backed by the same physical
//!   section are EVER live simultaneously, their console physical page sets
//!   MUST be disjoint (`P(A) ∩ P(B) == ∅`).
//! - Conversely, if `P(A) ∩ P(B) != ∅` and their virtual address ranges are
//!   disjoint (not a format-cast view at the same VA), their pass lifetimes are
//!   disjoint and they may safely overlap inside one Tier-2 `ID3D12Heap`.
//!
//! Every placed texture in this pool rests in a fixed deterministic D3D12
//! resource state (`rest_state`) between command lists (and before any
//! intra-list handoff), so both cross-list preludes and intra-list discard
//! barriers can emit spec-exact legacy `AliasingBarrier` + `Transition` +
//! `DiscardResource` sequences without ever mixing legacy and enhanced texture
//! barriers on one command list.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

const KIB_64: u64 = 64 << 10;
const MIB_4: u64 = 4 << 20;
const MIB_64: u64 = 64 << 20;
const MIB_128: u64 = 128 << 20;

const FLAG_TARGET: u32 = 1;
const FLAG_DEPTH: u32 = 2;
const FLAG_DENY_SRV: u32 = 8;

/// Live aliased placed textures count.
static PLACED_LIVE: AtomicU64 = AtomicU64::new(0);
/// Sum of PC allocation bytes of all live aliased placed textures (virtual footprint).
static PLACED_VIRTUAL_BYTES: AtomicU64 = AtomicU64::new(0);
/// Sum of physical Tier-2 `ID3D12Heap` bytes currently allocated.
static HEAP_BYTES: AtomicU64 = AtomicU64::new(0);
/// Number of physical Tier-2 `ID3D12Heap`s currently alive.
static HEAP_COUNT: AtomicU64 = AtomicU64::new(0);
/// Total aliasing barriers emitted for pool handoffs.
static ALIAS_BARRIERS: AtomicU64 = AtomicU64::new(0);
/// Total `DiscardResource` calls emitted for pool handoffs.
static ALIAS_DISCARDS: AtomicU64 = AtomicU64::new(0);
/// Bytes of `DEPTH | UNORDERED` textures in aliased sections left committed.
static SKIPPED_DEPTH_UAV_BYTES: AtomicU64 = AtomicU64::new(0);
/// Monotonic placement ID generator.
static NEXT_ENTRY_ID: AtomicU64 = AtomicU64::new(1);
/// Monotonic section pool ID generator.
static NEXT_POOL_ID: AtomicUsize = AtomicUsize::new(1);

/// Whether the Tier-2 transient RT/DSV/UAV aliasing pool is enabled
/// (`VESPER_ALIAS_RT_POOL`, on by default; `0` disables).
pub(crate) fn on() -> bool {
    crate::toggled!("VESPER_ALIAS_RT_POOL")
}

/// Whether `device` supports `D3D12_RESOURCE_HEAP_TIER_2`, which allows mixing
/// render targets, depth-stencil textures, and non-RT UAV textures in one heap.
pub(crate) fn tier2_supported(device: &ID3D12Device) -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| {
        let mut opts = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
        // SAFETY: plain feature query into our own initialized struct.
        let ok = unsafe {
            device.CheckFeatureSupport(
                D3D12_FEATURE_D3D12_OPTIONS,
                (&raw mut opts).cast(),
                size_of_val(&opts) as u32,
            )
        }
        .is_ok();
        let supported = ok && opts.ResourceHeapTier.0 >= D3D12_RESOURCE_HEAP_TIER_2.0;
        tracing::info!(
            supported,
            tier = opts.ResourceHeapTier.0,
            "D3D12 Tier-2 transient RT aliasing pool (VESPER_ALIAS_RT_POOL)"
        );
        supported
    })
}

/// Deterministic resting `D3D12_RESOURCE_STATES` for an aliased texture between
/// command lists and after deactivation.
///
/// - Relaxed-castable (`CreatePlacedResource2`) textures start in `COMMON (0)`
///   and never carry `ALLOW_DEPTH_STENCIL`, so `COMMON` is valid both initially
///   and for bindless SRV implicit promotion.
/// - All other shader-readable textures (including depth-stencil textures,
///   which cannot implicitly promote from `COMMON`) rest in
///   `NON_PIXEL_SHADER_RESOURCE | PIXEL_SHADER_RESOURCE (0xC0)` so bindless
///   cross-list SRV reads require zero implicit promotion.
/// - Textures with `DENY_SHADER_RESOURCE` rest in `COMMON (0)`.
pub(crate) const fn rest_state(flags: u32, initial_common: bool) -> u32 {
    const SHADER_RESOURCE: u32 = 0x40 | 0x80;
    if initial_common || (flags & FLAG_DENY_SRV) != 0 {
        0
    } else {
        SHADER_RESOURCE
    }
}

/// Required `D3D12_RESOURCE_STATES` for `DiscardResource` on a texture carrying
/// `ALLOW_RENDER_TARGET` or `ALLOW_DEPTH_STENCIL`; `None` for UAV-only textures
/// that have no RT/DSV compression metadata.
pub(crate) const fn discard_init_state(flags: u32) -> Option<u32> {
    const RENDER_TARGET: u32 = 0x4;
    const DEPTH_WRITE: u32 = 0x10;
    if (flags & FLAG_DEPTH) != 0 {
        Some(DEPTH_WRITE)
    } else if (flags & FLAG_TARGET) != 0 {
        Some(RENDER_TARGET)
    } else {
        None
    }
}

/// Physical Tier-2 heap bytes currently backing the aliasing pool.
pub(crate) fn heap_bytes() -> u64 {
    HEAP_BYTES.load(Relaxed)
}

/// Net VRAM saved (`virtual - heap`, saturating at 0).
pub(crate) fn saved_bytes() -> u64 {
    PLACED_VIRTUAL_BYTES
        .load(Relaxed)
        .saturating_sub(HEAP_BYTES.load(Relaxed))
}

/// Telemetry snapshot `[live_placed, virtual_bytes, heap_bytes, heaps, aliasing_barriers, discards, skipped_depth_uav_bytes]`.
pub(crate) fn stats() -> [u64; 7] {
    [
        PLACED_LIVE.load(Relaxed),
        PLACED_VIRTUAL_BYTES.load(Relaxed),
        HEAP_BYTES.load(Relaxed),
        HEAP_COUNT.load(Relaxed),
        ALIAS_BARRIERS.load(Relaxed),
        ALIAS_DISCARDS.load(Relaxed),
        SKIPPED_DEPTH_UAV_BYTES.load(Relaxed),
    ]
}

pub(crate) fn note_barrier(n: u64) {
    ALIAS_BARRIERS.fetch_add(n, Relaxed);
}

pub(crate) fn note_discard(n: u64) {
    ALIAS_DISCARDS.fetch_add(n, Relaxed);
}

pub(crate) fn note_skipped_depth_uav(bytes: u64) {
    SKIPPED_DEPTH_UAV_BYTES.fetch_add(bytes, Relaxed);
}

/// Active placement handle held inside `HostTexture`. Releasing the last
/// reference to `HostTexture` frees the conflict-graph slot and drops any owner
/// record referencing this texture.
pub(crate) struct AliasLease {
    _heap: Arc<HeapHandle>,
    section: usize,
    pub(crate) pool_id: usize,
    pub(crate) heap_idx: usize,
    pub(crate) offset: u64,
    pub(crate) end: u64,
    pub(crate) entry_id: u64,
    pub(crate) rest_state: u32,
    pc_size: u64,
}

// SAFETY: `ID3D12Heap` is a free-threaded COM object.
unsafe impl Send for AliasLease {}
// SAFETY: `ID3D12Heap` is a free-threaded COM object.
unsafe impl Sync for AliasLease {}

impl AliasLease {
    /// True if `self` and `other` occupy overlapping byte ranges in the same
    /// physical Tier-2 `ID3D12Heap`.
    #[inline]
    pub(crate) fn overlaps(&self, other: &AliasLease) -> bool {
        self.pool_id == other.pool_id
            && self.heap_idx == other.heap_idx
            && self.offset < other.end
            && other.offset < self.end
    }
}

impl Drop for AliasLease {
    fn drop(&mut self) {
        PLACED_LIVE.fetch_sub(1, Relaxed);
        PLACED_VIRTUAL_BYTES.fetch_sub(self.pc_size, Relaxed);
        let mut pools = POOLS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pool) = pools.get_mut(&self.section)
            && pool.pool_id == self.pool_id
            && let Some(heap) = pool.heaps.get_mut(self.heap_idx)
        {
            heap.entries.retain(|e| e.entry_id != self.entry_id);
            heap.owners.retain(|o| o.entry_id != self.entry_id);
        }
    }
}

struct HeapHandle {
    heap: ID3D12Heap,
    size: u64,
}

// SAFETY: `ID3D12Heap` is free-threaded.
unsafe impl Send for HeapHandle {}
// SAFETY: `ID3D12Heap` is free-threaded.
unsafe impl Sync for HeapHandle {}

impl Drop for HeapHandle {
    fn drop(&mut self) {
        HEAP_COUNT.fetch_sub(1, Relaxed);
        HEAP_BYTES.fetch_sub(self.size, Relaxed);
        crate::resource::HOST_TEXTURES[1].fetch_sub(self.size, Relaxed);
    }
}

#[derive(Clone, Debug)]
struct PlacedEntry {
    entry_id: u64,
    offset: u64,
    end: u64,
    va_start: usize,
    va_end: usize,
    /// Sorted unique 64 KiB physical page byte offsets in the console section.
    phys_pages: Vec<u64>,
}

struct OwnerEntry {
    entry_id: u64,
    offset: u64,
    end: u64,
    resource: ID3D12Resource,
}

// SAFETY: `ID3D12Resource` is free-threaded.
unsafe impl Send for OwnerEntry {}

struct Tier2Heap {
    handle: Arc<HeapHandle>,
    size: u64,
    entries: Vec<PlacedEntry>,
    /// Currently active resources per heap byte interval, maintained in strict
    /// command-list submission order for scoped `AliasingBarrier(prev -> next)`.
    owners: Vec<OwnerEntry>,
}

struct SectionPool {
    pool_id: usize,
    section_bytes: u64,
    heaps: Vec<Tier2Heap>,
}

static POOLS: Mutex<BTreeMap<usize, SectionPool>> = Mutex::new(BTreeMap::new());

/// True iff two sorted strictly-increasing slices share zero elements.
#[inline]
fn sorted_disjoint(a: &[u64], b: &[u64]) -> bool {
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            return false;
        }
        if a[i] < b[j] {
            i += 1;
        } else {
            j += 1;
        }
    }
    true
}

/// True iff two candidate placements conflict and MUST be assigned disjoint
/// byte intervals in the Tier-2 `ID3D12Heap`.
#[inline]
fn conflicts(
    a_va: (usize, usize),
    a_pages: &[u64],
    b_va: (usize, usize),
    b_pages: &[u64],
) -> bool {
    let va_overlap = a_va.0 < b_va.1 && b_va.0 < a_va.1;
    va_overlap || sorted_disjoint(a_pages, b_pages)
}

/// Greedy first-fit aligned offset inside `[0, heap_size)` that does not
/// overlap any entry conflicting with `(va_start..va_end, phys_pages)`.
fn find_offset(
    entries: &[PlacedEntry],
    heap_size: u64,
    va_start: usize,
    va_end: usize,
    phys_pages: &[u64],
    pc_size: u64,
    pc_align: u64,
) -> Option<u64> {
    if pc_size == 0 || pc_size > heap_size || !pc_align.is_power_of_two() {
        return None;
    }
    let mut forbidden: Vec<(u64, u64)> = Vec::new();
    for e in entries {
        if conflicts((e.va_start, e.va_end), &e.phys_pages, (va_start, va_end), phys_pages) {
            forbidden.push((e.offset, e.end));
        }
    }
    forbidden.sort_unstable_by_key(|&(start, _)| start);
    let mut cand = 0u64;
    for (f_start, f_end) in forbidden {
        cand = cand.checked_next_multiple_of(pc_align)?;
        if cand.checked_add(pc_size).is_some_and(|end| end <= f_start) {
            return Some(cand);
        }
        if f_end > cand {
            cand = f_end;
        }
    }
    cand = cand.checked_next_multiple_of(pc_align)?;
    cand.checked_add(pc_size)
        .filter(|&end| end <= heap_size)
        .map(|_| cand)
}

fn create_tier2_heap(
    device: &ID3D12Device,
    section: usize,
    heap_idx: usize,
    size: u64,
) -> Option<Tier2Heap> {
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        },
        Alignment: MIB_4,
        Flags: D3D12_HEAP_FLAG_NONE,
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain heap creation on live device.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    if let Err(e) = made {
        crate::residency::allocation_error(&e);
        tracing::warn!(
            error = %e,
            section = format_args!("{section:#x}"),
            heap_idx,
            mib = size >> 20,
            "failed to allocate Tier-2 alias RT pool heap"
        );
        return None;
    }
    let heap = heap?;
    crate::host::name(&heap, || {
        format!(
            "vesper alias RT pool section {section:#x} #{heap_idx} ({} MiB)",
            size >> 20
        )
    });
    HEAP_COUNT.fetch_add(1, Relaxed);
    HEAP_BYTES.fetch_add(size, Relaxed);
    crate::resource::HOST_TEXTURES[1].fetch_add(size, Relaxed);
    tracing::info!(
        section = format_args!("{section:#x}"),
        heap_idx,
        mib = size >> 20,
        total_heap_mib = HEAP_BYTES.load(Relaxed) >> 20,
        "allocated Tier-2 transient RT aliasing heap"
    );
    Some(Tier2Heap {
        handle: Arc::new(HeapHandle { heap, size }),
        size,
        entries: Vec::new(),
        owners: Vec::new(),
    })
}

fn create_placed_castable(
    device: &ID3D12Device,
    heap: &ID3D12Heap,
    offset: u64,
    d: &D3D12_RESOURCE_DESC,
    clear_value: Option<&[u32; 5]>,
    castable: &[DXGI_FORMAT],
) -> windows::core::Result<ID3D12Resource> {
    let device10: ID3D12Device10 = device.cast()?;
    let desc1 = D3D12_RESOURCE_DESC1 {
        Dimension: d.Dimension,
        Alignment: d.Alignment,
        Width: d.Width,
        Height: d.Height,
        DepthOrArraySize: d.DepthOrArraySize,
        MipLevels: d.MipLevels,
        Format: d.Format,
        SampleDesc: d.SampleDesc,
        Layout: d.Layout,
        Flags: d.Flags,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION::default(),
    };
    let flags = d.Flags.0 as u32;
    let clear = ((flags & (FLAG_TARGET | FLAG_DEPTH)) != 0)
        .then_some(clear_value)
        .flatten()
        .map(|v| std::ptr::from_ref(v).cast::<D3D12_CLEAR_VALUE>());
    let mut texture: Option<ID3D12Resource> = None;
    // SAFETY: `heap`, `desc1`, `clear`, and `castable` are valid initialized inputs.
    unsafe {
        device10.CreatePlacedResource2(
            heap,
            offset,
            &desc1,
            D3D12_BARRIER_LAYOUT_COMMON,
            clear,
            Some(castable),
            &mut texture,
        )?;
    }
    texture.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))
}

/// Attempts to place a normalized PC GPU-written texture `d` backed by console
/// VA `[va_start, va_end)` into the Tier-2 aliasing heap for its aliased
/// physical section.
///
/// Returns `(texture, castable_formats, initial_common, lease)` on success, or
/// `None` to fall back transparently to a regular committed resource.
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_place(
    device: &ID3D12Device,
    va_start: usize,
    console_len: usize,
    d: &D3D12_RESOURCE_DESC,
    clear_value: Option<&[u32; 5]>,
    wanted_castable: &'static [DXGI_FORMAT],
    use_relaxed_cast: bool,
) -> Option<(ID3D12Resource, &'static [DXGI_FORMAT], bool, AliasLease)> {
    if !on() || !tier2_supported(device) || va_start == 0 || console_len == 0 {
        return None;
    }
    let (section, section_bytes, phys_pages) =
        crate::inplace::aliased_section_pages(va_start, console_len)?;
    let va_end = va_start.checked_add(console_len)?;

    // Compute exact host PC allocation size & alignment for the normalized desc.
    // SAFETY: plain allocation info query on live device.
    let alloc_info = unsafe { device.GetResourceAllocationInfo(0, std::slice::from_ref(d)) };
    let pc_size = alloc_info.SizeInBytes;
    let pc_align = alloc_info.Alignment.max(KIB_64);
    if pc_size == 0 || pc_size == u64::MAX || !pc_align.is_power_of_two() || pc_align > MIB_4 {
        return None;
    }

    let mut pools = POOLS.lock().unwrap_or_else(|e| e.into_inner());
    let pool = pools.entry(section).or_insert_with(|| SectionPool {
        pool_id: NEXT_POOL_ID.fetch_add(1, Relaxed),
        section_bytes,
        heaps: Vec::new(),
    });
    let pool_id = pool.pool_id;

    // 1. Try existing heaps in this section's pool first.
    let mut chosen: Option<(usize, u64)> = None;
    for (idx, h) in pool.heaps.iter().enumerate() {
        if let Some(off) = find_offset(
            &h.entries,
            h.size,
            va_start,
            va_end,
            &phys_pages,
            pc_size,
            pc_align,
        ) {
            chosen = Some((idx, off));
            break;
        }
    }

    // 2. Allocate primary heap (~1.25x section size rounded to 64 MiB) or an
    //    overflow heap if existing heaps are full.
    if chosen.is_none() {
        let idx = pool.heaps.len();
        let target_size = if idx == 0 {
            let scaled = pool
                .section_bytes
                .saturating_mul(5)
                .saturating_div(4)
                .max(pc_size);
            scaled.next_multiple_of(MIB_64)
        } else {
            pc_size.max(MIB_128).next_multiple_of(MIB_64)
        };
        let new_heap = create_tier2_heap(device, section, idx, target_size)?;
        let off = find_offset(
            &new_heap.entries,
            new_heap.size,
            va_start,
            va_end,
            &phys_pages,
            pc_size,
            pc_align,
        )?;
        pool.heaps.push(new_heap);
        chosen = Some((idx, off));
    }

    let (heap_idx, offset) = chosen?;
    let end = offset.checked_add(pc_size)?;
    let heap_handle = pool.heaps[heap_idx].handle.clone();

    // Reserve conflict-graph slot before creating the resource so concurrent
    // threads cannot claim the same offset; roll back if creation fails.
    let entry_id = NEXT_ENTRY_ID.fetch_add(1, Relaxed);
    pool.heaps[heap_idx].entries.push(PlacedEntry {
        entry_id,
        offset,
        end,
        va_start,
        va_end,
        phys_pages,
    });
    drop(pools);

    let flags = d.Flags.0 as u32;
    let mut castable: &'static [DXGI_FORMAT] = &[];
    let mut initial_common = false;
    let made: windows::core::Result<ID3D12Resource> =
        if !wanted_castable.is_empty() && use_relaxed_cast {
            match create_placed_castable(
                device,
                &heap_handle.heap,
                offset,
                d,
                clear_value,
                wanted_castable,
            ) {
                Ok(t) => {
                    castable = wanted_castable;
                    initial_common = true;
                    Ok(t)
                }
                Err(e) => {
                    tracing::debug!(
                        error = %e,
                        desc = ?d,
                        "CreatePlacedResource2 failed; falling back to CreatePlacedResource"
                    );
                    let rest = rest_state(flags, false);
                    let clear = ((flags & (FLAG_TARGET | FLAG_DEPTH)) != 0)
                        .then_some(clear_value)
                        .flatten()
                        .map(|v| std::ptr::from_ref(v).cast::<D3D12_CLEAR_VALUE>());
                    let mut tex: Option<ID3D12Resource> = None;
                    // SAFETY: valid live heap, aligned offset, host-layout desc.
                    unsafe {
                        device
                            .CreatePlacedResource(
                                &heap_handle.heap,
                                offset,
                                d,
                                D3D12_RESOURCE_STATES(rest as i32),
                                clear,
                                &mut tex,
                            )
                            .and_then(|()| {
                                tex.ok_or_else(|| {
                                    windows::core::Error::from_hresult(
                                        windows::Win32::Foundation::E_FAIL,
                                    )
                                })
                            })
                    }
                }
            }
        } else {
            let rest = rest_state(flags, false);
            let clear = ((flags & (FLAG_TARGET | FLAG_DEPTH)) != 0)
                .then_some(clear_value)
                .flatten()
                .map(|v| std::ptr::from_ref(v).cast::<D3D12_CLEAR_VALUE>());
            let mut tex: Option<ID3D12Resource> = None;
            // SAFETY: valid live heap, aligned offset, host-layout desc.
            unsafe {
                device
                    .CreatePlacedResource(
                        &heap_handle.heap,
                        offset,
                        d,
                        D3D12_RESOURCE_STATES(rest as i32),
                        clear,
                        &mut tex,
                    )
                    .and_then(|()| {
                        tex.ok_or_else(|| {
                            windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)
                        })
                    })
            }
        };

    match made {
        Ok(texture) => {
            let rest = rest_state(flags, initial_common);
            PLACED_LIVE.fetch_add(1, Relaxed);
            PLACED_VIRTUAL_BYTES.fetch_add(pc_size, Relaxed);
            crate::host::name(&texture, || {
                format!(
                    "aliased texture {}x{} f{} flags {:#x} @{:#x}..{:#x}",
                    d.Width, d.Height, d.Format.0, flags, offset, end
                )
            });
            let lease = AliasLease {
                _heap: heap_handle,
                section,
                pool_id,
                heap_idx,
                offset,
                end,
                entry_id,
                rest_state: rest,
                pc_size,
            };
            Some((texture, castable, initial_common, lease))
        }
        Err(e) => {
            tracing::debug!(
                error = %e,
                desc = ?d,
                offset,
                pc_size,
                "CreatePlacedResource in alias pool failed; falling back to committed"
            );
            let mut pools = POOLS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pool) = pools.get_mut(&section)
                && pool.pool_id == pool_id
                && let Some(h) = pool.heaps.get_mut(heap_idx)
            {
                h.entries.retain(|en| en.entry_id != entry_id);
            }
            None
        }
    }
}

/// Outcome of acquiring global heap ownership for an aliased texture in strict
/// submission order.
pub(crate) struct AcquireOutcome {
    /// True if `texture` was NOT already the sole active owner of its heap
    /// interval (either another overlapping resource owned part of the interval,
    /// or `texture` is activating for the first time / after eviction).
    pub(crate) needs_aliasing: bool,
    /// Distinct prior overlapping resources to name as `pResourceBefore` in
    /// scoped `D3D12_RESOURCE_ALIASING_BARRIER`s (empty => use `None -> after`).
    pub(crate) prev_owners: Vec<ID3D12Resource>,
}

/// Claims global submission-order ownership of `lease`'s heap interval for
/// `texture`, returning any displaced overlapping owners for scoped aliasing
/// barriers.
pub(crate) fn acquire_owner(lease: &AliasLease, texture: &ID3D12Resource) -> AcquireOutcome {
    let mut pools = POOLS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(pool) = pools.get_mut(&lease.section).filter(|p| p.pool_id == lease.pool_id) else {
        return AcquireOutcome {
            needs_aliasing: false,
            prev_owners: Vec::new(),
        };
    };
    let Some(heap) = pool.heaps.get_mut(lease.heap_idx) else {
        return AcquireOutcome {
            needs_aliasing: false,
            prev_owners: Vec::new(),
        };
    };

    let mut already_active = false;
    let mut prev_owners: Vec<ID3D12Resource> = Vec::new();
    let mut keep: Vec<OwnerEntry> = Vec::with_capacity(heap.owners.len() + 1);
    for owner in heap.owners.drain(..) {
        if owner.entry_id == lease.entry_id {
            already_active = true;
            keep.push(owner);
        } else if owner.offset < lease.end && lease.offset < owner.end {
            prev_owners.push(owner.resource);
        } else {
            keep.push(owner);
        }
    }
    if !already_active {
        keep.push(OwnerEntry {
            entry_id: lease.entry_id,
            offset: lease.offset,
            end: lease.end,
            resource: texture.clone(),
        });
    }
    heap.owners = keep;

    AcquireOutcome {
        needs_aliasing: !already_active || !prev_owners.is_empty(),
        prev_owners,
    }
}

/// Updates global submission-order ownership after an inline activation (which
/// already recorded its own intra-list `AliasingBarrier` + `DiscardResource`),
/// so subsequent command lists see the true active owner.
pub(crate) fn set_owner(lease: &AliasLease, texture: &ID3D12Resource) {
    let _ = acquire_owner(lease, texture);
}

/// Removes any empty pool for a destroyed console memory section.
pub(crate) fn evict_section(section: usize) {
    let mut pools = POOLS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(pool) = pools.get(&section)
        && pool.heaps.iter().all(|h| h.entries.is_empty())
    {
        pools.remove(&section);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(id: u64, offset: u64, size: u64, va: usize, pages: &[u64]) -> PlacedEntry {
        PlacedEntry {
            entry_id: id,
            offset,
            end: offset + size,
            va_start: va,
            va_end: va + (pages.len() * 65536),
            phys_pages: pages.to_vec(),
        }
    }

    #[test]
    fn sorted_disjoint_handles_empty_disjoint_and_shared() {
        assert!(sorted_disjoint(&[], &[0, 65536]));
        assert!(sorted_disjoint(&[0, 65536], &[131072, 196608]));
        assert!(!sorted_disjoint(&[0, 65536, 196608], &[131072, 196608]));
        assert!(!sorted_disjoint(&[65536], &[65536]));
    }

    #[test]
    fn conflict_graph_packs_aliased_rts_and_separates_simultaneous_ones() {
        let m = 1u64 << 20;
        let k64 = KIB_64;
        // A occupies 16 MiB using physical pages [0..256) at VA 0x1_0000_0000.
        let p_a: Vec<u64> = (0..256).map(|i| i * k64).collect();
        let a = make_entry(1, 0, 16 * m, 0x1_0000_0000, &p_a);
        let mut entries = vec![a];

        // B occupies 8 MiB using physical pages [0..128) at disjoint VA:
        // shares pages with A => MUST overlap A at offset 0!
        let p_b: Vec<u64> = (0..128).map(|i| i * k64).collect();
        let off_b = find_offset(&entries, 32 * m, 0x2_0000_0000, 0x2_0080_0000, &p_b, 8 * m, k64)
            .expect("B must fit");
        assert_eq!(off_b, 0);
        entries.push(make_entry(2, off_b, 8 * m, 0x2_0000_0000, &p_b));

        // C occupies 8 MiB using physical pages [128..256) at disjoint VA:
        // shares pages with A (so can overlap A!), but DISJOINT from B
        // (so B and C can be live simultaneously and MUST NOT overlap!).
        let p_c: Vec<u64> = (128..256).map(|i| i * k64).collect();
        let off_c = find_offset(&entries, 32 * m, 0x3_0000_0000, 0x3_0080_0000, &p_c, 8 * m, k64)
            .expect("C must fit");
        assert_eq!(off_c, 8 * m, "C must pack at 8 MiB (overlapping A, disjoint from B)");
        entries.push(make_entry(3, off_c, 8 * m, 0x3_0000_0000, &p_c));

        // D is a format-cast alias at the EXACT SAME VA as A (0x1_0000_0000):
        // VA overlap forces disjoint offset even though physical pages match!
        let off_d = find_offset(&entries, 32 * m, 0x1_0000_0000, 0x1_0100_0000, &p_a, 16 * m, k64)
            .expect("D must fit");
        assert_eq!(off_d, 16 * m, "same-VA alias must never overlap in heap");

        // E has disjoint pages [256..320) (simultaneous with A, B, C, D):
        // requires 4 MiB MSAA alignment.
        let p_e: Vec<u64> = (256..320).map(|i| i * k64).collect();
        let off_e = find_offset(&entries, 32 * m, 0x4_0000_0000, 0x4_0040_0000, &p_e, 4 * m, MIB_4)
            .expect("E must fit");
        assert_eq!(off_e, 16 * m);
        assert_eq!(off_e % MIB_4, 0);
    }

    #[test]
    fn rest_and_discard_states_match_d3d12_rules() {
        // Depth texture (non-castable) rests in SRV (0xC0) so bindless reads never rely on COMMON promotion.
        assert_eq!(rest_state(FLAG_DEPTH, false), 0xC0);
        assert_eq!(discard_init_state(FLAG_DEPTH), Some(0x10));
        // Colour RT + UAV rests in SRV (0xC0) and discards in RENDER_TARGET (0x4).
        assert_eq!(rest_state(FLAG_TARGET | 4, false), 0xC0);
        assert_eq!(discard_init_state(FLAG_TARGET | 4), Some(0x4));
        // Relaxed-castable UAV rests in COMMON (0) and needs no RT/DSV discard.
        assert_eq!(rest_state(4, true), 0);
        assert_eq!(discard_init_state(4), None);
        // DENY_SHADER_RESOURCE RT rests in COMMON (0) and discards in RENDER_TARGET (0x4).
        assert_eq!(rest_state(FLAG_TARGET | FLAG_DENY_SRV, false), 0);
        assert_eq!(discard_init_state(FLAG_TARGET | FLAG_DENY_SRV), Some(0x4));
    }

    #[test]
    fn real_d3d12_tier2_placed_aliasing_and_discard_closes_cleanly() {
        let Some(host) = crate::host::host() else {
            return;
        };
        if !tier2_supported(&host.device) {
            return;
        }
        let heap_desc = D3D12_HEAP_DESC {
            SizeInBytes: 16 << 20,
            Properties: D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_DEFAULT,
                ..Default::default()
            },
            Alignment: MIB_4,
            Flags: D3D12_HEAP_FLAG_NONE,
        };
        let mut heap: Option<ID3D12Heap> = None;
        unsafe { host.device.CreateHeap(&heap_desc, &mut heap) }.expect("CreateHeap Tier-2");
        let heap = heap.unwrap();

        let make_rt = |fmt: DXGI_FORMAT| {
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Alignment: 0,
                Width: 512,
                Height: 512,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: fmt,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET | D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            };
            let mut tex: Option<ID3D12Resource> = None;
            unsafe {
                host.device
                    .CreatePlacedResource(
                        &heap,
                        0,
                        &desc,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
                            | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                        None,
                        &mut tex,
                    )
                    .expect("CreatePlacedResource at offset 0");
            }
            tex.unwrap()
        };

        let tex_a = make_rt(DXGI_FORMAT_R16G16B16A16_FLOAT);
        let tex_b = make_rt(DXGI_FORMAT_R8G8B8A8_UNORM);

        let alloc: ID3D12CommandAllocator = unsafe {
            host.device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
        }
        .expect("CreateCommandAllocator");
        let cmd: ID3D12GraphicsCommandList = unsafe {
            host.device.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &alloc,
                None,
            )
        }
        .expect("CreateCommandList");

        // Spec-exact sequence: Alias(None->A) -> Transition(A: SRV->RT) -> Discard(A) ->
        // Transition(A: RT->SRV) -> Alias(A->B) -> Transition(B: SRV->RT) -> Discard(B) ->
        // Transition(B: RT->UAV) -> Transition(B: UAV->SRV).
        let srv = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE
            | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
        unsafe {
            cmd.ResourceBarrier(&[crate::host::aliasing_barrier(None, &tex_a)]);
            cmd.ResourceBarrier(&[crate::host::transition(&tex_a, srv, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            cmd.DiscardResource(&tex_a, None);
            cmd.ResourceBarrier(&[crate::host::transition(&tex_a, D3D12_RESOURCE_STATE_RENDER_TARGET, srv)]);
            cmd.ResourceBarrier(&[crate::host::aliasing_barrier(Some(&tex_a), &tex_b)]);
            cmd.ResourceBarrier(&[crate::host::transition(&tex_b, srv, D3D12_RESOURCE_STATE_RENDER_TARGET)]);
            cmd.DiscardResource(&tex_b, None);
            cmd.ResourceBarrier(&[crate::host::transition(
                &tex_b,
                D3D12_RESOURCE_STATE_RENDER_TARGET,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
            cmd.ResourceBarrier(&[crate::host::transition(
                &tex_b,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                srv,
            )]);
            cmd.Close().expect("command list Close");
        }
    }

    #[test]
    fn inplace_aliased_section_query_and_try_place_end_to_end() {
        let Some(host) = crate::host::host() else {
            return;
        };
        if !tier2_supported(&host.device) {
            return;
        }
        const SECTION: usize = 0x7777_0001;
        const SECTION_BYTES: u64 = 128 << 20;
        const K: usize = 64 << 10;
        let va_a: usize = 0x5_0000_0000;
        let va_b: usize = 0x5_1000_0000;
        let va_c: usize = 0x5_2000_0000;

        crate::inplace::title_memory_section(SECTION, SECTION_BYTES, true);
        // Map 64 physical pages (4 MiB) into VA A and the same 64 pages into VA B (aliased!),
        // and 64 disjoint physical pages [64..128) into VA C (simultaneous with A and B).
        for p in 0..64usize {
            let off = (p * K) as u64;
            crate::inplace::title_memory_view(va_a + p * K, K, SECTION, off);
            crate::inplace::title_memory_view(va_b + p * K, K, SECTION, off);
            crate::inplace::title_memory_view(va_c + p * K, K, SECTION, ((64 + p) * K) as u64);
        }

        let (sec_a, bytes_a, pages_a) =
            crate::inplace::aliased_section_pages(va_a, 64 * K).expect("VA A aliased");
        assert_eq!(sec_a, SECTION);
        assert_eq!(bytes_a, SECTION_BYTES);
        assert_eq!(pages_a.len(), 64);

        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 0,
            Width: 512,
            Height: 512,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        };

        let (tex_a, _, _, lease_a) =
            try_place(&host.device, va_a, 64 * K, &desc, None, &[], false).expect("place A");
        let (tex_b, _, _, lease_b) =
            try_place(&host.device, va_b, 64 * K, &desc, None, &[], false).expect("place B");
        let (tex_c, _, _, lease_c) =
            try_place(&host.device, va_c, 64 * K, &desc, None, &[], false).expect("place C");

        // A and B share physical pages at disjoint VAs => MUST alias at offset 0!
        assert_eq!(lease_a.offset, 0);
        assert_eq!(lease_b.offset, 0);
        assert!(lease_a.overlaps(&lease_b));
        // C has disjoint physical pages => MUST NOT overlap A/B!
        assert!(!lease_a.overlaps(&lease_c));
        assert!(!lease_b.overlaps(&lease_c));

        // Verify ownership handoff tracking: A -> A (no alias), A -> B (displaces A!).
        let o1 = acquire_owner(&lease_a, &tex_a);
        assert!(o1.needs_aliasing && o1.prev_owners.is_empty());
        let o2 = acquire_owner(&lease_a, &tex_a);
        assert!(!o2.needs_aliasing && o2.prev_owners.is_empty());
        let o3 = acquire_owner(&lease_b, &tex_b);
        assert!(o3.needs_aliasing && o3.prev_owners.len() == 1);
        assert_eq!(o3.prev_owners[0].as_raw(), tex_a.as_raw());
        let o4 = acquire_owner(&lease_c, &tex_c);
        assert!(o4.needs_aliasing && o4.prev_owners.is_empty());

        // Cleanup leases and synthetic section views.
        drop((tex_a, tex_b, tex_c, lease_a, lease_b, lease_c));
        crate::inplace::views_gone(va_a, 64 * K);
        crate::inplace::views_gone(va_b, 64 * K);
        crate::inplace::views_gone(va_c, 64 * K);
        crate::inplace::title_memory_section_gone(SECTION);
    }
}
