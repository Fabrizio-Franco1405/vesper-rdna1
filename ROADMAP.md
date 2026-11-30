# Vesper Master To-Do List & Claimable Roadmap

> **Goal:** Advance from our current **`Phase 1C (45635f9)`** baseline (**`20.69 FPS` / `48.3 ms` p50, `131.3 ms` p95, `0` driving `>=150 ms` collapse windows** on RX 9070 XT + Ryzen 7 5800X3D) to a stable **native `30.0 FPS` (`33.3 ms`)** on **Xbox Series X (`2560x1440`, `VESPER_RENDER_SCALE=1.0`, HW RT)** with visually lossless output.
>
> **Scope Policy:** No upscaling (FSR / DLSS / XeSS) or frame-generation (AFMF 2 / Lossless Scaling) tuning PRs are accepted until native 1440p 30 FPS is reached. **Xbox Series X is the primary development focus**; Series S profiles are best-effort.

---

## How Contributors Can Help Today

1. **Submit Driving Telemetry & Benchmarks (#1 Priority):** Download the latest release or build `main`, pre-warm shaders & pipelines in **`VesperLauncher.exe`** (**Warm Cache** tab), run **Benchmark** (7-scene suite) or **Play** (**1440p Native · HW RT**), and open a **[Telemetry & Benchmark Report](.github/ISSUE_TEMPLATE/telemetry_report.yml)** with `summary.txt` + `vesper_report_<run>.zip`.
2. **Claim an Open Task (`VSP-17` – `VSP-23`):** Open a **[Task Claim](.github/ISSUE_TEMPLATE/claim_task.yml)** issue before coding, stay strictly inside its `Primary Files (Scope Lock)`, and avoid the **Maintainer Active Queue** below.
3. **Independent Peer Review:** Audit open PRs against our [6-Point Peer Review Rubric](CONTRIBUTING.md#3-the-3-independent-peer-review-gate). **3 independent `APPROVED` reviews** are required before maintainer review (`@monte-alt`).

### Claiming Rules (Prevents Merge Conflicts)
- **Claim first:** Open a `Task Claim` issue naming `VSP-XX` before writing code.
- **One active claim per contributor** at a time; claims release automatically after **72 hours** without a linked draft PR or measurable progress update.
- **Strict file-scope lock:** Modify only the files listed under your task's `Primary Files (Scope Lock)` column.

---

## Maintainer Active Queue (Internal Next Pass — Do Not Claim)

> [!WARNING]
> **Hands-Off Files:** Active Phase 2B / Phase 3 engineering by `@monte-alt` is currently underway in the files below. **Do NOT claim tasks or open PRs touching these files** right now — overlapping PRs will be closed to prevent merge conflicts.

| Area | Active Files (Locked to Maintainer Queue) | Current Focus |
|---|---|---|
| Copy-Skip Hardening (Phase 2B/3) | `crates/vesper-gpu/src/shadow.rs`, `crates/vesper-gpu/src/host.rs`, `crates/vesper-gpu/src/watch.rs` | Eliminating redundant host/GPU shadow copies and refining watch invalidation safely |
| `list::thin` CPU Submit Path | `crates/vesper-gpu/src/list/thin.rs` | Cutting per-draw CPU translation & command-list submit overhead toward `33.3 ms` |

---

## Curated Claimable Tasks (`VSP-03`, `VSP-17` – `VSP-23`)

Only high-value, non-conflicting work worth doing right now is open for community claims:

| ID | Priority | Track | Task | Primary Files (Scope Lock) | Acceptance Criteria | Status |
|---|---|---|---|---|---|---|
| **`VSP-03`** | **P0** | Memory (`xmem`) | **Split large lazy title-memory sections** | `crates/vesper-hle/src/modules/xmem.rs` | Split oversized lazy title-memory sections cleanly so commit/mapping granularity improves without breaking section-view coherency or `xmem` tests. | **Claimed (`#4`)** |
| **`VSP-17`** | **P1** | Audio DSP | **Audio DSP host-side convolution for phone/TV/underwater voices** | `crates/vesper-hle/src/modules/dsp.rs` | Implement clean host-side convolution/filtering for console DSP voice paths (phone, TV, underwater) with unit test coverage and zero audio-thread stalls. | **Open** |
| **`VSP-18`** | **P1** | Memory (`xmem`) *(after `#4`)* | **Discard dead streaming-pool pages (`MEM_RESET` + `VirtualUnlock` in 4 MiB chunks) from lasting section views** | `crates/vesper-hle/src/modules/xmem.rs` | Sequenced after `#4`: safely reclaim dead streaming-pool pages from lasting section views in `4 MiB` chunks via `MEM_RESET` + `VirtualUnlock` without read/write faults or pop-in. | **Open *(after `#4`)*** |
| **`VSP-19`** | **P1** | GPU Descriptors | **Placed-view table (`Views`) idle eviction & shape cap to bound memory growth** | `crates/vesper-gpu/src/descriptor.rs` | Evict idle entries and enforce a shape cap on the placed-view `Views` table to bound long-session memory growth without invalidating active descriptors. | **Open** |
| **`VSP-20`** | **P1** | Shaders / UX | **Shader/pipeline cache-key mismatch diagnostics & warmup UX** | `apps/vesper/src/translate.rs`, `apps/vesper/src/warm.rs` | Surface clear diagnostics when cached shader/pipeline keys miss at runtime vs. `warm` / `translate`, and tighten `[5]` warmup progress/error reporting. | **Open** |
| **`VSP-21`** | **P2** | Multi-Vendor Presets | **Calibrated `VESPER_PRESET` hardware profiles for NVIDIA RTX, AMD RDNA 2–3, and Intel Arc** | `crates/vesper-gpu/src/host/config.rs` | Add probed `VESPER_PRESET` profiles for NVIDIA RTX, AMD RDNA 2–3, and Intel Arc backed by real driving telemetry (`telemetry/runs/<run>/summary.txt`) and unit tests. | **Open** |
| **`VSP-22`** | **P2** | Frame Pacing | **Non-quantizing 30 FPS frame pacer to prevent 33/66 ms tick oscillation** | `crates/vesper-gpu/src/dxgi.rs` | Replace quantized wait behavior with smooth 30 FPS (`33.3 ms`) pacing that avoids `33 ms` / `66 ms` cadence oscillation while keeping `ALLOW_TEARING` / swapchain safety intact. | **Open** |
| **`VSP-23`** | **P3** | Series S (Best-Effort) | **Series S best-effort stability & budget tuning** | `crates/vesper-gpu/src/console.rs`, `scripts/launch.cmd` | Improve Series S (`[3]` / `[4]`) memory budget stability and defaults without altering Series X (`[1]` / `[2]`) behavior. | **Open** |

---

## Status of Earlier Roadmap Items (`VSP-01` – `VSP-16`)

- **Landed on `main` (`v0.5.0` → `Phase 1C · 45635f9`):** Enhanced barrier summarization & coalescing, `SEND_OWN` pre-warmed `128 MiB` slab + `CREATE_NOT_ZEROED` upload buffers (`04e1a70`), `xmem` contiguous page coalescing (`52bda3b`), O(log N) port alias map & zero-alloc `memory_ready` (`94799de`), release DRED `light`/faults (`45635f9`), and the `F3`/`~` HUD & control menu (`VSP-15` **Done**).
- **Moved to Maintainer Active Queue:** Copy-skip hardening (`shadow.rs`, `host.rs`, `watch.rs`) and `list::thin` CPU submit path (`list/thin.rs`).
- **Deferred / Narrowed:** Spatial upscaling (`VESPER_FSR_4K`) and frame generation are deferred until native 1440p 30 FPS is achieved; `VSP-03` was narrowed to `xmem.rs` section splitting (`#4`).
