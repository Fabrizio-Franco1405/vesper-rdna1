# Vesper Roadmap & Claimable Tasks

> **Goal:** Move from our current **`v0.9.1`** baseline (**`19.03 FPS` avg / `6.57 FPS` 1% low** across the 7-scene native 1440p HW RT suite; **`20.08 FPS` p50 / `87.5 ms` p95 / `2.57%` >100 ms** in open-world driving on RX 9070 XT 16 GB + Ryzen 7 5800X3D) to a stable **native `30.0 FPS` (`33.3 ms`)** on **Xbox Series X (`2560x1440`, `VESPER_RENDER_SCALE=1.0`, HW RT)** with visually lossless output.
>
> **Scope Policy:**
> - **AMD Radeon port first:** Current development and testing target AMD Radeon RX 6000, RX 7000, and RX 9000 series GPUs (RDNA 2+, 16 GB+ VRAM, 32 GB+ RAM).
> - **Native performance only:** No upscaling (FSR / DLSS / XeSS) or frame-generation tuning PRs are accepted until native 1440p 30 FPS is reached.
> - **No low-end builds right now:** Low-spec systems, 8-12 GB VRAM cards, RDNA 1 (RX 5000), and Series S / low-RAM configs are not supported at this stage.

---

## How Contributors Can Help Today

1. **Submit AMD Radeon Native 1440p Telemetry (#1 Priority):** Download `v0.9.1` or build `main`, finish **Step 2: Build Cache** in **`VesperLauncher.exe`**, run **Benchmark** (7-scene native 1440p HW RT) or **Play** (**1440p Native · HW RT**), and open a [Telemetry & Benchmark Report](.github/ISSUE_TEMPLATE/telemetry_report.yml) with `summary.txt` and `vesper_report_<run>.zip`.
2. **Test on AMD Radeon GPUs:** [#14](https://github.com/monte-alt/vesper/issues/14) tracks Series X native 1440p driving runs on Radeon RX 6000, 7000, and 9000 series cards. Include the build, driver version, and resolved preset. No task claim is needed for hardware test runs.
3. **Independent Peer Review:** Audit open PRs against the [6-Point Peer Review Rubric](CONTRIBUTING.md#3-the-3-independent-peer-review-gate). **3 independent `APPROVED` reviews** are required before maintainer review (`@monte-alt`).

### Claiming Rules
- **Claim first:** Open a `Task Claim` issue naming `VSP-XX` before writing code.
- **One active claim per contributor** at a time; claims release automatically after **72 hours** without a linked draft PR or measurable progress update.
- **Strict file-scope lock:** Modify only the files listed under your task's scope.

---

## Maintainer Active Queue (Do Not Claim)

> [!WARNING]
> **Hands-Off Files:** Active Phase 2B / Phase 3 work by `@monte-alt` is underway in the files below. Do not claim tasks or open PRs touching these files right now; overlapping PRs will be closed to avoid merge conflicts.

| Area | Active Files (Locked to Maintainer Queue) | Current Focus |
|---|---|---|
| Copy-Skip Hardening (Phase 2B/3) | `crates/vesper-gpu/src/shadow.rs`, `crates/vesper-gpu/src/host.rs`, `crates/vesper-gpu/src/watch.rs` | Removing redundant host/GPU shadow copies and refining watch invalidation safely |
| `list::thin` CPU Submit Path | `crates/vesper-gpu/src/list/thin.rs` | Cutting per-draw CPU translation and command-list submit overhead toward `33.3 ms` |

---

## Community Tasks

| Task | Where help is useful |
|---|---|
| **VSP-21 · AMD Radeon testing** ([#14](https://github.com/monte-alt/vesper/issues/14)) | Collect a warmed Series X native 1440p HW RT baseline on an AMD Radeon RX 6000/7000/9000 GPU (16 GB+ VRAM). Compare one setting at a time on the same route. Record p50, p99, frames over 100 ms, and any visual errors. |
| **VSP-03 · Split lazy memory sections** ([claim #4](https://github.com/monte-alt/vesper/issues/4), [PR #17](https://github.com/monte-alt/vesper/pull/17)) | Claimed. Independent testers can replay the same drive on current `main` with the patch applied, using the same binary for both settings. Reverse the order of the 0 and 64 MiB runs. Scope is `crates/vesper-hle/src/modules/xmem.rs`. |
| **VSP-17 · Convolution audio** ([claim #21](https://github.com/monte-alt/vesper/issues/21), [PR #23](https://github.com/monte-alt/vesper/pull/23)) | Claimed. Verify a previously silent caller on the same scene before and after the patch. Scope is `crates/vesper-hle/src/modules/dsp.rs`. |
| **VSP-19 · Descriptor memory growth** ([claim #24](https://github.com/monte-alt/vesper/issues/24), [PR #25](https://github.com/monte-alt/vesper/pull/25)) | Claimed. Check that long-lived descriptors still resolve after idle eviction and slot reuse. Compare table growth on drives of equal duration. Scope is `crates/vesper-gpu/src/descriptor.rs`. |

### Deferred / Out of Scope Right Now

- **VSP-18 · Streaming-pool discard.** Revisit after #17 if a trace still shows these pages consuming the working set. Verify their contents can be discarded safely across later remaps.
- **VSP-20 · Warmup diagnostics.** Revisit if a warmed profile on `v0.9.1` reproducibly misses its cache. Black-screen reports belong in #2.
- **VSP-22 · Frame pacer.** Revisit once a repeatable drive sustains the 33.3 ms budget and still shows alternating 33/66 ms frames.
- **VSP-23 · Low-end / Series S tuning.** Out of scope right now. Low-end builds and Series S tuning are not supported while native Series X 1440p 30 FPS on AMD Radeon is the priority.

---

## Earlier Roadmap Items (`VSP-01` - `VSP-16`)

- **Landed on `main` (`v0.5.0` -> `v0.9.1`):** Enhanced barrier summarization & coalescing, `SEND_OWN` pre-warmed `128 MiB` slab (`04e1a70`), `xmem` contiguous page coalescing (`52bda3b`), O(log N) port alias map & zero-alloc `memory_ready` (`94799de`), release DRED `light`/faults (`45635f9`), BVH/VRAM deadlock fixes & O(1) `CleanCache` (`710a73f`), isolated AMD shader disk cache (`5aea462`), memory-pressure idle snapshot & dirty-mip / sparse shadow fixes (`v0.9.1`), and the `F3`/`~` HUD & control menu (`VSP-15` Done).
- **Moved to Maintainer Active Queue:** Copy-skip hardening (`shadow.rs`, `host.rs`, `watch.rs`) and `list::thin` CPU submit path (`list/thin.rs`).
- **Deferred:** Spatial upscaling (`VESPER_FSR_4K`) and frame generation are deferred until native 1440p 30 FPS is achieved; `VSP-03` was narrowed to `xmem.rs` section splitting (`#4`).
