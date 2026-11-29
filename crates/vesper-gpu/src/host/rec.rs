//! A host list's D3D12 list, with barrier calls joined
//! (`VESPER_COALESCE_BARRIERS`, on by default, `0` off; A/B-able with
//! `VESPER_AB=<s>,VESPER_COALESCE_BARRIERS`).
//!
//! The state changes the host asks for (`crate::list::ensure_state`, the
//! aliasing before a texture's first upload) and the title's own barriers
//! wait here instead of going to the list at once; they go, in the order
//! they were asked for, in one call, at the next use of the list for
//! anything else. Every use goes through [`Rec`]'s `Deref`, so nothing is
//! recorded before a barrier asked for earlier. In a replay of capture
//! replay5 joining the calls that had no work between them saved 2.4 ms of
//! 79.5 (2,490 calls joined, 1,619 of them a texture's state change after
//! its upload followed by the next texture's aliasing).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

/// Whether barriers are held now (`VESPER_COALESCE_BARRIERS`, on by default,
/// `0` off, or its phase of `VESPER_AB`).
pub(crate) fn on() -> bool {
    crate::toggled!("VESPER_COALESCE_BARRIERS")
}

/// Barriers held. Their resources are borrowed: the list's states hold the
/// textures (`HostList::transition`), and the title's barriers name what
/// the title keeps alive until the list has run.
struct Held {
    legacy: Vec<D3D12_RESOURCE_BARRIER>,
    global: Option<D3D12_GLOBAL_BARRIER>,
    buffers: Vec<D3D12_BUFFER_BARRIER>,
}

// SAFETY: borrowed interface pointers of free-threaded objects.
unsafe impl Send for Held {}

/// Since the last frame-rate line: barrier calls asked for while held, and
/// calls made of them.
pub(crate) static STATS: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Since the last frame-rate line: enhanced barrier groups `[skipped, enhanced_requested, legacy_uav, coalesced]`.
pub(crate) static GROUP_STATS: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];
static LAST_COALESCED_X10: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Coalesced enhanced barriers per frame from the most recent logging window.
pub(crate) fn last_coalesced() -> f32 {
    LAST_COALESCED_X10.load(Relaxed) as f32 / 10.0
}

pub(crate) struct Rec {
    list: ID3D12GraphicsCommandList,
    list6: Option<ID3D12GraphicsCommandList6>,
    list7: Option<ID3D12GraphicsCommandList7>,
    any: AtomicBool,
    /// True whenever GPU work may have executed since the last global barrier
    /// (starts `true` on creation / `Reset` because earlier command lists in
    /// the submission may have executed; cleared on global/UAV barrier; set on
    /// `Deref` / `list6` executing commands).
    dirty_gpu: AtomicBool,
    held: Mutex<Held>,
}

impl Rec {
    pub(crate) fn new(list: ID3D12GraphicsCommandList) -> Self {
        let list6 = Interface::cast::<ID3D12GraphicsCommandList6>(&list).ok();
        let list7 = Interface::cast::<ID3D12GraphicsCommandList7>(&list).ok();
        Self {
            list,
            list6,
            list7,
            any: AtomicBool::new(false),
            dirty_gpu: AtomicBool::new(true),
            held: Mutex::new(Held {
                legacy: Vec::new(),
                global: None,
                buffers: Vec::new(),
            }),
        }
    }

    /// Direct non-flushing access to the underlying D3D12 command list for
    /// pure state-binding commands (`SetPipelineState`, `Set*Root*`,
    /// `OMSetRenderTargets`, `RSSetViewports`, `RSSetScissorRects`,
    /// `IASetVertexBuffers`, `IASetIndexBuffer`, `IASetPrimitiveTopology`,
    /// `OMSetBlendFactor`, `OMSetStencilRef`, `SetDescriptorHeaps`).
    ///
    /// Never call executing GPU commands (`Draw*`, `Dispatch*`, `ExecuteIndirect`,
    /// `Copy*`, `Clear*`, `Resolve*`, `Close`, `Reset`) through this accessor.
    #[inline]
    pub(crate) fn raw_state(&self) -> &ID3D12GraphicsCommandList {
        &self.list
    }

    /// Whether executing GPU work may have occurred since the last global
    /// barrier (or since command list start/reset).
    #[inline]
    pub(crate) fn gpu_dirty(&self) -> bool {
        self.dirty_gpu.load(Relaxed)
    }

    /// Whether this command list supports `ID3D12GraphicsCommandList6`
    /// without flushing held barriers or dirtying GPU state.
    #[inline]
    pub(crate) fn has_list6(&self) -> bool {
        self.list6.is_some()
    }

    /// Returns the `SyncBefore` mask of any currently held enhanced global
    /// barrier (without flushing), so follow-up PFP-only syncs can coalesce
    /// without widening a held stage-scoped `SyncBefore`.
    pub(crate) fn held_global_sync_before(&self) -> Option<D3D12_BARRIER_SYNC> {
        if !self.any.load(Relaxed) {
            return None;
        }
        let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.global.map(|g| g.SyncBefore)
    }

    /// The mesh-shader command-list interface for this list, if supported.
    /// Flushes any held barriers first so `DispatchMesh` never runs ahead of them.
    pub(crate) fn list6(&self) -> Option<&ID3D12GraphicsCommandList6> {
        if self.any.load(Relaxed) {
            self.flush();
        }
        self.dirty_gpu.store(true, Relaxed);
        self.list6.as_ref()
    }

    /// The enhanced-barrier interface for this list, if supported.
    pub(crate) fn list7(&self) -> Option<&ID3D12GraphicsCommandList7> {
        self.list7.as_ref()
    }

    /// Records `barriers` now, or holds them for the next use of the list.
    /// Consecutive global `UAV(NULL)` barriers in the same batch are deduplicated.
    ///
    /// # Safety
    /// As `ResourceBarrier`'s: an open list, live resources.
    pub(crate) unsafe fn barriers(&self, barriers: &[D3D12_RESOURCE_BARRIER]) {
        if barriers.is_empty() {
            return;
        }
        let has_incoming_global_uav = barriers.iter().any(is_global_uav);
        if !on() {
            // (What was held while it was on goes first.)
            if self.any.load(Relaxed) {
                self.flush();
            }
            // SAFETY: the caller's.
            unsafe { self.list.ResourceBarrier(barriers) };
            if has_incoming_global_uav {
                self.dirty_gpu.store(false, Relaxed);
            }
            return;
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        // Only cross-flush held enhanced buffer barriers if a legacy barrier
        // names the exact same resource; otherwise let `flush()` emit both
        // cleanly together so consecutive barriers across `ensure_state()`
        // transitions coalesce!
        if !held.buffers.is_empty()
            && barriers.iter().filter_map(named).any(|r| held.buffers.iter().filter_map(buf_named).any(|h| h == r))
            && let Some(list7) = &self.list7
        {
            // SAFETY: open ID3D12GraphicsCommandList7; preserves same-resource order.
            unsafe { emit_enhanced(list7, &mut held) };
        }
        // A resource whose state changes again: what is held goes first, so
        // that no call holds two changes of one resource.
        if barriers.iter().filter_map(named).any(|r| held.legacy.iter().filter_map(named).any(|h| h == r)) {
            // SAFETY: as in `flush`.
            unsafe { self.list.ResourceBarrier(&held.legacy) };
            held.legacy.clear();
            STATS[1].fetch_add(1, Relaxed);
        }
        // SAFETY: a plain copy of the descriptions; nothing is released
        // through them (their pointers are borrowed, `ManuallyDrop`).
        let mut has_global_uav = held.legacy.iter().any(is_global_uav);
        for b in barriers {
            if is_global_uav(b) {
                if has_global_uav {
                    continue;
                }
                has_global_uav = true;
            }
            held.legacy.push(unsafe { std::ptr::read(b) });
        }
        if has_incoming_global_uav {
            self.dirty_gpu.store(false, Relaxed);
        }
        STATS[0].fetch_add(1, Relaxed);
        self.any.store(true, Relaxed);
    }

    /// Emits or coalesces an enhanced `D3D12_GLOBAL_BARRIER`. Returns `false` if
    /// the host list does not support `ID3D12GraphicsCommandList7`.
    ///
    /// # Safety
    /// An open list.
    pub(crate) unsafe fn enhanced_global(&self, barrier: D3D12_GLOBAL_BARRIER) -> bool {
        let barrier = normalize_global_barrier(barrier);
        let Some(list7) = &self.list7 else {
            return false;
        };
        if !on() {
            if self.any.load(Relaxed) {
                self.flush();
            }
            // SAFETY: open `ID3D12GraphicsCommandList7` with a valid global barrier group.
            unsafe { emit_global(list7, barrier) };
            self.dirty_gpu.store(false, Relaxed);
            return true;
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = held.global {
            held.global = Some(merge_global(prev, barrier));
            GROUP_STATS[3].fetch_add(1, Relaxed);
        } else {
            held.global = Some(barrier);
        }
        self.dirty_gpu.store(false, Relaxed);
        STATS[0].fetch_add(1, Relaxed);
        self.any.store(true, Relaxed);
        true
    }

    /// Emits or coalesces enhanced `D3D12_BUFFER_BARRIER`s (`BARRIER_BATCH`).
    /// Returns `false` if the host list does not support `ID3D12GraphicsCommandList7`.
    ///
    /// # Safety
    /// Open list; live resources matching `barriers`.
    pub(crate) unsafe fn enhanced_buffers(&self, barriers: &[D3D12_BUFFER_BARRIER]) -> bool {
        let Some(list7) = &self.list7 else {
            return false;
        };
        if barriers.is_empty() {
            return true;
        }
        if !on() {
            if self.any.load(Relaxed) {
                self.flush();
            }
            let group = [D3D12_BARRIER_GROUP {
                Type: D3D12_BARRIER_TYPE_BUFFER,
                NumBarriers: barriers.len() as u32,
                Anonymous: D3D12_BARRIER_GROUP_0 {
                    pBufferBarriers: barriers.as_ptr(),
                },
            }];
            // SAFETY: open `ID3D12GraphicsCommandList7` with valid live buffer barriers.
            unsafe { list7.Barrier(&group) };
            return true;
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if !held.legacy.is_empty()
            && barriers.iter().filter_map(buf_named).any(|r| held.legacy.iter().filter_map(named).any(|h| h == r))
        {
            // SAFETY: open list with live legacy barriers on the same resource.
            unsafe { self.list.ResourceBarrier(&held.legacy) };
            held.legacy.clear();
            STATS[1].fetch_add(1, Relaxed);
        }
        let overlaps = barriers.iter().filter_map(buf_named).any(|r| {
            held.buffers.iter().filter_map(buf_named).any(|h| h == r)
        });
        if overlaps {
            // SAFETY: open list; flush conflicting prior buffer/global barriers before staging new ones.
            unsafe { emit_enhanced(list7, &mut held) };
        }
        if !held.buffers.is_empty() {
            GROUP_STATS[3].fetch_add(1, Relaxed);
        }
        // SAFETY: plain copy of borrowed `D3D12_BUFFER_BARRIER` descriptors (`ManuallyDrop`).
        for b in barriers {
            held.buffers.push(unsafe { std::ptr::read(b) });
        }
        STATS[0].fetch_add(1, Relaxed);
        self.any.store(true, Relaxed);
        true
    }

    /// What is held goes to the list, in one call.
    fn flush(&self) {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        self.any.store(false, Relaxed);
        if !held.legacy.is_empty() {
            // SAFETY: the barriers were asked for on this open list, in order;
            // their resources are alive (`Held`).
            unsafe { self.list.ResourceBarrier(&held.legacy) };
            held.legacy.clear();
            STATS[1].fetch_add(1, Relaxed);
        }
        if (held.global.is_some() || !held.buffers.is_empty())
            && let Some(list7) = &self.list7
        {
            // SAFETY: open `ID3D12GraphicsCommandList7`.
            unsafe { emit_enhanced(list7, &mut held) };
        }
    }
}

unsafe fn emit_enhanced(list7: &ID3D12GraphicsCommandList7, held: &mut Held) {
    let mut groups: [D3D12_BARRIER_GROUP; 2] = std::array::from_fn(|_| D3D12_BARRIER_GROUP::default());
    let mut len = 0usize;
    let g_storage = held.global.take();
    if let Some(g) = g_storage.as_ref() {
        groups[len] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: g },
        };
        len += 1;
    }
    if !held.buffers.is_empty() {
        groups[len] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_BUFFER,
            NumBarriers: held.buffers.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 {
                pBufferBarriers: held.buffers.as_ptr(),
            },
        };
        len += 1;
    }
    if len > 0 {
        // SAFETY: caller guarantees an open list and live resources.
        unsafe { list7.Barrier(&groups[..len]) };
        held.buffers.clear();
        STATS[1].fetch_add(1, Relaxed);
        if g_storage.is_some() {
            GROUP_STATS[1].fetch_add(1, Relaxed);
        }
    }
}

fn buf_named(b: &D3D12_BUFFER_BARRIER) -> Option<usize> {
    b.pResource.as_ref().map(|r| windows::core::Interface::as_raw(r) as usize)
}

unsafe fn emit_global(list7: &ID3D12GraphicsCommandList7, barrier: D3D12_GLOBAL_BARRIER) {
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 {
            pGlobalBarriers: &barrier,
        },
    };
    // SAFETY: caller guarantees an open list.
    unsafe { list7.Barrier(&[group]) };
    GROUP_STATS[1].fetch_add(1, Relaxed);
}

/// Known `D3D12_BARRIER_ACCESS` bits in `[0..=16]` (`SHADING_RATE_SOURCE` and below).
const KNOWN_ACCESS: i32 = 0x1_ffff;
/// Texture-layout-exclusive `D3D12_BARRIER_ACCESS` bits (`RT`, `DS_*`, `RESOLVE_*`, `SHADING_RATE`).
const LAYOUT_EXCLUSIVE: i32 = 0x8 | 0x20 | 0x40 | 0x1000 | 0x2000 | 0x10000;

/// Exact `(AccessBit, AllowedSyncMask)` compatibility matrix for non-layout
/// `D3D12_GLOBAL_BARRIER` accesses verified against `D3D12Core.dll`.
const NON_LAYOUT_ACCESS_SYNC: [(i32, i32); 11] = [
    (0x0001, 0x2 | 0x8 | 0x1000 | 0x2000),                                            // VERTEX_BUFFER
    (0x0002, 0x2 | 0x8 | 0x10 | 0x80 | 0x1000 | 0x2000),                              // CONSTANT_BUFFER
    (0x0004, 0x2 | 0x4),                                                              // INDEX_BUFFER
    (0x0010, 0x2 | 0x8 | 0x10 | 0x80 | 0x100 | 0x1000 | 0x2000 | 0x4000 | 0x800000 | 0x1000000), // UAV
    (0x0080, 0x2 | 0x8 | 0x10 | 0x80 | 0x100 | 0x1000 | 0x2000 | 0x800000),           // SRV
    (0x0100, 0x2 | 0x8 | 0x1000 | 0x2000),                                            // STREAM_OUTPUT
    (0x0200, 0x2 | 0x800),                                                            // INDIRECT_ARGUMENT
    (0x0400, 0x200),                                                                  // COPY_DEST
    (0x0800, 0x200),                                                                  // COPY_SOURCE
    (0x4000, 0x80 | 0x100 | 0x1000 | 0x2000 | 0x4000 | 0x800000 | 0x1000000),         // RTAS_READ
    (0x8000, 0x80 | 0x100 | 0x1000 | 0x2000 | 0x800000 | 0x1000000),                  // RTAS_WRITE
];

fn normalize_sync(sync: D3D12_BARRIER_SYNC, access: D3D12_BARRIER_ACCESS) -> D3D12_BARRIER_SYNC {
    if access == D3D12_BARRIER_ACCESS_COMMON || sync.0 == 0 || (sync.0 & D3D12_BARRIER_SYNC_ALL.0) != 0 {
        return D3D12_BARRIER_SYNC_ALL;
    }
    let mut union_allowed = 0i32;
    for &(bit, allowed) in &NON_LAYOUT_ACCESS_SYNC {
        if access.0 & bit != 0 {
            if sync.0 & allowed == 0 {
                return D3D12_BARRIER_SYNC_ALL;
            }
            union_allowed |= allowed;
        }
    }
    if (sync.0 & !union_allowed) != 0 {
        return D3D12_BARRIER_SYNC_ALL;
    }
    sync
}

/// Normalizes a `D3D12_GLOBAL_BARRIER` so it always satisfies Agility SDK
/// `D3D12Core.dll` and debug-layer rules (`AccessBefore == COMMON` pairing, no
/// layout-exclusive or unknown access bits, and per-access compatible sync masks).
pub(crate) fn normalize_global_barrier(b: D3D12_GLOBAL_BARRIER) -> D3D12_GLOBAL_BARRIER {
    let ab = b.AccessBefore.0;
    let aa = b.AccessAfter.0;
    if b.AccessBefore == D3D12_BARRIER_ACCESS_COMMON || ((ab | aa) & (!KNOWN_ACCESS | LAYOUT_EXCLUSIVE) != 0) {
        return D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_ALL,
            SyncAfter: D3D12_BARRIER_SYNC_ALL,
            AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
            AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
        };
    }
    D3D12_GLOBAL_BARRIER {
        SyncBefore: normalize_sync(b.SyncBefore, b.AccessBefore),
        SyncAfter: normalize_sync(b.SyncAfter, b.AccessAfter),
        AccessBefore: b.AccessBefore,
        AccessAfter: b.AccessAfter,
    }
}

/// Sanitizes merged or summarized global barrier flags so layout-exclusive
/// accesses, incompatible sync bits, and `COMMON` transitions satisfy D3D12
/// Enhanced Barrier rules.
pub(crate) fn sanitize_global_barrier(
    sync_before: u32,
    sync_after: u32,
    access_before: u32,
    access_after: u32,
    common_before: bool,
    common_after: bool,
) -> D3D12_GLOBAL_BARRIER {
    normalize_global_barrier(D3D12_GLOBAL_BARRIER {
        SyncBefore: if common_before {
            D3D12_BARRIER_SYNC_ALL
        } else {
            D3D12_BARRIER_SYNC(sync_before as i32)
        },
        SyncAfter: if common_after {
            D3D12_BARRIER_SYNC_ALL
        } else {
            D3D12_BARRIER_SYNC(sync_after as i32)
        },
        AccessBefore: if common_before {
            D3D12_BARRIER_ACCESS_COMMON
        } else {
            D3D12_BARRIER_ACCESS(access_before as i32)
        },
        AccessAfter: if common_after {
            D3D12_BARRIER_ACCESS_COMMON
        } else {
            D3D12_BARRIER_ACCESS(access_after as i32)
        },
    })
}

fn merge_global(a: D3D12_GLOBAL_BARRIER, b: D3D12_GLOBAL_BARRIER) -> D3D12_GLOBAL_BARRIER {
    let common_before = a.AccessBefore == D3D12_BARRIER_ACCESS_COMMON || b.AccessBefore == D3D12_BARRIER_ACCESS_COMMON;
    let common_after = a.AccessAfter == D3D12_BARRIER_ACCESS_COMMON || b.AccessAfter == D3D12_BARRIER_ACCESS_COMMON;
    let access_before = if common_before { 0 } else { (a.AccessBefore.0 | b.AccessBefore.0) as u32 };
    let access_after = if common_after { 0 } else { (a.AccessAfter.0 | b.AccessAfter.0) as u32 };
    sanitize_global_barrier(
        (a.SyncBefore.0 | b.SyncBefore.0) as u32,
        (a.SyncAfter.0 | b.SyncAfter.0) as u32,
        access_before,
        access_after,
        common_before,
        common_after,
    )
}

fn is_global_uav(b: &D3D12_RESOURCE_BARRIER) -> bool {
    // SAFETY: `Type` discriminates `Anonymous.UAV`.
    b.Type == D3D12_RESOURCE_BARRIER_TYPE_UAV && unsafe { b.Anonymous.UAV.pResource.is_none() }
}

/// The resource a state change or aliasing names (its interface pointer).
fn named(b: &D3D12_RESOURCE_BARRIER) -> Option<usize> {
    // SAFETY: the union's member is the one `Type` says; a pointer read.
    unsafe {
        let p: Option<&ID3D12Resource> = match b.Type {
            D3D12_RESOURCE_BARRIER_TYPE_TRANSITION => b.Anonymous.Transition.pResource.as_ref(),
            D3D12_RESOURCE_BARRIER_TYPE_ALIASING => b.Anonymous.Aliasing.pResourceAfter.as_ref(),
            _ => None,
        };
        p.map(|r| windows::core::Interface::as_raw(r) as usize)
    }
}

impl std::ops::Deref for Rec {
    type Target = ID3D12GraphicsCommandList;

    /// The list, with what is held recorded first.
    fn deref(&self) -> &ID3D12GraphicsCommandList {
        if self.any.load(Relaxed) {
            self.flush();
        }
        self.dirty_gpu.store(true, Relaxed);
        &self.list
    }
}

impl super::HostList {
    /// Returns the host `ID3D12Resource` backing this list's indirect-work
    /// budget (`card_budget` if active, otherwise the mapped `budget` buffer),
    /// after [`Self::budget`] has initialized it.
    pub(crate) fn budget_resource(&self) -> Option<&ID3D12Resource> {
        if let Some(Some(card)) = self.card_budget.get() {
            return Some(card);
        }
        self.budget.get()?.as_ref().map(|(buffer, _)| buffer)
    }
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    let [asked, made] = [0, 1].map(|i| STATS[i].swap(0, Relaxed) as f64 / frames);
    let [skipped, enhanced, legacy, coalesced] = [0, 1, 2, 3].map(|i| GROUP_STATS[i].swap(0, Relaxed) as f64 / frames);
    LAST_COALESCED_X10.store((coalesced * 10.0).round() as u64, Relaxed);
    if asked > 0.0 || skipped + enhanced + legacy > 0.0 {
        tracing::info!(
            "barrier calls per frame (VESPER_COALESCE_BARRIERS): {asked:.0} asked for, {made:.0} made of them; enhanced barrier groups (VESPER_SMART_BARRIERS): {skipped:.0} skipped, {enhanced:.0} global ({coalesced:.0} coalesced), {legacy:.0} legacy uav"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_global_preserves_common_and_ors_masks() {
        let a = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_PIXEL_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
        };
        let b = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COPY,
            SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
            AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        };
        let m = merge_global(a, b);
        assert_eq!(m.SyncBefore.0, D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 | D3D12_BARRIER_SYNC_COPY.0);
        assert_eq!(m.SyncAfter.0, D3D12_BARRIER_SYNC_PIXEL_SHADING.0 | D3D12_BARRIER_SYNC_COMPUTE_SHADING.0);
        assert_eq!(
            m.AccessBefore.0,
            D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 | D3D12_BARRIER_ACCESS_COPY_DEST.0
        );
        assert_eq!(
            m.AccessAfter.0,
            D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0
        );

        let with_common = D3D12_GLOBAL_BARRIER {
            AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
            AccessAfter: D3D12_BARRIER_ACCESS_COMMON,
            ..b
        };
        let mc = merge_global(a, with_common);
        assert_eq!(mc.AccessBefore, D3D12_BARRIER_ACCESS_COMMON);
        assert_eq!(mc.AccessAfter, D3D12_BARRIER_ACCESS_COMMON);
        assert_eq!(mc.SyncBefore, D3D12_BARRIER_SYNC_ALL);
        assert_eq!(mc.SyncAfter, D3D12_BARRIER_SYNC_ALL);

        let sync_all_pair = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_ALL,
            SyncAfter: D3D12_BARRIER_SYNC_ALL,
            ..b
        };
        let ma = merge_global(a, sync_all_pair);
        assert_eq!(ma.SyncBefore, D3D12_BARRIER_SYNC_ALL);
        assert_eq!(ma.SyncAfter, D3D12_BARRIER_SYNC_ALL);

        let with_common_before = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_ALL,
            SyncAfter: D3D12_BARRIER_SYNC_PIXEL_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS_COMMON,
            AccessAfter: D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
        };
        let mcb = merge_global(a, with_common_before);
        assert_eq!(mcb.AccessBefore, D3D12_BARRIER_ACCESS_COMMON);
        assert_eq!(mcb.AccessAfter, D3D12_BARRIER_ACCESS_COMMON);
        assert_eq!(mcb.SyncBefore, D3D12_BARRIER_SYNC_ALL);
        assert_eq!(mcb.SyncAfter, D3D12_BARRIER_SYNC_ALL);

        let rt_rt = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_RENDER_TARGET,
            SyncAfter: D3D12_BARRIER_SYNC_RENDER_TARGET,
            AccessBefore: D3D12_BARRIER_ACCESS_RENDER_TARGET,
            AccessAfter: D3D12_BARRIER_ACCESS_RENDER_TARGET,
        };
        let mrt = merge_global(a, rt_rt);
        assert_eq!(mrt.AccessBefore, D3D12_BARRIER_ACCESS_COMMON);
        assert_eq!(mrt.AccessAfter, D3D12_BARRIER_ACCESS_COMMON);
        assert_eq!(mrt.SyncBefore, D3D12_BARRIER_SYNC_ALL);
        assert_eq!(mrt.SyncAfter, D3D12_BARRIER_SYNC_ALL);

        let dsw_uav = normalize_global_barrier(D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_ALL,
            SyncAfter: D3D12_BARRIER_SYNC_ALL,
            AccessBefore: D3D12_BARRIER_ACCESS(0x30),
            AccessAfter: D3D12_BARRIER_ACCESS(0x30),
        });
        assert_eq!(
            (dsw_uav.SyncBefore, dsw_uav.SyncAfter, dsw_uav.AccessBefore, dsw_uav.AccessAfter),
            (
                D3D12_BARRIER_SYNC_ALL,
                D3D12_BARRIER_SYNC_ALL,
                D3D12_BARRIER_ACCESS_COMMON,
                D3D12_BARRIER_ACCESS_COMMON
            )
        );

        let bad_rt_sync = normalize_global_barrier(D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC(0x40 | 0x80),
            SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        });
        assert_eq!(bad_rt_sync.SyncBefore, D3D12_BARRIER_SYNC_ALL);
        assert_eq!(bad_rt_sync.SyncAfter, D3D12_BARRIER_SYNC_COMPUTE_SHADING);
        assert_eq!(bad_rt_sync.AccessBefore, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);
        assert_eq!(bad_rt_sync.AccessAfter, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);

        let bad_vb_ia = normalize_global_barrier(D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC(0x4),
            SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS_VERTEX_BUFFER,
            AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        });
        assert_eq!(bad_vb_ia.SyncBefore, D3D12_BARRIER_SYNC_ALL);
        assert_eq!(bad_vb_ia.AccessBefore, D3D12_BARRIER_ACCESS_VERTEX_BUFFER);
        assert_eq!(bad_vb_ia.AccessAfter, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);

        let unknown_acc = normalize_global_barrier(D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS(0x20000),
            AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
        });
        assert_eq!(
            (unknown_acc.SyncBefore, unknown_acc.SyncAfter, unknown_acc.AccessBefore, unknown_acc.AccessAfter),
            (
                D3D12_BARRIER_SYNC_ALL,
                D3D12_BARRIER_SYNC_ALL,
                D3D12_BARRIER_ACCESS_COMMON,
                D3D12_BARRIER_ACCESS_COMMON
            )
        );

        let valid_compound = merge_global(
            D3D12_GLOBAL_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COPY,
                SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                AccessBefore: D3D12_BARRIER_ACCESS_COPY_DEST,
                AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            },
            D3D12_GLOBAL_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            },
        );
        assert_eq!(
            valid_compound.SyncBefore,
            D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_COPY.0 | D3D12_BARRIER_SYNC_COMPUTE_SHADING.0)
        );
        assert_eq!(valid_compound.SyncAfter, D3D12_BARRIER_SYNC_COMPUTE_SHADING);
        assert_eq!(
            valid_compound.AccessBefore,
            D3D12_BARRIER_ACCESS(D3D12_BARRIER_ACCESS_COPY_DEST.0 | D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0)
        );
        assert_eq!(valid_compound.AccessAfter, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);
    }

    #[test]
    fn coalesces_enhanced_global_and_buffer_barriers_without_debug_errors() {
        let Some(host) = crate::host::host() else {
            return;
        };
        if !host.enhanced_barriers() {
            return;
        }
        let list = host.new_list().unwrap();
        let _ = list.list.list6();
        let Some(_l7) = list.list.list7() else {
            return;
        };
        let a = host.uav_buffer(256).unwrap();
        let b = host.uav_buffer(256).unwrap();
        let g = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_SHADER_RESOURCE,
        };
        let mk_buf = |res: &ID3D12Resource| D3D12_BUFFER_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
            SyncAfter: D3D12_BARRIER_SYNC_EXECUTE_INDIRECT,
            AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            AccessAfter: D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT,
            // SAFETY: borrowed pointer alive for list duration.
            pResource: unsafe { std::mem::transmute_copy(res) },
            Offset: 0,
            Size: u64::MAX,
        };
        // SAFETY: open list and live UAV buffers.
        unsafe {
            assert!(list.list.gpu_dirty());
            assert_eq!(list.list.held_global_sync_before(), None);
            assert!(list.list.enhanced_global(g));
            assert!(!list.list.gpu_dirty(), "enhanced_global should clear dirty_gpu");
            assert_eq!(
                list.list.held_global_sync_before(),
                Some(D3D12_BARRIER_SYNC_COMPUTE_SHADING)
            );
            // Pure state-binding accessor and `has_list6` must neither flush held barriers nor dirty GPU state.
            let _ = list.list.has_list6();
            let _ = list.list.raw_state();
            assert!(!list.list.gpu_dirty());
            assert!(list.list.enhanced_buffers(&[mk_buf(&a)]));
            assert!(list.list.enhanced_buffers(&[mk_buf(&b)]));
            // Overlapping resource should flush prior batch cleanly before staging again.
            assert!(list.list.enhanced_buffers(&[mk_buf(&a)]));
            // Deref (executing command) flushes held barriers and marks GPU dirty again.
            let _ = &*list.list;
            assert!(list.list.gpu_dirty());
            assert_eq!(list.list.held_global_sync_before(), None);
        }
        list.close();
        host.execute(&[&list]);
    }
}
