<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.svg?v=2">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/hero-light.svg?v=2">
  <img src="docs/media/hero-dark.svg?v=2" alt="Vesper: DirectX 12 Compatibility & Renderer-Porting Runtime for Windows x64">
</picture>

# Vesper

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-525a66?style=flat-square&labelColor=111318)](LICENSE)
[![Target: Native Series X 1440p 30 FPS](https://img.shields.io/badge/Target-Native%20Series%20X%201440p%2030%20FPS-525a66?style=flat-square&labelColor=111318)](#focus--scope)
[![Main: Phase 1C (45635f9)](https://img.shields.io/badge/Main-Phase%201C%20(45635f9)-525a66?style=flat-square&labelColor=111318)](#verified-performance-progression)
[![p50: 20.69 FPS · p95: 131.3 ms](https://img.shields.io/badge/p50-20.69%20FPS%20%C2%B7%20p95%20131.3%20ms-525a66?style=flat-square&labelColor=111318)](#verified-performance-progression)
[![Telemetry: Preferred](https://img.shields.io/badge/Telemetry-Preferred-525a66?style=flat-square&labelColor=111318)](#telemetry-quick-start)

**Vesper** is a clean-room Windows x64 compatibility and DirectX 12 renderer-porting runtime for Xbox Series ("Scarlett") executables, written in Rust. Rather than relying solely on host-emulated shared-memory copies every frame, Vesper ports console memory, descriptor, and command-list paths toward native PC D3D12 execution while translating shaders ahead of time.

> [!IMPORTANT]
> **Bring Your Own Lawful Dump.** Vesper contains **no game files, no proprietary executables, no decrypted assets, no keys, and no download links**. Everything runs locally against binaries supplied by the user under strict static verification (`cargo test -p xtask`). Requests for game files, keys, dumps, or unauthorized downloads are closed immediately. See [Asset Policy](docs/asset-policy.md).

---

## Focus & Scope

- **Primary Target:** Stable **30 FPS native Xbox Series X (`2560x1440`, `VESPER_RENDER_SCALE=1.0`, HW RT)** with visually lossless console-parity output.
- **Zero Upscaling or Frame Generation Until Native 30 FPS:** We are **not** tuning or accepting upscaling (FSR / DLSS / XeSS) or frame-generation (AFMF 2 / Lossless Scaling) changes until native 1440p 30 FPS is locked on `main`.
- **Xbox Series S:** Best-effort `1440p` and `1080p` launcher profiles are included for lower-memory testing, while **active development focus is Xbox Series X**.

---

## Telemetry Quick Start

Real driving telemetry across diverse CPUs, GPUs, drivers, and RAM sizes is the **#1 most valuable contribution** testers and contributors can provide right now:

1. **Pull `main`, build release, and run `scripts\launch.cmd`:** Telemetry is **ON by default (preferred)** so every test run captures frame CSVs, sanitized switches, and DRED/log summaries automatically. To disable telemetry for plain play, press `T` in `scripts\launch.cmd` or pass `--no-telemetry`.
2. **Warm up once, then drive `[1]`:** On a fresh build or after driver updates, press **`[5]`** to warm shaders and pipelines under the exact launch environment (prevents black screens and compile stalls). Then launch **`[1]` Series X — 1440p Native** and drive or play for **5–10 minutes**.
3. **Upload your report:** Paste `telemetry\runs\<run>\summary.txt` and attach `telemetry\vesper_report_<run>.zip` to the **pinned Telemetry Thread** in [Issues](https://github.com/monte-alt/vesper/issues), or submit a **[Telemetry Report](.github/ISSUE_TEMPLATE/telemetry_report.yml)** issue.

---

## Verified Performance Progression

All runs below were captured during active open-world driving on **Windows 11**, **AMD Ryzen 7 5800X3D** (8C/16T), **32 GB DDR4**, and **AMD Radeon RX 9070 XT (16 GB VRAM, SAM/ReBAR ON)** using **DirectX 12 Agility SDK `1.614.1`** at **Series X `2560x1440` Native (`VESPER_RENDER_SCALE=1.0`, HW RT)**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/perf-progression-dark.svg?v=2">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/perf-progression-light.svg?v=2">
  <img src="docs/media/perf-progression-dark.svg?v=2" alt="Vesper Performance Progression Chart (Phase 0 to Phase 1C)">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/cpu-ram-dark.svg?v=2">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/cpu-ram-light.svg?v=2">
  <img src="docs/media/cpu-ram-dark.svg?v=2" alt="Vesper Tail Latency, Collapse Windows, and Kernel Overhead Reduction">
</picture>

| Milestone (`commit`) | p50 FPS (ms) | p95 ms | p99 ms (1% Low) | Frames >100 ms | Max >100 ms Streak | GPU Busy (Fast / Slow) | Driving `>=150 ms` Windows / Notes |
|---|---:|---:|---:|---:|---:|---:|---|
| Phase 0 (`8daed29`) | 18.27 (54.7 ms) | 216.4 | 436.1 (2.29 FPS) | 23.52% | 12.26 s | 97% / 23% | 25 slow windows (`no_room=1`, `nobody=1`) |
| Phase 1A (`04e1a70`) | 18.26 (54.8 ms) | 176.4 (`-18.5%`) | 313.6 (3.19 FPS) | 20.94% | 6.73 s | — | `SEND_OWN` pre-warmed `128 MiB` slab cut upload hitches `862.9 ms -> 2.1 ms` |
| Phase 1B (`52bda3b`) | 16.71 (59.8 ms) | 154.2 (`-28.7%`) | 233.9 (4.28 FPS, `+86.9%`) | 20.17% | 3.12 s | — | 3 slow windows; `xmem` coalescing cut kernel `WrPushLock` `35.9% -> 4.1%` |
| **Phase 1C (`45635f9` · `main`)** | **20.69 (48.3 ms)** | **131.3 (`-39.3%`)** | **221.4 (4.52 FPS, `+97.4%`)** | **11.29% (`-52.0%`)** | **1.27 s (`-89.7%`)** | **94% / 4%** | **0 collapse windows**, `no_room=0`, `nobody=0` |

### What Changed in Phases 1A–1C

- **Phase 1A (`04e1a70`) — Pre-Warmed Upload Slab & Unzeroed Buffers:** `SEND_OWN` (`VESPER_SEND_OWN`, `VESPER_SEND_OWN_SLAB_MB`) with a pre-warmed `128 MiB` slab and `CREATE_NOT_ZEROED` upload buffers eliminated `862.9 ms -> 2.1 ms` upload allocation stalls.
- **Phase 1B (`52bda3b`) — Contiguous Page Coalescing in `xmem`:** Coalesced contiguous page runs and skipped unchanged pages under `VESPER_MAP_THREADS=1`, dropping Windows kernel `WrPushLock` contention from `35.9%` to `4.1%`.
- **Phase 1C (`94799de`, `45635f9`) — O(log N) Port Alias Map & Zero-Alloc Residency:** Added an O(log N) port alias map, committed `shown_bytes` fast path, zero-alloc `memory_ready`, `9 ms` texture catchup, zeroed `upload_buffer` restore, `views_gone` sync on free, and release-mode DRED `light`/fault capture — cutting driving `>=150 ms` collapse windows to **zero**.

---

## Setup & Exact Launch Profiles

### 1. Prerequisites & Build

1. **System Requirements:** Windows 10/11 x64, AVX2 CPU, DirectX 12 GPU (Shader Model 6.6 + Mesh Shaders; 16 GB+ VRAM and 32 GB+ RAM recommended). Enable **Windows Developer Mode** on Win11 23H2 (automatic on 24H2+) to unlock WDDM 3.1 `D3D12_HEAP_TYPE_GPU_UPLOAD` ReBAR staging.
2. **Rust Toolchain:** Install `rustup` with toolchain **`1.98.1-x86_64-pc-windows-msvc`** (pinned in [`rust-toolchain.toml`](rust-toolchain.toml)) and Visual Studio C++ Build Tools.
3. **DirectX 12 Agility SDK `1.614.1`:** Place `D3D12Core.dll` and `d3d12SDKLayers.dll` from Agility SDK `1.614.1` under `target\release\D3D12\` next to `vesper.exe`.
4. **Configure Paths (Outside Repo):**
   ```powershell
   copy vesper.example.toml vesper.toml
   ```
   Edit `vesper.toml` (git-ignored) to point `game_dir` at your own lawful dump outside this repository.
5. **Build Release Binary:**
   ```powershell
   cargo build --release --locked
   ```
   *(Optional native CPU tuning for your machine: `$env:RUSTFLAGS = "-C target-cpu=native"; cargo build --release --locked --bin vesper`.)*
6. **Warm Up & Launch:**
   ```powershell
   scripts\launch.cmd "D:\path\to\your\title.exe"
   ```
   Run **`[5]`** once to pre-compile shaders & pipelines, then select **`[1]`** (**Series X — 1440p Native**).
   - **Hotkeys:** `~` Vesper Control Menu · `F3` Cycle HUD (`Basic` / `Advanced` / `Off`) · `F2` Toggle Mouse Look.

### 2. Launcher Profile Matrix (`scripts\launch.cmd`)

| Key | Profile | Target & Scale | Ray Tracing | Scope & Notes |
|---|---|---|---|---|
| **`[1]`** | **Series X — 1440p Native** | `2560x1440`, `VESPER_RENDER_SCALE=1.0` | **HW RT** (`VESPER_HW_BVH=1`, `VESPER_BVH_BUILDER=1`) | **Primary Focus** · Active native 30 FPS optimization target |
| **`[2]`** | **Series X — 1080p Native** | `1920x1080`, `VESPER_RENDER_SCALE=1.0` | **HW RT** (`VESPER_HW_BVH=1`, `VESPER_BVH_BUILDER=1`) | Lower pixel load comparison on Series X path |
| **`[3]`** | **Series S — 1440p Native** | `2560x1440`, `VESPER_RENDER_SCALE=1.0` | **Non-RT** (`VESPER_HW_BVH=0`, `VESPER_BVH_BUILDER=0`) | **Best-Effort** · Series X is primary development focus |
| **`[4]`** | **Series S — 1080p Native** | `1920x1080`, `VESPER_RENDER_SCALE=1.0` | **Non-RT** (`VESPER_HW_BVH=0`, `VESPER_BVH_BUILDER=0`) | **Best-Effort** · Series X is primary development focus |
| **`[5]`** | **Warmup Shaders & Pipelines** | Matches launcher env | — | Run once after build or GPU/driver change before `[1]` |
| **`T`** | **Telemetry Toggle** | Default **ON** (preferred) | — | Toggles telemetry off (`--no-telemetry`) for plain play |

<details>
<summary>Exact verified <code>VESPER_*</code> runtime configuration used by the launcher profiles (1:1 replication)</summary>

All switches below are set by `scripts\launch.cmd` and verified against Rust sources via `cargo test -p xtask`:

- **Hardware Preset & Output:** `VESPER_PRESET=auto`, `VESPER_RENDER_SCALE=1.0`, `VESPER_OUTPUT=2560x1440` (`[1]`/`[3]`) or `1920x1080` (`[2]`/`[4]`), `VESPER_BORDERLESS=1`, `VESPER_PANEL=1`, `VESPER_KBM_PC=1`, `VESPER_METER_OCCLUDED=1`
- **Ray Tracing (`[1]`–`[2]` Series X vs `[3]`–`[4]` Series S):**
  - Series X HW RT: `VESPER_HW_BVH=1`, `VESPER_BVH_BUILDER=1`, `VESPER_BVH_NO_HIT=0`, `VESPER_BVH_INPUT_SKIP=0` (`VESPER_MEMORY_CARD_MB=1792`, `VESPER_CARD_WINDOWS_MB=1536`, `VESPER_WINDOW_BUDGET_MB=1024`)
  - Series S Non-RT: `VESPER_HW_BVH=0`, `VESPER_BVH_BUILDER=0`, `VESPER_BVH_NO_HIT=1`, `VESPER_AMBIENT=0.8`, `VESPER_AMBIENT_AIR=0.10`, `VESPER_AMBIENT_REFLECT=1.0`, `VESPER_AMBIENT_FLOOR=0.01` (`VESPER_MEMORY_CARD_MB=1280`, `VESPER_CARD_WINDOWS_MB=1024`, `VESPER_WINDOW_BUDGET_MB=768`)
- **Command Lists, Barriers & Indirects:** `VESPER_MESH_LAUNCH=1`, `VESPER_ENHANCED_CLAMP=1`, `VESPER_COALESCE_BARRIERS=1`, `VESPER_DISPATCH_RUNS=1`, `VESPER_INDIRECT_MERGE=0`, `VESPER_INDIRECT_BATCH=2`, `VESPER_INDIRECT_WINDOW=1`, `VESPER_PARALLEL_LISTS=1`, `VESPER_THIN_BAKE=1`, `VESPER_TABLE_BATCH=1`, `VESPER_LIST_THREADS=8`, `VESPER_LANE_CORE=0`, `VESPER_MERGE_LISTS=192`, `VESPER_LIST_POOL_MAX=384`, `VESPER_SUBMIT_FRAMES=2`, `VESPER_JOIN_PARTS=16`, `VESPER_DSTORAGE_IO=direct`
- **Memory, ReBAR & Renderer Porting:** `VESPER_REBAR_STAGING=1`, `VESPER_REBAR_WINDOW_MB=0`, `VESPER_REBAR_UPLOAD=0`, `VESPER_INPLACE=0`, `VESPER_PORT_EXPAND=1`, `VESPER_INPLACE_HOT=1`, `VESPER_INPLACE_HOT_MB=512`, `VESPER_PORT_CONSTANTS=1`, `VESPER_PORT_DESCRIPTORS=1`, `VESPER_PORT_CBV=1`, `VESPER_PORT_JOURNAL=1`, `VESPER_PORT_RT=1`, `VESPER_PORT_GUARD=1`, `VESPER_GPU_ONLY_COPYBACK=2`, `VESPER_MAP_THREADS=1`, `VESPER_GPU_DETILE=1`, `VESPER_PARTIAL_DETILE=1`, `VESPER_TEXBACK_FREE=1`
- **Residency & Anti-Stutter Pacing:** `VESPER_RESIDENCY=1`, `VESPER_PRESSURE_PHYSICAL=1`, `VESPER_PRESSURE_FREE_MB=1536`, `VESPER_WAIT_RESIDENT=textures`, `VESPER_TEXTURE_NO_WAIT=1`, `VESPER_TEXTURE_STAGE_MS=6`, `VESPER_TEXTURE_STAGE_MB=64`, `VESPER_TEXTURE_CATCHUP=1`, `VESPER_DEFER_FREE_FRAMES=2`, `VESPER_WINDOW_BUDGET_MB=1024`, `VESPER_BVH_MAX_MB=1536`
- **Shader Optimization & Telemetry:** `VESPER_RDNA_WAVE32=2`, `VESPER_NARROW_BARRIER=1`, `VESPER_LDS_INIT_HOIST=1`, `VESPER_FAST_RCP=1`, `VESPER_SHADER_OPT=3007`, `VESPER_HDR_SCRUB=1`, `VESPER_D3D12_DRED=light`, `VESPER_PIX_MARKERS=1`, `VESPER_FRAME_CSV=<run_dir>\drive_frames.csv`

</details>

---

## Subsystem Architecture

| Subsystem | Crates | Scope |
|---|---|---|
| PE32+ Loader & Imports | `vesper-pe`, `vesper-loader` | Maps x64 images, resolves imports, redirects static TLS slots |
| Console HLE & Input | `vesper-hle` | `xgameruntime`, DirectStorage (`direct`), `xmem`, audio, `VESPER_KBM_PC` |
| D3D12 Translation & Barriers | `vesper-gpu` | Agility `1.614.1` enhanced barriers, ReBAR staging, descriptor porting, `F3`/`~` HUD |
| Shader Pipeline & DXR | `vesper-shader`, `vesper-pipeline` | SSA IR structurization, offline disk cache, RDNA 4 wave32 & HW BVH4 RT |
| Formats & Codecs | `vesper-formats` | `BCPack` stream decoding, GPU texture tiling/detiling, XMA audio codecs |
| CLI & Repo Checks | `apps/vesper`, `xtask` | `run` / `warm` / `translate` / `census`, policy & switch verification |

See [`docs/architecture.md`](docs/architecture.md), [`docs/fork-ray-tracing.md`](docs/fork-ray-tracing.md), and [`docs/asset-policy.md`](docs/asset-policy.md) for deep technical details.

---

## Contributing, Roadmap & Attribution

- **Telemetry First:** Sharing driving telemetry (`summary.txt` + `vesper_report_<run>.zip`) is the fastest way to help right now.
- **Claimable Work & Active Queue:** Pick an **Open** task (`VSP-17` – `VSP-23`) in **[`ROADMAP.md`](ROADMAP.md)** and open a **[Task Claim](.github/ISSUE_TEMPLATE/claim_task.yml)** issue before writing code. Do **not** touch files in the Maintainer Active Queue (`shadow.rs`, `host.rs`, `watch.rs`, `list/thin.rs`).
- **Contributor & AI Rules:** [`CONTRIBUTING.md`](CONTRIBUTING.md), [`AGENTS.md`](AGENTS.md), [`CLAUDE.md`](CLAUDE.md), [`.cursor/rules/vesper.mdc`](.cursor/rules/vesper.mdc), and [`.github/copilot-instructions.md`](.github/copilot-instructions.md) enforce strict scope locks, safety invariants, and the **3-independent-peer-review gate**.
- **Upstream Attribution & License:** Free software under **GPL-3.0-or-later** ([`LICENSE`](LICENSE)). Built upon **[VIctory](https://github.com/Marvisak/VIctory)** (and `VIctory-Belobug-AMD`) with renderer-porting architecture informed by **[XCL](https://github.com/xcl-dev/xcl)**.
