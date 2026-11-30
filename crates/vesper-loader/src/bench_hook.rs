//! Byte-verified x86-64 `call rel32` hook for per-frame title script-tick callbacks.
//!
//! When an automated benchmark suite is active (`VESPER_BENCH_SCRIPT`), this
//! module redirects a single verified `call rel32` site inside the title's
//! script-thread tick path through a tiny near-allocated trampoline that runs
//! the original callee first and then invokes a Rust `extern "C" fn()` callback
//! on the same thread and TLS context. When no benchmark script is configured,
//! nothing is allocated or patched.

/// Description of a single 5-byte `call rel32` site inside a mapped title image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallHookSite {
    /// RVA of the 5-byte `E8 <rel32>` instruction to redirect.
    pub call_rva: usize,
    /// RVA of the original callee invoked by that instruction.
    pub target_rva: usize,
    /// Exact 5 bytes expected at `base + call_rva` before patching.
    pub expected: [u8; 5],
}

/// Encodes a 5-byte `call rel32` from `at` to `to`, or `None` if out of +/-2 GiB range.
pub fn encode_call_rel32(at: usize, to: usize) -> Option<[u8; 5]> {
    let delta = (to as i128) - (at as i128) - 5;
    let rel = i32::try_from(delta).ok()?;
    let b = rel.to_le_bytes();
    Some([0xe8, b[0], b[1], b[2], b[3]])
}

/// Emits a 33-byte Windows x64 ABI-safe trampoline that calls `original_fn`
/// (preserving its incoming arguments in `rcx`/`rdx`/`r8`/`r9`) and then calls
/// `after_cb()`.
///
/// Layout:
/// ```text
/// 48 83 ec 28             sub rsp, 0x28          ; shadow space + 16-byte alignment
/// 48 b8 <original_fn:u64> mov rax, original_fn
/// ff d0                   call rax
/// 48 b8 <after_cb:u64>    mov rax, after_cb
/// ff d0                   call rax
/// 48 83 c4 28             add rsp, 0x28
/// c3                      ret
/// ```
pub fn build_post_call_trampoline(original_fn: usize, after_cb: usize) -> [u8; 33] {
    let mut buf = [0u8; 33];
    buf[0..4].copy_from_slice(&[0x48, 0x83, 0xec, 0x28]);
    buf[4..6].copy_from_slice(&[0x48, 0xb8]);
    buf[6..14].copy_from_slice(&(original_fn as u64).to_le_bytes());
    buf[14..16].copy_from_slice(&[0xff, 0xd0]);
    buf[16..18].copy_from_slice(&[0x48, 0xb8]);
    buf[18..26].copy_from_slice(&(after_cb as u64).to_le_bytes());
    buf[26..28].copy_from_slice(&[0xff, 0xd0]);
    buf[28..32].copy_from_slice(&[0x48, 0x83, 0xc4, 0x28]);
    buf[32] = 0xc3;
    buf
}

/// Installs a post-call trampoline at `site` inside the mapped title image
/// `[base, base + size)`. Returns `Ok(true)` if installed, `Ok(false)` if the
/// site bytes did not match (safe no-op for unrecognized builds).
///
/// # Safety
/// `base..base + size` must be a mapped executable image that is not yet
/// executing `site.call_rva` concurrently on another thread.
#[cfg(windows)]
pub unsafe fn install_post_call_hook(
    base: usize,
    size: usize,
    site: CallHookSite,
    after_cb: extern "C" fn(),
) -> Result<bool, &'static str> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    if site.call_rva.saturating_add(5) > size || site.target_rva >= size {
        return Err("call hook RVA outside mapped image");
    }
    let at = base + site.call_rva;
    let orig_target = base + site.target_rva;

    // SAFETY: caller guarantees `[base, base + size)` is mapped and readable.
    let actual = unsafe { std::slice::from_raw_parts(at as *const u8, 5) };
    if actual != site.expected {
        return Ok(false);
    }

    let stub_addr = crate::console_insn::near(at)
        .ok_or("could not allocate near trampoline within +/-2 GiB")?;
    let call_bytes = encode_call_rel32(at, stub_addr)
        .ok_or("allocated trampoline out of call rel32 range")?;
    let tramp = build_post_call_trampoline(orig_target, after_cb as usize);

    // SAFETY: `stub_addr` is freshly allocated RWX memory from `console_insn::near`.
    unsafe {
        std::ptr::copy_nonoverlapping(tramp.as_ptr(), stub_addr as *mut u8, tramp.len());
        let mut old_stub = 0u32;
        let _ = VirtualProtect(
            stub_addr as *const _,
            tramp.len(),
            PAGE_EXECUTE_READ,
            &mut old_stub,
        );

        let mut old_site = 0u32;
        if VirtualProtect(at as *const _, 5, PAGE_EXECUTE_READWRITE, &mut old_site) == 0 {
            return Err("VirtualProtect(RWX) failed on call site");
        }
        std::ptr::copy_nonoverlapping(call_bytes.as_ptr(), at as *mut u8, 5);
        let mut _ignored = 0u32;
        let _ = VirtualProtect(at as *const _, 5, old_site, &mut _ignored);
        let proc = GetCurrentProcess();
        let _ = FlushInstructionCache(proc, stub_addr as *const _, tramp.len());
        let _ = FlushInstructionCache(proc, at as *const _, 5);
    }

    Ok(true)
}

/// Applies a byte-verified inline code patch at `base + rva` inside the mapped
/// title image `[base, base + size)`. Returns `Ok(true)` if applied, `Ok(false)`
/// if the existing bytes did not match `expected` (safe no-op for other builds).
///
/// # Safety
/// `base..base + size` must be a mapped executable image that is not yet
/// executing `base + rva` concurrently on another thread.
#[cfg(windows)]
pub unsafe fn apply_verified_patch(
    base: usize,
    size: usize,
    rva: usize,
    expected: &[u8],
    patch: &[u8],
) -> Result<bool, &'static str> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    if expected.is_empty() || expected.len() != patch.len() {
        return Err("patch length mismatch or empty patch");
    }
    if rva.saturating_add(patch.len()) > size {
        return Err("patch RVA outside mapped image");
    }
    let at = base + rva;

    // SAFETY: caller guarantees `[base, base + size)` is mapped and readable.
    let actual = unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) };
    if actual != expected {
        return Ok(false);
    }

    // SAFETY: `at..at + patch.len()` is inside the mapped image and validated above.
    unsafe {
        let mut old = 0u32;
        if VirtualProtect(
            at as *const _,
            patch.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            return Err("VirtualProtect(RWX) failed on patch site");
        }
        std::ptr::copy_nonoverlapping(patch.as_ptr(), at as *mut u8, patch.len());
        let mut _ignored = 0u32;
        let _ = VirtualProtect(at as *const _, patch.len(), old, &mut _ignored);
        let _ = FlushInstructionCache(GetCurrentProcess(), at as *const _, patch.len());
    }

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_call_rel32_matches_expected_delta() {
        let base = 0x1_4000_0000usize;
        let at = base + 0x029d_17ef;
        let to = base + 0x03de_1000;
        let bytes = encode_call_rel32(at, to).expect("within 2 GiB");
        assert_eq!(bytes, [0xe8, 0x0c, 0xf8, 0x40, 0x01]);
    }

    #[test]
    fn trampoline_encodes_both_targets_and_alignment() {
        let t = build_post_call_trampoline(0x1122_3344_5566_7788, 0x8877_6655_4433_2211);
        assert_eq!(&t[0..4], &[0x48, 0x83, 0xec, 0x28]);
        assert_eq!(&t[6..14], &0x1122_3344_5566_7788u64.to_le_bytes());
        assert_eq!(&t[18..26], &0x8877_6655_4433_2211u64.to_le_bytes());
        assert_eq!(&t[28..33], &[0x48, 0x83, 0xc4, 0x28, 0xc3]);
    }
}
