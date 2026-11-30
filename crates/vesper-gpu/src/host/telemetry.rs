//! Release-mode OS health logging, per-frame present-interval CSV recording,
//! and opt-in PIX CPU timeline markers for open-world driving triage.

use std::ffi::CStr;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Instant;

/// Minimum per-frame draws sustained across `GAMEPLAY_STREAK_MIN` consecutive
/// presented frames to treat the session as active 3D gameplay rather than
/// boot logos, loading screens, or menus (which typically submit 3–40 draws).
const GAMEPLAY_DRAWS_MIN: u64 = 200;
const GAMEPLAY_STREAK_MIN: u32 = 20;
/// Consecutive low-draw frames required to treat the session as paused / in a menu.
pub(crate) const MENU_PAUSE_STREAK_MIN: u32 = 6;
/// Consecutive high-draw frames required to resume active 3D gameplay after a menu pause.
const GAMEPLAY_RESUME_STREAK_MIN: u32 = 6;

static LAST_DRAWS_TOTAL: AtomicU64 = AtomicU64::new(u64::MAX);
static GAMEPLAY_STREAK: AtomicU32 = AtomicU32::new(0);
static LOW_DRAWS_STREAK: AtomicU32 = AtomicU32::new(0);
static IN_GAMEPLAY: AtomicBool = AtomicBool::new(false);
static GAMEPLAY_ACTIVE_NOW: AtomicBool = AtomicBool::new(false);
static GAMEPLAY_START: OnceLock<Instant> = OnceLock::new();

#[inline]
fn step_gameplay_detector(
    draws_total: u64,
    now: Instant,
    last_total: &AtomicU64,
    streak: &AtomicU32,
    in_gameplay: &AtomicBool,
    started_at: &OnceLock<Instant>,
) -> bool {
    if in_gameplay.load(Ordering::Acquire) {
        return false;
    }
    let prev = last_total.swap(draws_total, Ordering::AcqRel);
    if prev == u64::MAX {
        return false;
    }
    let delta = draws_total.saturating_sub(prev);
    if delta >= GAMEPLAY_DRAWS_MIN {
        if streak.fetch_add(1, Ordering::AcqRel) + 1 >= GAMEPLAY_STREAK_MIN {
            started_at.get_or_init(|| now);
            return !in_gameplay.swap(true, Ordering::AcqRel);
        }
    } else {
        streak.store(0, Ordering::Release);
    }
    false
}

#[inline]
fn step_active_gameplay(delta: u64, active_now: &AtomicBool, resume_streak: &AtomicU32, low_streak: &AtomicU32) {
    if active_now.load(Ordering::Acquire) {
        if delta < GAMEPLAY_DRAWS_MIN {
            if low_streak.fetch_add(1, Ordering::AcqRel) + 1 >= MENU_PAUSE_STREAK_MIN {
                active_now.store(false, Ordering::Release);
                resume_streak.store(0, Ordering::Release);
            }
        } else {
            low_streak.store(0, Ordering::Release);
        }
    } else if delta >= GAMEPLAY_DRAWS_MIN {
        if resume_streak.fetch_add(1, Ordering::AcqRel) + 1 >= GAMEPLAY_RESUME_STREAK_MIN {
            active_now.store(true, Ordering::Release);
            low_streak.store(0, Ordering::Release);
        }
    } else {
        resume_streak.store(0, Ordering::Release);
    }
}

#[inline]
fn observe_gameplay_draws(draws_total: u64) {
    if IN_GAMEPLAY.load(Ordering::Acquire) {
        let prev = LAST_DRAWS_TOTAL.swap(draws_total, Ordering::AcqRel);
        if prev != u64::MAX {
            step_active_gameplay(
                draws_total.saturating_sub(prev),
                &GAMEPLAY_ACTIVE_NOW,
                &GAMEPLAY_STREAK,
                &LOW_DRAWS_STREAK,
            );
        }
        return;
    }
    let now = Instant::now();
    if step_gameplay_detector(
        draws_total,
        now,
        &LAST_DRAWS_TOTAL,
        &GAMEPLAY_STREAK,
        &IN_GAMEPLAY,
        &GAMEPLAY_START,
    ) {
        GAMEPLAY_ACTIVE_NOW.store(true, Ordering::Release);
        LOW_DRAWS_STREAK.store(0, Ordering::Release);
        GAMEPLAY_STREAK.store(0, Ordering::Release);
        tracing::info!(
            streak = GAMEPLAY_STREAK_MIN,
            min_draws = GAMEPLAY_DRAWS_MIN,
            "benchmark gameplay phase started"
        );
    }
}

/// Whether the title has sustained 3D gameplay draws past menus/loading.
#[inline]
pub fn in_gameplay() -> bool {
    IN_GAMEPLAY.load(Ordering::Acquire)
}

/// Whether 3D gameplay is currently active (true once [`in_gameplay`] latches,
/// pausing during in-game / escape menus and resuming when 3D draws return).
#[inline]
pub(crate) fn in_active_gameplay() -> bool {
    GAMEPLAY_ACTIVE_NOW.load(Ordering::Acquire)
}

/// Milliseconds elapsed since 3D gameplay began, or `None` while still in boot/menus.
#[inline]
pub fn gameplay_elapsed_ms() -> Option<u64> {
    if !in_gameplay() {
        return None;
    }
    GAMEPLAY_START
        .get()
        .map(|t| t.elapsed().as_millis() as u64)
}

/// Accumulated submission preparation microseconds since the last presented
/// frame (`VESPER_FRAME_CSV`).
static FRAME_PREP_US: AtomicU64 = AtomicU64::new(0);

#[inline]
pub(crate) fn add_frame_prep_us(us: u64) {
    FRAME_PREP_US.fetch_add(us, Ordering::Relaxed);
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct OsHealth {
    pub phys_free_mb: u64,
    pub commit_avail_mb: u64,
    pub ws_mb: u64,
    pub private_mb: u64,
    pub page_faults: u32,
    pub user_us: u64,
    pub kernel_us: u64,
}

struct OsPrev {
    at: Instant,
    page_faults: u32,
    user_us: u64,
    kernel_us: u64,
}

static OS_PREV: Mutex<Option<OsPrev>> = Mutex::new(None);

#[cfg(windows)]
fn filetime_us(ft: windows_sys::Win32::Foundation::FILETIME) -> u64 {
    ((u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)) / 10
}

#[cfg(windows)]
pub(crate) fn sample_os_health() -> Option<OsHealth> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    // SAFETY: Plain Win32 structs zero-initialized and populated by OS APIs for current process.
    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) == 0 {
            return None;
        }
        let proc_handle = GetCurrentProcess();
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        if K32GetProcessMemoryInfo(proc_handle, &mut counters, counters.cb) == 0 {
            return None;
        }
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        if GetProcessTimes(proc_handle, &mut created, &mut exited, &mut kernel, &mut user) == 0 {
            return None;
        }
        Some(OsHealth {
            phys_free_mb: mem.ullAvailPhys >> 20,
            commit_avail_mb: mem.ullAvailPageFile >> 20,
            ws_mb: (counters.WorkingSetSize as u64) >> 20,
            private_mb: (counters.PagefileUsage as u64) >> 20,
            page_faults: counters.PageFaultCount,
            user_us: filetime_us(user),
            kernel_us: filetime_us(kernel),
        })
    }
}

#[cfg(not(windows))]
pub(crate) fn sample_os_health() -> Option<OsHealth> {
    None
}

#[cfg(windows)]
fn current_phys_free_mb() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: Plain Win32 struct zero-initialized and filled by GlobalMemoryStatusEx.
    unsafe {
        let mut mem: MEMORYSTATUSEX = std::mem::zeroed();
        mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut mem) != 0 {
            mem.ullAvailPhys >> 20
        } else {
            0
        }
    }
}

#[cfg(not(windows))]
fn current_phys_free_mb() -> u64 {
    0
}

/// Logs the 5-second OS memory, page-fault, and user/kernel CPU health line.
pub(crate) fn os_health_line() {
    let Some(snap) = sample_os_health() else {
        return;
    };
    let now = Instant::now();
    let mut prev = OS_PREV.lock().unwrap_or_else(|e| e.into_inner());
    let (faults_per_sec, user_pct, user_cores, kernel_pct, kernel_cores) = match prev.as_ref() {
        Some(p) => {
            let dt = now.duration_since(p.at).as_secs_f64();
            if dt > 0.0 {
                let dt_us = dt * 1e6;
                let logical_cpus = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
                let user_c = snap.user_us.saturating_sub(p.user_us) as f64 / dt_us;
                let kernel_c = snap.kernel_us.saturating_sub(p.kernel_us) as f64 / dt_us;
                let faults = f64::from(snap.page_faults.wrapping_sub(p.page_faults)) / dt;
                (
                    faults,
                    (user_c / logical_cpus) * 100.0,
                    user_c,
                    (kernel_c / logical_cpus) * 100.0,
                    kernel_c,
                )
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0)
            }
        }
        None => (0.0, 0.0, 0.0, 0.0, 0.0),
    };
    *prev = Some(OsPrev {
        at: now,
        page_faults: snap.page_faults,
        user_us: snap.user_us,
        kernel_us: snap.kernel_us,
    });
    tracing::info!(
        "os health: phys_free {} MB, commit_avail {} MB, ws {} MB, private {} MB, page_faults {:.0}/s, cpu_user {:.1}% ({:.2}c), cpu_kernel {:.1}% ({:.2}c)",
        snap.phys_free_mb,
        snap.commit_avail_mb,
        snap.ws_mb,
        snap.private_mb,
        faults_per_sec,
        user_pct,
        user_cores,
        kernel_pct,
        kernel_cores
    );
}

#[derive(Clone, Copy, Debug)]
struct FrameRow {
    timestamp_ms: f64,
    frame_ms: f64,
    prep_ms: f64,
    draws: u64,
    phys_free_mb: u64,
}

fn format_csv_row(row: &FrameRow) -> String {
    format!(
        "{:.2},{:.3},{:.3},{},{}\n",
        row.timestamp_ms, row.frame_ms, row.prep_ms, row.draws, row.phys_free_mb
    )
}

struct CsvState {
    start: Instant,
    prev_frame: Option<Instant>,
    prev_draws: u64,
}

struct CsvLogger {
    tx: mpsc::SyncSender<FrameRow>,
    state: Mutex<CsvState>,
    dropped_warned: AtomicBool,
}

static CSV_LOGGER: OnceLock<Option<CsvLogger>> = OnceLock::new();

fn csv_logger() -> Option<&'static CsvLogger> {
    CSV_LOGGER
        .get_or_init(|| {
            let raw = std::env::var_os("VESPER_FRAME_CSV")?;
            if raw.is_empty() {
                return None;
            }
            let path = PathBuf::from(raw);
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
                && let Err(e) = std::fs::create_dir_all(parent)
            {
                tracing::warn!(?path, error = %e, "could not create VESPER_FRAME_CSV directory");
                return None;
            }
            let file = match std::fs::File::create(&path) {
                Ok(f) => f,
                Err(e) => {
                    tracing::warn!(?path, error = %e, "could not create VESPER_FRAME_CSV file");
                    return None;
                }
            };
            let (tx, rx) = mpsc::sync_channel::<FrameRow>(4096);
            let spawn_path = path.clone();
            if let Err(e) = std::thread::Builder::new()
                .name("vesper-frame-csv".to_owned())
                .spawn(move || {
                    let mut writer = std::io::BufWriter::with_capacity(64 * 1024, file);
                    if let Err(err) = writer.write_all(b"timestamp_ms,frame_ms,prep_ms,draws,phys_free_mb\n") {
                        tracing::warn!(?spawn_path, error = %err, "failed writing VESPER_FRAME_CSV header");
                        return;
                    }
                    let mut buffered = 0u32;
                    while let Ok(row) = rx.recv() {
                        if writer.write_all(format_csv_row(&row).as_bytes()).is_err() {
                            break;
                        }
                        buffered += 1;
                        while let Ok(more) = rx.try_recv() {
                            if writer.write_all(format_csv_row(&more).as_bytes()).is_err() {
                                return;
                            }
                            buffered += 1;
                            if buffered >= 30 {
                                let _ = writer.flush();
                                buffered = 0;
                            }
                        }
                        if buffered >= 30 || rx.try_recv().is_err() {
                            let _ = writer.flush();
                            buffered = 0;
                        }
                    }
                    let _ = writer.flush();
                })
            {
                tracing::warn!(?path, error = %e, "could not spawn vesper-frame-csv thread");
                return None;
            }
            tracing::info!(?path, "recording per-frame present CSV");
            Some(CsvLogger {
                tx,
                state: Mutex::new(CsvState {
                    start: Instant::now(),
                    prev_frame: None,
                    prev_draws: crate::draw::drawn(),
                }),
                dropped_warned: AtomicBool::new(false),
            })
        })
        .as_ref()
}

/// Records one presented frame to `VESPER_FRAME_CSV` when enabled, and updates
/// the sustained-3D gameplay detector (`in_gameplay` / `gameplay_elapsed_ms`).
pub(crate) fn record_frame(draws_total: u64) {
    observe_gameplay_draws(draws_total);
    let Some(logger) = csv_logger() else {
        return;
    };
    let now = Instant::now();
    let prep_ms = FRAME_PREP_US.swap(0, Ordering::Relaxed) as f64 / 1000.0;
    let mut state = logger.state.lock().unwrap_or_else(|e| e.into_inner());
    let prev = state.prev_frame.replace(now);
    let draws = draws_total.saturating_sub(state.prev_draws);
    state.prev_draws = draws_total;
    let timestamp_ms = now.duration_since(state.start).as_secs_f64() * 1000.0;
    drop(state);

    let Some(prev_at) = prev else {
        // First present has no prior present interval yet; establish baseline timestamp.
        return;
    };
    let row = FrameRow {
        timestamp_ms,
        frame_ms: now.duration_since(prev_at).as_secs_f64() * 1000.0,
        prep_ms,
        draws,
        phys_free_mb: current_phys_free_mb(),
    };
    if logger.tx.try_send(row).is_err() && !logger.dropped_warned.swap(true, Ordering::Relaxed) {
        tracing::warn!("VESPER_FRAME_CSV writer channel full; dropping oldest overflow rows");
    }
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct PixFns {
    begin: unsafe extern "system" fn(u64, *const std::ffi::c_char),
    end: unsafe extern "system" fn(),
}

#[cfg(windows)]
static PIX_FNS: OnceLock<Option<PixFns>> = OnceLock::new();

#[cfg(windows)]
fn pix_fns() -> Option<&'static PixFns> {
    PIX_FNS
        .get_or_init(|| {
            if std::env::var("VESPER_PIX_MARKERS").as_deref() != Ok("1") {
                return None;
            }
            use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
            let mut candidates: Vec<String> = Vec::new();
            if let Ok(custom) = std::env::var("VESPER_PIX_DLL")
                && !custom.trim().is_empty()
            {
                candidates.push(custom);
            }
            candidates.push("WinPixEventRuntime.dll".to_owned());
            candidates.push("WinPixEventRuntime_OneCore.dll".to_owned());
            candidates.push(r"C:\Program Files\Microsoft PIX\2611.19\WinPixEventRuntime_OneCore.dll".to_owned());

            for path in candidates {
                let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
                // SAFETY: NUL-terminated UTF-16 DLL path; module stays loaded for process lifetime.
                let module = unsafe { LoadLibraryW(wide.as_ptr()) };
                if module.is_null() {
                    continue;
                }
                // SAFETY: querying standard WinPixEventRuntime exports from loaded module.
                unsafe {
                    let Some(begin_raw) = GetProcAddress(module, c"PIXBeginEventOnThread".as_ptr().cast()) else {
                        continue;
                    };
                    let Some(end_raw) = GetProcAddress(module, c"PIXEndEventOnThread".as_ptr().cast()) else {
                        continue;
                    };
                    let begin: unsafe extern "system" fn(u64, *const std::ffi::c_char) =
                        std::mem::transmute(begin_raw);
                    let end: unsafe extern "system" fn() = std::mem::transmute(end_raw);
                    tracing::info!(dll = %path, "PIX CPU markers enabled (VESPER_PIX_MARKERS=1)");
                    return Some(PixFns { begin, end });
                }
            }
            tracing::warn!("VESPER_PIX_MARKERS=1 set, but no WinPixEventRuntime DLL could be loaded");
            None
        })
        .as_ref()
}

/// Scoped CPU timeline event emitted to PIX / ETW when `VESPER_PIX_MARKERS=1`.
pub(crate) struct PixScope(bool);

#[inline]
pub(crate) fn pix_scope(color: u64, label: &'static CStr) -> PixScope {
    #[cfg(windows)]
    if let Some(fns) = pix_fns() {
        // SAFETY: `label` is `'static CStr` (valid NUL-terminated ASCII/UTF-8 for the scope).
        unsafe { (fns.begin)(color, label.as_ptr()) };
        return PixScope(true);
    }
    #[cfg(not(windows))]
    let _ = (color, label);
    PixScope(false)
}

impl Drop for PixScope {
    #[inline]
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.0
            && let Some(fns) = pix_fns()
        {
            // SAFETY: matched 1:1 with `PIXBeginEventOnThread` from `pix_scope`.
            unsafe { (fns.end)() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_csv_row_is_stable() {
        let line = format_csv_row(&FrameRow {
            timestamp_ms: 1234.567,
            frame_ms: 33.3334,
            prep_ms: 5.1256,
            draws: 7421,
            phys_free_mb: 8192,
        });
        assert_eq!(line, "1234.57,33.333,5.126,7421,8192\n");
    }

    #[test]
    fn pix_scope_is_noop_when_disabled() {
        let scope = pix_scope(0xff_00_ff_00, c"vesper:test");
        assert!(!scope.0);
        drop(scope);
    }

    #[cfg(windows)]
    #[test]
    fn os_health_snapshot_succeeds() {
        let snap = sample_os_health().expect("Win32 OS health query should succeed");
        assert!(snap.ws_mb > 0);
        assert!(snap.phys_free_mb > 0);
    }

    #[test]
    fn gameplay_detector_latches_only_after_sustained_3d_draws() {
        let last = AtomicU64::new(u64::MAX);
        let streak = AtomicU32::new(0);
        let active = AtomicBool::new(false);
        let started = OnceLock::new();
        let t0 = Instant::now();
        let mut total = 100u64;

        // First frame only initializes `last`; low-draw menu frames never latch.
        assert!(!step_gameplay_detector(total, t0, &last, &streak, &active, &started));
        for _ in 0..30 {
            total += 25;
            assert!(!step_gameplay_detector(total, t0, &last, &streak, &active, &started));
        }
        assert!(!active.load(Ordering::Acquire));

        // 19 high-draw frames followed by 1 menu frame resets streak.
        for _ in 0..(GAMEPLAY_STREAK_MIN - 1) {
            total += GAMEPLAY_DRAWS_MIN;
            assert!(!step_gameplay_detector(total, t0, &last, &streak, &active, &started));
        }
        total += 10;
        assert!(!step_gameplay_detector(total, t0, &last, &streak, &active, &started));
        assert_eq!(streak.load(Ordering::Acquire), 0);

        // 20 consecutive high-draw frames latches once and records start timestamp.
        for i in 1..=GAMEPLAY_STREAK_MIN {
            total += GAMEPLAY_DRAWS_MIN + 500;
            let transitioned = step_gameplay_detector(total, t0, &last, &streak, &active, &started);
            assert_eq!(transitioned, i == GAMEPLAY_STREAK_MIN);
        }
        assert!(active.load(Ordering::Acquire));
        assert!(started.get().is_some());
        // Subsequent high-draw frames do not re-trigger transition.
        total += 5000;
        assert!(!step_gameplay_detector(total, t0, &last, &streak, &active, &started));
    }

    #[test]
    fn active_gameplay_pauses_in_menus_and_tolerates_isolated_zero_draw_frames() {
        let last = AtomicU64::new(u64::MAX);
        let streak = AtomicU32::new(0);
        let low = AtomicU32::new(0);
        let in_gp = AtomicBool::new(false);
        let active_now = AtomicBool::new(false);
        let started = OnceLock::new();
        let t0 = Instant::now();
        let mut total = 0u64;

        let step = |draws: u64, total: &mut u64| {
            *total += draws;
            if !in_gp.load(Ordering::Acquire) {
                if step_gameplay_detector(*total, t0, &last, &streak, &in_gp, &started) {
                    active_now.store(true, Ordering::Release);
                    low.store(0, Ordering::Release);
                    streak.store(0, Ordering::Release);
                }
            } else {
                let prev = last.swap(*total, Ordering::AcqRel);
                if prev != u64::MAX {
                    step_active_gameplay(total.saturating_sub(prev), &active_now, &streak, &low);
                }
            }
        };

        // Boot menus keep both flags false.
        for _ in 0..10 {
            step(10, &mut total);
            assert!(!active_now.load(Ordering::Acquire));
        }

        // 20 frames >= 200 draws latch both flags.
        for _ in 0..GAMEPLAY_STREAK_MIN {
            step(1000, &mut total);
        }
        assert!(in_gp.load(Ordering::Acquire));
        assert!(active_now.load(Ordering::Acquire));

        // 1-2 isolated 0-draw frames keep active_now = true (sawtooth tolerance).
        step(0, &mut total);
        step(0, &mut total);
        assert!(active_now.load(Ordering::Acquire));
        step(8000, &mut total);
        assert!(active_now.load(Ordering::Acquire));

        // 6 consecutive low-draw frames (escape menu) pause active_now while keeping in_gp true.
        for _ in 0..(MENU_PAUSE_STREAK_MIN - 1) {
            step(84, &mut total);
            assert!(active_now.load(Ordering::Acquire));
        }
        step(84, &mut total);
        assert!(in_gp.load(Ordering::Acquire));
        assert!(!active_now.load(Ordering::Acquire));

        // 6 consecutive >= 200 draw frames resume active_now.
        for _ in 0..(GAMEPLAY_RESUME_STREAK_MIN - 1) {
            step(5000, &mut total);
            assert!(!active_now.load(Ordering::Acquire));
        }
        step(5000, &mut total);
        assert!(active_now.load(Ordering::Acquire));
    }
}
