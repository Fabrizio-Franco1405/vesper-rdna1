//! Direct `rep movsb` title-memory copy with VEH fault recovery (`VESPER_COPY_PLAIN`).
//!
//! Copies from or into title memory without taking a kernel syscall (`ReadProcessMemory` /
//! `NtWriteVirtualMemory`) on the common path. Any access violation or guard-page fault on
//! the single `rep movsb` instruction is caught by a vectored exception handler and steered
//! to [`vesper_plain_copy_exit`], returning the fault cleanly (and re-arming `PAGE_GUARD`
//! pages so title guard watches are never silently consumed).

use std::sync::atomic::{AtomicU64, Ordering};
use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, NTSTATUS, STATUS_GUARD_PAGE_VIOLATION};
use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, VirtualProtect, VirtualQuery,
};

/// Whether [`copy`] uses direct `rep movsb` + VEH (`VESPER_COPY_PLAIN`, default on).
pub(crate) fn on() -> bool {
    crate::toggled!("VESPER_COPY_PLAIN")
}

/// `[0]` copies succeeded, `[1]` bytes copied, `[2]` fault fallbacks, `[3]` guard pages re-armed.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

#[allow(dead_code)]
pub(crate) fn per_frame(frames: f64) -> [f64; 4] {
    std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed) as f64 / frames)
}

#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".globl vesper_plain_copy",
    ".globl vesper_plain_copy_at",
    ".globl vesper_plain_copy_exit",
    // rcx destination, rdx source, r8 bytes -> rax: 0 when all bytes copied, non-zero on fault.
    // Leaf function keeping rsi/rdi in volatile r10/r11 so stack walks need no unwind prologue.
    "vesper_plain_copy:",
    "mov r10, rsi",
    "mov r11, rdi",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    "xor eax, eax",
    "vesper_plain_copy_at:",
    "rep movsb",
    "jmp vesper_plain_copy_done",
    "vesper_plain_copy_exit:",
    "mov eax, 1",
    "vesper_plain_copy_done:",
    "mov rsi, r10",
    "mov rdi, r11",
    "ret",
);

#[cfg(target_arch = "x86_64")]
unsafe extern "system" {
    fn vesper_plain_copy(dst: *mut u8, src: *const u8, len: usize) -> u32;
    static vesper_plain_copy_at: u8;
    static vesper_plain_copy_exit: u8;
}

#[cfg(target_arch = "x86_64")]
unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
    // SAFETY: `info` is supplied by Windows VEH dispatch.
    let record = unsafe { &*(*info).ExceptionRecord };
    let at_rip = &raw const vesper_plain_copy_at as u64;
    if record.ExceptionAddress as u64 != at_rip {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    if record.ExceptionCode == STATUS_GUARD_PAGE_VIOLATION {
        if record.NumberParameters >= 2 {
            let fault_addr = (record.ExceptionInformation[1] as usize) & !4095;
            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: query valid process virtual range at fault address.
            if unsafe { VirtualQuery(fault_addr as *const _, &mut mbi, size_of_val(&mbi)) } != 0
                && mbi.State == MEM_COMMIT
                && mbi.Protect & PAGE_GUARD == 0
            {
                let mut old = 0u32;
                // SAFETY: restore PAGE_GUARD consumed by the single-shot guard fault.
                if unsafe { VirtualProtect(fault_addr as *const _, 4096, mbi.Protect | PAGE_GUARD, &mut old) } != 0 {
                    COUNTS[3].fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        // SAFETY: `ContextRecord` is valid for active VEH handling.
        unsafe { (*(*info).ContextRecord).Rip = &raw const vesper_plain_copy_exit as u64 };
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    if record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION as NTSTATUS {
        // SAFETY: `ContextRecord` is valid for active VEH handling.
        unsafe { (*(*info).ContextRecord).Rip = &raw const vesper_plain_copy_exit as u64 };
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    EXCEPTION_CONTINUE_SEARCH
}

fn ensure_veh() {
    #[cfg(target_arch = "x86_64")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        // SAFETY: `on_fault` only inspects its own assembly RIP and re-arms guard pages.
        ONCE.call_once(|| unsafe {
            AddVectoredExceptionHandler(1, Some(on_fault));
        });
    }
}

/// Copies `len` bytes from `src` to `dst` using direct `rep movsb` protected by VEH.
/// Returns `false` if any page faults (uncommitted, `PAGE_NOACCESS`, read-only dst, or
/// `PAGE_GUARD`) so the caller can fall back to guarded or kernel paths.
///
/// # Safety
/// `src` and `dst` must not overlap within live committed pages; `dst` must be valid
/// our-owned or writable memory of `len` bytes when returning `true`.
#[allow(dead_code)]
pub(crate) unsafe fn copy(src: *const u8, dst: *mut u8, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    if src.is_null() || dst.is_null() {
        return false;
    }
    #[cfg(target_arch = "x86_64")]
    if on() {
        ensure_veh();
        // SAFETY: protected by VEH at `vesper_plain_copy_at`.
        let failed = unsafe { vesper_plain_copy(dst, src, len) } != 0;
        if !failed {
            COUNTS[0].fetch_add(1, Ordering::Relaxed);
            COUNTS[1].fetch_add(len as u64, Ordering::Relaxed);
            return true;
        }
        COUNTS[2].fetch_add(1, Ordering::Relaxed);
        return false;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, MEM_RELEASE, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    struct Alloc(*mut u8);
    impl Alloc {
        fn new(bytes: usize) -> Self {
            // SAFETY: test allocation owned by this struct.
            let p = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_COMMIT | windows_sys::Win32::System::Memory::MEM_RESERVE, PAGE_READWRITE) };
            assert!(!p.is_null());
            Self(p.cast())
        }
    }
    impl Drop for Alloc {
        fn drop(&mut self) {
            // SAFETY: owned by `Alloc`.
            unsafe { VirtualFree(self.0.cast(), 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn plain_copy_handles_aligned_unaligned_and_readonly_sources() {
        let src = Alloc::new(3 * 4096);
        let dst = Alloc::new(3 * 4096);
        // SAFETY: inside owned 3-page allocations.
        unsafe {
            let slice = std::slice::from_raw_parts_mut(src.0, 3 * 4096);
            for (i, b) in slice.iter_mut().enumerate() {
                *b = (i.wrapping_mul(29) ^ 0x55) as u8;
            }
            let mut old = 0u32;
            assert_ne!(VirtualProtect(src.0.cast(), 3 * 4096, PAGE_READONLY, &mut old), 0);
            for &(off, len) in &[(0usize, 0usize), (0, 17), (13, 4099), (4091, 8190), (0, 3 * 4096)] {
                std::ptr::write_bytes(dst.0.add(off), 0, len);
                assert!(copy(src.0.add(off), dst.0.add(off), len), "off={off} len={len}");
                assert_eq!(
                    std::slice::from_raw_parts(dst.0.add(off), len),
                    &slice[off..off + len]
                );
            }
            assert_ne!(VirtualProtect(src.0.cast(), 3 * 4096, PAGE_READWRITE, &mut old), 0);
        }
    }

    #[test]
    fn plain_copy_returns_false_on_fault_and_preserves_guard_pages() {
        let src = Alloc::new(2 * 4096);
        let mut dst = vec![0u8; 2 * 4096];
        let mut old = 0u32;
        // SAFETY: owned 2-page test allocation.
        unsafe {
            assert_ne!(VirtualProtect(src.0.add(4096).cast(), 4096, PAGE_NOACCESS, &mut old), 0);
            assert!(!copy(src.0, dst.as_mut_ptr(), 2 * 4096));

            assert_ne!(VirtualProtect(src.0.add(4096).cast(), 4096, PAGE_READWRITE | PAGE_GUARD, &mut old), 0);
            assert!(!copy(src.0, dst.as_mut_ptr(), 2 * 4096));

            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            assert_ne!(VirtualQuery(src.0.add(4096).cast(), &mut mbi, size_of_val(&mbi)), 0);
            assert_ne!(mbi.Protect & PAGE_GUARD, 0, "PAGE_GUARD must stay armed after fault");

            assert_ne!(VirtualFree(src.0.add(4096).cast(), 4096, MEM_DECOMMIT), 0);
            assert!(!copy(src.0, dst.as_mut_ptr(), 2 * 4096));
        }
    }
}
