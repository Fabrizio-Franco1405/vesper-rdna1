<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/hero-light.svg">
  <img src="docs/media/hero-dark.svg" alt="Vesper: DirectX 12 Compatibility & Renderer-Porting Runtime for Windows x64">
</picture>

# Vesper

![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-10b981) ![Platform: Windows x64](https://img.shields.io/badge/platform-Windows%20x64-6366f1) ![Language: Rust 2024](https://img.shields.io/badge/language-Rust%202024-8b5cf6) ![D3D12: Agility 1.614.1 + ReBAR](https://img.shields.io/badge/D3D12-Agility%201.614.1%20%2B%20ReBAR-a855f7) ![RX 9070 XT: 30.0 med / 28.5 avg fps (1440p)](https://img.shields.io/badge/RX%209070%20XT-30.0%20med%20%2F%2028.5%20avg%20fps%20(1440p)-10b981) ![1440p p95: 51.0 ms](https://img.shields.io/badge/1440p%20p95-51.0%20ms-fb923c) ![RAM: 21.6 GB WS](https://img.shields.io/badge/working%20set-21.6%20GB-10b981)

**Vesper** is a high-performance Windows x64 compatibility and DirectX 12 renderer-porting layer for Xbox Series ("Scarlett") executables, built in Rust. Rather than relying strictly on brute-force shared-memory emulation every frame, Vesper patches console rendering paths toward native PC GPU execution while translating shaders offline ahead of time.

> [!IMPORTANT]
> **Bring Your Own Lawful Dump.** Vesper contains **no game files, no proprietary executables, no decrypted assets, no keys, and no download links**. Everything runs locally against binaries supplied by the user under strict static verification (`cargo test -p xtask`). Requests for game files, keys, dumps, or unauthorized downloads are closed immediately. See [Asset Policy](docs/asset-policy.md).

---

## Upstream Attribution & Lineage

Vesper is free software licensed under the **GNU General Public License v3.0 or later** ([`LICENSE`](LICENSE)):
- Built upon the open-source **[VIctory](https://github.com/Marvisak/VIctory)** compatibility runtime and its **AMD RDNA 4 / 32 GB RAM community fork** engineering (`VIctory-Belobug-AMD`).
- Architectural direction for in-place GPU memory and renderer porting is also informed by research in **[XCL](https://github.com/xcl-dev/xcl)**.

---

## Highlights & Engineering Wins

- **30.0 FPS Median at Native 1440p & 1080p (NO-FSR):** Combining GDKX memory-attribute semantics, Agility `1.614.1` ReBAR GPU Upload Heaps (`VESPER_REBAR_STAGING=1`), batched descriptor mirroring, and scoped enhanced barriers pushed native **1440p** from **`13.04` avg / `182.0 ms` p95** (Phase 6) to **`28.55` avg / `30.0` med / `51.0 ms` p95** (`-72%` tail latency, `0` crashes, `0` indirect drops).
- **GDKX Memory & Barrier Semantics (`VESPER_GPU_ONLY_COPYBACK=2`):** Propagates Xbox write-combined (`PAGE_WRITECOMBINE`) and coherency attributes from `xmem` into GPU shadow tracking so non-coherent GPU-only regions skip redundant host readback, cutting copyback overhead to `1.81 ms/frame` while scoping UAV/aliasing barriers cleanly.
- **D3D12 Agility SDK `1.614.1` Enhanced Barriers & ReBAR `GPU_UPLOAD` Heaps:** Exports `D3D12SDKVersion=614` (`D3D12Core.dll`), logs live `D3D12Core.dll` binding + `D3D12_FEATURE_D3D12_OPTIONS16` (`GPUUploadHeapSupported`), coalesces barriers, and uses `D3D12_HEAP_TYPE_GPU_UPLOAD` staging (`VESPER_REBAR_STAGING=1`) to cut 1440p submit prep from `23.3 ms` to `18.9 ms` (`+2.03 FPS` mean).
- **Descriptor Slot Metadata, Table Batching & Visual Fidelity (`VESPER_TABLE_BATCH=1`):** Fixed dynamic descriptor slot metadata and decoration-bake synchronization (eliminating character face corruption, skinning/hair desync, and `1.32M` missed descriptor writes down to `0.00/frame`), paired with per-thread dynamic slabs and in-place CBV caching.
- **Native MSVC Pipeline & 32 GB Host Friendly (`21.6 GB` WS / `26.7 GB` Priv @ 1440p):** Building natively on `x86_64-pc-windows-msvc` (`-C target-cpu=native`) cut `vesper-list` CPU time by **-61%**, while `VESPER_DEAD_SWEEP` reclaims `3.1 GB` of dead VRAM asynchronously and `VESPER_DSTORAGE_IO=direct` removes streaming copies on 32 GB hosts.
- **RDNA 4 Native Shader Pipeline & Optional DXR:** Translates shaders ahead of time into a disk cache (`VESPER_RDNA_WAVE32=2`, `native f16` on RDNA 4), GPU-detiles streamed textures (`VESPER_GPU_DETILE=1`), supports PC FidelityFX FSR 4.1.2 (`VESPER_FSR_4K`), and includes experimental RDNA 4 hardware BVH4 ray tracing (`VESPER_HW_BVH=1`).

---

## Subsystem Status

| Subsystem | Crates | Status | Scope |
|---|---|---|---|
| PE32+ Loader & Imports | `vesper-pe`, `vesper-loader` | Working | Maps x64 images, resolves `imports`, and redirects static `TLS` slots |
| Console HLE & Input | `vesper-hle` | Working | Implements `xgameruntime`, DirectStorage (`direct`), and `VESPER_KBM_PC` |
| D3D12 Translation & Barriers | `vesper-gpu` | Working | Agility `1.614.1` enhanced barriers, ReBAR staging, descriptor porting |
| Shader Pipeline & DXR | `vesper-shader`, `vesper-pipeline` | Working | SSA IR structurization and offline disk cache; HW BVH4 RT experimental |
| Formats & Asset Codecs | `vesper-formats` | Working | `BCPack` stream decoding, GPU texture `tiling` / detiling, audio codecs |
| Telemetry HUD & Control Menu | `vesper-gpu` (`host/panel`) | Working | `F3` Basic/Advanced frame-time HUD and `~` live-tuning overlay (`VESPER_PANEL`) |

---

## Benchmarks & Progression

All measurements below were captured on a **Windows 11 23H2** system (Developer Mode enabled for WDDM 3.1 `GPU_UPLOAD` heaps) running an **AMD Ryzen 7 5800X3D** (8C/16T, **32 GB DDR4**) and **AMD Radeon RX 9070 XT (16 GB VRAM, Smart Access Memory enabled)** across heavy opening and open-world gameplay sequences (ray tracing off unless noted):

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/perf-progression-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/perf-progression-light.svg">
  <img src="docs/media/perf-progression-dark.svg" alt="Vesper Performance Progression Chart">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/cpu-ram-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/cpu-ram-light.svg">
  <img src="docs/media/cpu-ram-dark.svg" alt="Vesper RAM and CPU Overhead Reduction Charts">
</picture>

| Configuration / Preset | Avg FPS | Med FPS | Max FPS | Tail FPS | Med / p95 ms | GPU Busy | Peak Priv RAM | VRAM (Local / Shared) |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| Stock Baseline (4K `diag`) | 4.44 | 4.60 | 11.5 | — | 218.5 / 1,456.1 | — | 36,193 MB | 13.6 / 14.0 GB |
| Phase 4 Tuned (1440p FSR Quality) | 9.62 | 9.00 | 15.3 | — | 111.2 / 201.0 | 39.3% | 28,234 MB | 10.4 / 7.9 GB |
| Phase 5 Agility 1.614 (1440p NO-FSR GNU) | 11.76 | 10.40 | 18.7 | 17.6–18.7 | 96.2 / 191.9 | 56.3% | 27,642 MB | 10.4 / 7.4 GB |
| Phase 6 Series X 1080p NO-FSR (`INPLACE_HOT`) | 14.85 | 15.20 | 22.8 | 22.2–22.8 | 66.1 / 174.6 | 70.25% | 26,753 MB | 10.4 / 8.0 GB |
| Phase 6 Series X 1440p NO-FSR (`INPLACE_HOT`) | 13.04 | 12.40 | 20.9 | 20.7–20.9 | 80.7 / 182.0 | 70.21% | 27,090 MB | 10.4 / 7.4 GB |
| Phase 6 Series S Native (`INPLACE_HOT`) | 18.72 | 19.60 | 22.9 | 20.4–21.3 | 50.9 / 78.6 | 77.89% | 24,659 MB | 10.4 / 7.5 GB |
| Phase 6 Series X 1080p FSR 4.1.2 Quality | 10.65 | 8.85 | 21.6 | 13.4–21.6 | 112.7 / 343.3 | 51.67% | 26,189 MB | 10.3 / 8.1 GB |
| Phase 6 720p Ceiling Probe (Fixed-GPU check) | 13.54 | 11.60 | 26.8 | 22.9–24.0 | 86.6 / 509.2 | 54.82% | 26,486 MB | 10.4 / 7.2 GB |
| **v0.5.0 GDKX Series X 1080p NO-FSR (`release`)** | **27.17** | **30.00** | **32.0** | **27.3–30.1** | **33.3 / 56.1** | **45.9%** | **26,187 MB** | **10.1 / 5.0 GB** |
| **v0.5.0 GDKX Series X 1440p NO-FSR Baseline (`release`)** | **26.52** | **30.00** | **30.7** | **26.5–28.4** | **33.4 / 53.8** | **47.3%** | **26,607 MB** | **10.0 / 5.6 GB** |
| **v0.5.0 GDKX + ReBAR Staging 1440p NO-FSR (`release`)** | **28.55** | **30.00** | **31.0** | **26.9–30.0** | **33.3 / 51.0** | **53.5%** | **26,707 MB** | **9.9 / 6.5 GB** |

### Where the Remaining Frame Time Goes

At **1440p Native (`VESPER_REBAR_STAGING=1`)**, Vesper now holds a locked **`30.0 FPS` (`33.3 ms`) median** across opening and mid-complexity open-world scenes (`3,300–5,100` draws/frame, `53.5%` GPU busy, `18.89 ms` submit prep, `5.92 ms` copy, `1.81 ms` copyback, `8.4 ms` max heap sync):
- **Heavy open-world bursts (`5,800–6,700+` draws/frame):** Frame times occasionally dip to **`19.6–27.1 FPS` (`37–51 ms`)** on the Ryzen 7 5800X3D due to per-draw CPU translation and barrier tracking in `list::thin` rather than GPU shading (`VESPER_GPU_TIMING=1` confirms substantial RX 9070 XT headroom).
- **ReBAR A/B findings (`D3D12_HEAP_TYPE_GPU_UPLOAD`):** Isolating all three ReBAR knobs on the same `release` build showed `VESPER_REBAR_STAGING=1` alone delivers the full win (**`26.52 -> 28.55` avg FPS**, `p95` `53.8 -> 51.0 ms`, max spike `69.2 -> 56.6 ms`), whereas enabling `VESPER_REBAR_WINDOW_MB=1024` (`25.38` avg / `184.1 ms` max) or `VESPER_REBAR_UPLOAD=1` (`27.36` avg / `84.4 ms` max) regressed worst-case submit spikes and stays off by default.
- With DXGI borderless tearing active (`VESPER_BORDERLESS=1` + `ALLOW_TEARING`), enabling **AMD AFMF 2** (or Lossless Scaling 2x) on **1440p Native** smoothly doubles the `28.5–30.0 FPS` base to **`57–60 FPS`** without spatial upscaling shimmer.

---

## Build & Quick Start

### Prerequisites
- **Windows 10/11 x64**, AVX2 CPU, DirectX 12 GPU (Shader Model 6.6 + Mesh Shaders; 16 GB+ VRAM and 32 GB+ RAM recommended).
- **Rust MSVC toolchain** (`1.98.1-x86_64-pc-windows-msvc` + Visual Studio C++ Build Tools).
- **DirectX 12 Agility SDK `1.614.1`** (`D3D12Core.dll` placed under `target\release\D3D12\` next to `vesper.exe` for native Enhanced Barriers and `D3D12_HEAP_TYPE_GPU_UPLOAD` ReBAR staging).
- **Windows Developer Mode (Windows 11 23H2 / WDDM 3.1):** Required on OS builds `< 26080` to unlock `D3D12_HEAP_TYPE_GPU_UPLOAD` (`GPUUploadHeapSupported=true`) with Smart Access Memory / ReBAR; enabled automatically on Windows 11 24H2+.
- Your own legally obtained Xbox Series title files configured **outside** this repository.

### Build Native MSVC Binary

```powershell
$env:RUSTFLAGS = "-C target-cpu=native"
cargo +1.98.1-x86_64-pc-windows-msvc build --release --locked --bin vesper
```

Copy `vesper.example.toml` to `vesper.toml` (git-ignored) and set paths outside the repo:

```powershell
copy vesper.example.toml vesper.toml
# Or use the interactive multi-preset Windows launcher:
scripts\launch.cmd "D:\path\to\your\title.exe"
```

---

## Configuration Switches

| Switch | Default / Value | Purpose |
|---|---|---|
| `VESPER_REBAR_STAGING` / `VESPER_REBAR_WINDOW_MB` / `VESPER_REBAR_UPLOAD` | `1` / `0` / `0` in launcher | Agility `1.614.1` `D3D12_HEAP_TYPE_GPU_UPLOAD` ReBAR staging (`+2.0 FPS` avg, `-2.8 ms` p95 at 1440p) |
| `VESPER_GPU_ONLY_COPYBACK` / `VESPER_DEAD_SWEEP` | `2` / `1` in launcher | Skip redundant copyback on GDKX write-combined GPU-only buffers (`-83%`) and asynchronously sweep dead VRAM |
| `VESPER_INPLACE_HOT` / `VESPER_INPLACE_HOT_MB` | `1` / `512` | Keep hot title graphics memory regions in place (avoids host bounce copies & cuts `p95` spikes) |
| `VESPER_PORT_CONSTANTS` / `VESPER_PORT_CBV` | `1` / `1` | Let shaders read console constant heaps directly as raw buffers (`0` constant fills) |
| `VESPER_PORT_DESCRIPTORS` / `VESPER_PORT_GUARD` / `VESPER_PORT_JOURNAL` | `1` / `1` / `1` | Patched descriptor slot tracking, block-level write guards, and partitioned submission journals |
| `VESPER_TABLE_BATCH` / `VESPER_THIN_BAKE` | `1` / `1` in launcher | Batch descriptor table updates and pre-bake thin command-list state for lower submit CPU time |
| `VESPER_WAIT_RESIDENT` / `VESPER_GPU_DETILE` | `textures` / `1` | Wait for streamed textures before use (**required** for clean faces) and detile textures on GPU |
| `VESPER_PARALLEL_LISTS` / `VESPER_LIST_THREADS` / `VESPER_LANE_CORE` | `1` / `8` / `0` | Parallel command-list translation worker pool (`VESPER_LANE_CORE=0` avoids 8-core SMT pinning stalls) |
| `VESPER_COALESCE_BARRIERS` / `VESPER_SMART_BARRIERS` / `VESPER_MERGE_LISTS` | `1` / `1` / `96` | Coalesce adjacent D3D12 barriers, summarize enhanced barrier hazards, and merge small command lists |
| `VESPER_DSTORAGE_IO` / `VESPER_SUBMIT_FRAMES` | `direct` / `2` | Direct-to-guest DirectStorage I/O and 2-frame-in-flight pacing |
| `VESPER_RESIDENCY` / `VESPER_PRESSURE_PHYSICAL` / `VESPER_PRESSURE_FREE_MB` | `1` / `1` / `2048` in launcher | Host RAM residency admission, physical-memory pressure floor, and idle upload trimming |
| `VESPER_TEXTURE_STAGE_MS` / `VESPER_TEXTURE_STAGE_MB` / `VESPER_TEXTURE_CATCHUP` | `4` / `48` / `1` in launcher | Anti-stutter per-frame texture staging budget and smooth catchup |
| `VESPER_WINDOW_BUDGET_MB` / `VESPER_DEFER_FREE_FRAMES` | `1024` / `2` in launcher | Loose title-window copy byte budget and fast deferred resource/list cleanup |
| `VESPER_OUTPUT` / `VESPER_BORDERLESS` / `VESPER_TEARING` | `2560x1440` / `1` / `1` | Override Series X render/output size (`unset` on Series S); borderless window with `ALLOW_TEARING` |
| `VESPER_RDNA_WAVE32` / `VESPER_AMBIENT_AIR` | `2` / `0.10` in launcher | RDNA 4 wave32 shader heuristic and calibrated interior/exterior ambient haze |
| `VESPER_FSR_4K` / `VESPER_PC_FSR` | `quality` / `1` | Optional FidelityFX SDK 2.4 (`amd_fidelityfx_upscaler_dx12.dll`) upscaling |
| `VESPER_HW_BVH` / `VESPER_BVH_BUILDER` | `0` / `0` | Experimental DXR / RDNA 4 hardware BVH4 indirect lighting |
| `VESPER_PANEL` | `0` (`1` in launcher) | Interactive telemetry HUD (`F3`: Basic / Advanced / Off) and `~` live Control Center menu |
| `VESPER_KBM_PC` | `0` (`1` in launcher) | Optional PC keyboard & mouse mapping (`F2` mouse look lock, `VESPER_MOUSE_SENS`, `VESPER_MOUSE_INVERT_Y`) |

See [`docs/architecture.md`](docs/architecture.md) and [`docs/fork-ray-tracing.md`](docs/fork-ray-tracing.md) for deep architectural notes.

---

## Contributing & Claimable Roadmap (`VSP-01` – `VSP-16`)

Both human engineers and AI-assisted contributors are welcome — **with strict claim discipline and peer verification built into the repository**:

- **AI Agents Auto-Governed:** [`AGENTS.md`](AGENTS.md), [`CLAUDE.md`](CLAUDE.md), [`.cursor/rules/vesper.mdc`](.cursor/rules/vesper.mdc), and [`.github/copilot-instructions.md`](.github/copilot-instructions.md) automatically enforce claim checks, file scope locks, safety barriers, and clean-room rules.
- **Claim First:** Pick an **Open** task (`VSP-01` – `VSP-16`) from **[`ROADMAP.md`](ROADMAP.md)** and open a **`Task Claim` issue** before coding.
- **3-Independent-Review Gate:** Every PR must pass CI, automated `pr-intake`, and earn **3 independent `APPROVED` peer reviews** (using the audit rubric in **[`CONTRIBUTING.md`](CONTRIBUTING.md)**) before maintainer review.
