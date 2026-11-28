//! `GPU_ONLY_COPYBACK=2` tracking and lock-free CPU-read demotion for large
//! GPU-written card buffers (`>= 4 MiB`).
//!
//! Buffers (`>= 4 MiB`) that only receive GPU writes across 60 frames and 16
//! disjoint 64 KiB pieces (or whose CPU-written upload ranges stay strictly
//! disjoint from GPU-written ranges in mode `2`) promote to GPU-only copy-back
//! skip: compare, fetch, and merge are bypassed completely. If the title CPU
//! subsequently reads the GPU-written range ([`note_cpu_read`]), the buffer is
//! immediately demoted back to normal readback without false positives.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock, Weak};

use super::{PIECE, Shadow};

/// Minimum frames with GPU writes before promoting a buffer.
pub(crate) const PROMOTE_FRAMES: u64 = 60;
/// Minimum distinct 64 KiB pieces touched by GPU writes before promotion.
pub(crate) const PROMOTE_PIECES: usize = 16;
/// Minimum buffer size (64 KiB) for WC non-coherent GPU pool buffers.
pub(crate) const WC_NONCOHERENT_MIN_BYTES: u64 = PIECE as u64;
/// Minimum frames with GPU writes before promoting a WC non-coherent buffer.
pub(crate) const WC_PROMOTE_FRAMES: u64 = 4;
/// Minimum distinct 64 KiB pieces before promoting a WC non-coherent buffer.
pub(crate) const WC_PROMOTE_PIECES: usize = 1;

/// `VESPER_GPU_ONLY_COPYBACK`:
/// - `0`: disabled
/// - `1`: strict GPU-only (only buffers with zero CPU writes/reads since creation)
/// - `2` (default): disjoint mode — buffers `>= 4 MiB` with disjoint CPU/GPU regions
pub(crate) fn mode() -> u8 {
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VESPER_GPU_ONLY_COPYBACK").ok().as_deref().map(str::trim) {
        Some("0") => 0,
        Some("1") => 1,
        Some("2") | None => 2,
        Some(_) => 2,
    })
}

pub(crate) fn on() -> bool {
    mode() > 0
}

/// Minimum card buffer size in bytes for GPU-only promotion (`VESPER_GPU_ONLY_MIN_MB`,
/// default `4 MiB`).
pub(crate) fn min_bytes() -> u64 {
    static MIN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MIN.get_or_init(|| {
        std::env::var("VESPER_GPU_ONLY_MIN_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(4)
            << 20
    })
}

/// Lock-free `[min_start, max_end]` envelope of currently promoted buffers.
/// Reads bypass `GPU_ONLY_WATCHED` in 2 relaxed loads whenever `hi == 0` or the
/// CPU read lies outside the envelope.
pub(crate) static GPU_ONLY_BOUNDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Currently promoted card buffers watched for overlapping CPU reads.
static GPU_ONLY_WATCHED: RwLock<Vec<(u64, u64, Weak<Shadow>)>> = RwLock::new(Vec::new());

/// `[0]` promotions, `[1]` CPU-read/overlap demotions, `[2]` skipped compare/fetch ops,
/// `[3]` skipped bytes.
pub(crate) static GPU_ONLY_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn insert_range(ranges: &mut Vec<(usize, usize)>, from: usize, to: usize) {
    if from >= to {
        return;
    }
    let pos = ranges.partition_point(|r| r.1 < from);
    let mut merged_from = from;
    let mut merged_to = to;
    let mut end_idx = pos;
    while end_idx < ranges.len() && ranges[end_idx].0 <= merged_to {
        merged_from = merged_from.min(ranges[end_idx].0);
        merged_to = merged_to.max(ranges[end_idx].1);
        end_idx += 1;
    }
    ranges.splice(pos..end_idx, std::iter::once((merged_from, merged_to)));
}

fn ranges_overlap(a: &[(usize, usize)], b: &[(usize, usize)]) -> bool {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].1 <= b[j].0 {
            i += 1;
        } else if b[j].1 <= a[i].0 {
            j += 1;
        } else {
            return true;
        }
    }
    false
}

/// Per-[`super::Card`] promotion tracker.
#[derive(Default)]
pub(crate) struct GpuOnlyTracker {
    pub(crate) gpu_frames: u64,
    pub(crate) cpu_reads: u64,
    pub(crate) last_frame: u64,
    pub(crate) promoted: bool,
    pub(crate) demoted: bool,
    pub(crate) gpu_ranges: Vec<(usize, usize)>,
    pub(crate) cpu_ranges: Vec<(usize, usize)>,
}

impl GpuOnlyTracker {
    #[allow(dead_code)]
    pub(crate) fn is_promoted(&self) -> bool {
        self.promoted
    }

    pub(crate) fn gpu_piece_count(&self) -> usize {
        self.gpu_ranges
            .iter()
            .map(|&(from, to)| {
                let first = from / PIECE;
                let last = to.div_ceil(PIECE);
                last.saturating_sub(first)
            })
            .sum()
    }

    /// Records a GPU shader write of `[offset, offset + len)` at `frame`.
    /// Returns `true` on the transition into promoted GPU-only state.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn note_gpu_write(&mut self, frame: u64, size: u64, offset: usize, len: usize) -> bool {
        self.note_gpu_write_with(frame, size, offset, len, false)
    }

    /// Records a GPU shader write of `[offset, offset + len)` at `frame`, with
    /// GDKX WC non-coherent GPU pool awareness.
    ///
    /// When `wc_noncoherent` is true and `mode >= 2`, lowers the size floor to
    /// 64 KiB, relaxes promotion to [`WC_PROMOTE_FRAMES`] / [`WC_PROMOTE_PIECES`],
    /// and does not let CPU writes permanently demote the buffer (CPU reads via
    /// [`note_cpu_read`] still demote immediately).
    pub(crate) fn note_gpu_write_with(
        &mut self,
        frame: u64,
        size: u64,
        offset: usize,
        len: usize,
        wc_noncoherent: bool,
    ) -> bool {
        let mode = mode();
        if mode == 0 || self.demoted || len == 0 {
            return false;
        }
        let fast_wc = wc_noncoherent && mode >= 2;
        let floor = if fast_wc { WC_NONCOHERENT_MIN_BYTES } else { min_bytes() };
        if size < floor {
            return false;
        }
        let need_frames = if fast_wc { WC_PROMOTE_FRAMES } else { PROMOTE_FRAMES };
        let need_pieces = if fast_wc { WC_PROMOTE_PIECES } else { PROMOTE_PIECES };
        let to = offset.saturating_add(len);
        // In mode 2, one-shot CPU cold-fill initialization before the first GPU
        // write should not permanently block promotion if CPU writes stop once
        // the GPU owns the buffer. Subsequent CPU writes overlapping `gpu_ranges`
        // still demote non-WC buffers immediately.
        if mode == 2 && self.gpu_frames == 0 && self.gpu_ranges.is_empty() {
            self.cpu_ranges.clear();
        }
        insert_range(&mut self.gpu_ranges, offset, to);
        if mode == 1 && !self.cpu_ranges.is_empty() {
            self.demote();
            return false;
        }
        if !fast_wc && mode == 2 && ranges_overlap(&self.gpu_ranges, &self.cpu_ranges) {
            self.demote();
            return false;
        }
        if frame > self.last_frame {
            self.last_frame = frame;
            self.gpu_frames += 1;
        }
        if !self.promoted
            && self.cpu_reads == 0
            && self.gpu_frames >= need_frames
            && self.gpu_piece_count() >= need_pieces
        {
            self.promoted = true;
            return true;
        }
        false
    }

    /// Records a CPU upload/staging write at `[offset, offset + len)`.
    /// Returns `true` if a promoted buffer had to demote due to overlap (or mode `1`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn note_cpu_write(&mut self, offset: usize, len: usize) -> bool {
        self.note_cpu_write_with(offset, len, false)
    }

    /// Records a CPU upload/staging write at `[offset, offset + len)`.
    /// For WC non-coherent GPU pools in mode `>= 2`, CPU writes upload cleanly
    /// on refresh without permanently demoting the buffer back to GPU->CPU copyback.
    pub(crate) fn note_cpu_write_with(&mut self, offset: usize, len: usize, wc_noncoherent: bool) -> bool {
        if len == 0 {
            return false;
        }
        if wc_noncoherent && mode() >= 2 {
            return false;
        }
        if mode() == 2 && self.gpu_ranges.is_empty() {
            // Cold-fill before any GPU writes; keep tracking after GPU takes over.
            insert_range(&mut self.cpu_ranges, offset, offset.saturating_add(len));
            return false;
        }
        insert_range(&mut self.cpu_ranges, offset, offset.saturating_add(len));
        let conflict = mode() == 1 || ranges_overlap(&self.gpu_ranges, &self.cpu_ranges);
        if conflict {
            let was = self.promoted;
            self.demote();
            return was;
        }
        false
    }

    /// Records a title CPU read overlapping this buffer. Returns `true` if promoted
    /// state was cleared.
    pub(crate) fn note_cpu_read(&mut self, offset: usize, len: usize) -> bool {
        if len == 0 {
            return false;
        }
        // In mode 2, reads strictly inside CPU-written ranges (disjoint from GPU ranges)
        // do not expose stale GPU writes.
        if mode() == 2 {
            let read_range = [(offset, offset.saturating_add(len))];
            if !ranges_overlap(&self.gpu_ranges, &read_range) && !self.gpu_ranges.is_empty() {
                return false;
            }
        }
        self.cpu_reads += 1;
        let was = self.promoted;
        self.demote();
        was
    }

    pub(crate) fn demote(&mut self) {
        self.promoted = false;
        self.demoted = true;
        self.gpu_frames = 0;
    }
}

fn recompute_bounds(watched: &[(u64, u64, Weak<Shadow>)]) {
    if watched.is_empty() {
        GPU_ONLY_BOUNDS[0].store(0, Ordering::Release);
        GPU_ONLY_BOUNDS[1].store(0, Ordering::Release);
        return;
    }
    let lo = watched.iter().map(|w| w.0).min().unwrap_or(0);
    let hi = watched.iter().map(|w| w.1).max().unwrap_or(0);
    GPU_ONLY_BOUNDS[0].store(lo, Ordering::Release);
    GPU_ONLY_BOUNDS[1].store(hi, Ordering::Release);
}

pub(crate) fn watch_promoted(shadow: &Arc<Shadow>) {
    let (start, len) = shadow.span();
    let end = start.saturating_add(len);
    let mut watched = GPU_ONLY_WATCHED.write().unwrap_or_else(|e| e.into_inner());
    watched.retain(|w| w.2.strong_count() > 0 && w.0 != start);
    watched.push((start, end, Arc::downgrade(shadow)));
    recompute_bounds(&watched);
    GPU_ONLY_STATS[0].fetch_add(1, Ordering::Relaxed);
}

/// Lock-free fast-path CPU read notification: demotes any promoted `GPU_ONLY`
/// card buffer whose GPU-written region overlaps `[at, at + len)`.
pub(crate) fn note_cpu_read(at: u64, len: u64) {
    if !on() {
        return;
    }
    let hi = GPU_ONLY_BOUNDS[1].load(Ordering::Acquire);
    if hi == 0 || at >= hi {
        return;
    }
    let end = at.saturating_add(len.max(1));
    let lo = GPU_ONLY_BOUNDS[0].load(Ordering::Acquire);
    if end <= lo {
        return;
    }
    let hits: Vec<Arc<Shadow>> = {
        let watched = GPU_ONLY_WATCHED.read().unwrap_or_else(|e| e.into_inner());
        watched
            .iter()
            .filter(|&&(s, e, _)| s < end && e > at)
            .filter_map(|(_, _, w)| w.upgrade())
            .collect()
    };
    if hits.is_empty() {
        return;
    }
    let mut any_demoted = false;
    for shadow in hits {
        if shadow.demote_gpu_only_if_overlapping(at, len) {
            any_demoted = true;
            GPU_ONLY_STATS[1].fetch_add(1, Ordering::Relaxed);
        }
    }
    if any_demoted {
        let mut watched = GPU_ONLY_WATCHED.write().unwrap_or_else(|e| e.into_inner());
        watched.retain(|(_, _, w)| w.upgrade().is_some_and(|s| s.gpu_only_skip()));
        recompute_bounds(&watched);
    }
}

pub(crate) fn note_skipped(bytes: u64) {
    GPU_ONLY_STATS[2].fetch_add(1, Ordering::Relaxed);
    GPU_ONLY_STATS[3].fetch_add(bytes, Ordering::Relaxed);
}

#[allow(dead_code)]
pub(crate) fn log(frames: f64) {
    if !on() {
        return;
    }
    let promoted = GPU_ONLY_STATS[0].load(Ordering::Relaxed);
    let demoted = GPU_ONLY_STATS[1].load(Ordering::Relaxed);
    let ops = GPU_ONLY_STATS[2].swap(0, Ordering::Relaxed) as f64 / frames;
    let mb = GPU_ONLY_STATS[3].swap(0, Ordering::Relaxed) as f64 / (1 << 20) as f64 / frames;
    if promoted > 0 || demoted > 0 || ops > 0.0 {
        tracing::info!(
            "GPU_ONLY_COPYBACK={}: {} promoted, {} demoted on CPU read; per frame skipped: {:.0} compare/fetch ops ({:.1} MB)",
            mode(),
            promoted,
            demoted,
            ops,
            mb
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_promotes_after_60_frames_and_16_pieces_and_demotes_on_overlap() {
        let mut t = GpuOnlyTracker::default();
        let big = 8 << 20;
        // 16 distinct 64 KiB pieces across 59 frames: not yet promoted.
        for f in 1..=59 {
            for p in 0..16 {
                assert!(!t.note_gpu_write(f, big, p * PIECE, 256));
            }
        }
        assert!(!t.is_promoted());
        // 60th frame promotes!
        assert!(t.note_gpu_write(60, big, 0, 256));
        assert!(t.is_promoted());

        // CPU write in a disjoint offset (> 2 MiB) keeps promotion intact in mode 2.
        if mode() == 2 {
            assert!(!t.note_cpu_write(4 << 20, 4096));
            assert!(t.is_promoted());
            // CPU read in the CPU-only range does not demote in mode 2.
            assert!(!t.note_cpu_read(4 << 20, 64));
            assert!(t.is_promoted());
        }
        // CPU read overlapping GPU-written piece demotes immediately.
        assert!(t.note_cpu_read(0, 64));
        assert!(!t.is_promoted());
        // Subsequent GPU writes stay un-promoted once demoted.
        assert!(!t.note_gpu_write(120, big, 0, 256));
    }

    #[test]
    fn tracker_rejects_small_buffers_and_overlapping_cpu_writes() {
        let mut t = GpuOnlyTracker::default();
        let small = 1 << 20; // < 4 MiB default
        for f in 1..=70 {
            assert!(!t.note_gpu_write(f, small, 0, 16 * PIECE));
        }
        assert!(!t.is_promoted());

        let mut t2 = GpuOnlyTracker::default();
        let big = 8 << 20;
        // Initial cold-fill CPU write before any GPU write is cleared on first GPU write in mode 2,
        // but any CPU write overlapping GPU writes once active rejects promotion permanently.
        assert!(!t2.note_gpu_write(1, big, 0, 20 * PIECE));
        t2.note_cpu_write(0, 4096);
        for f in 2..=65 {
            // GPU write overlaps active CPU write at offset 0 -> rejected.
            assert!(!t2.note_gpu_write(f, big, 0, 20 * PIECE));
        }
        assert!(!t2.is_promoted());

        // One-shot cold-fill before any GPU writes still promotes after 60 GPU-only frames in mode 2.
        let mut t3 = GpuOnlyTracker::default();
        t3.note_cpu_write(0, big as usize);
        let mut promoted = false;
        for f in 1..=60 {
            if t3.note_gpu_write(f, big, 0, 20 * PIECE) {
                promoted = true;
            }
        }
        assert!(promoted && t3.is_promoted());
        assert!(t3.note_cpu_write(0, 4096));
        assert!(!t3.is_promoted());
    }

    #[test]
    fn wc_noncoherent_promotes_64k_in_4_frames_survives_cpu_write_and_demotes_on_cpu_read() {
        if mode() < 2 {
            return;
        }
        let mut t = GpuOnlyTracker::default();
        let sz = 64 << 10; // 64 KiB, well below default 4 MiB floor
        for f in 1..=3 {
            assert!(!t.note_gpu_write_with(f, sz, 0, 256, true));
        }
        assert!(!t.is_promoted());
        assert!(t.note_gpu_write_with(4, sz, 0, 256, true));
        assert!(t.is_promoted());

        // Overlapping CPU write on a WC non-coherent buffer must NOT permanently demote it.
        assert!(!t.note_cpu_write_with(0, 256, true));
        assert!(t.is_promoted());
        assert!(!t.demoted);

        // CPU read overlapping the GPU-written region MUST still demote immediately.
        assert!(t.note_cpu_read(0, 64));
        assert!(!t.is_promoted());
        assert!(t.demoted);
        assert!(!t.note_gpu_write_with(10, sz, 0, 256, true));
    }

    #[test]
    fn bounds_fast_path_skips_when_outside_envelope() {
        GPU_ONLY_BOUNDS[0].store(0x2_0000_0000, Ordering::Release);
        GPU_ONLY_BOUNDS[1].store(0x2_0100_0000, Ordering::Release);
        // Outside envelope (below or above) exits immediately without touching watched lock.
        note_cpu_read(0x1_0000_0000, 0x1000);
        note_cpu_read(0x2_0100_0000, 0x1000);
        GPU_ONLY_BOUNDS[0].store(0, Ordering::Release);
        GPU_ONLY_BOUNDS[1].store(0, Ordering::Release);
    }
}
