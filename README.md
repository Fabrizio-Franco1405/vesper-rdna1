<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.svg?v=4">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/hero-light.svg?v=4">
  <img src="docs/media/hero-dark.svg?v=4" alt="Vesper v0.9.0 — DirectX 12 Compatibility & Renderer-Porting Runtime for Windows x64">
</picture>

<div align="center">

**[Join the Vesper community on Fluxer](https://fluxer.gg/vn3HEm5r)** for project news, setup help, and benchmark results.

[![Release: v0.9.0](https://img.shields.io/badge/Release-v0.9.0-DC3E42?style=flat-square&labelColor=101216)](https://github.com/monte-alt/vesper/releases/latest)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-2EC27E?style=flat-square&labelColor=101216)](LICENSE)
[![Target: Native 1440p 30 FPS](https://img.shields.io/badge/Target-Native%201440p%2030%20FPS-16191F?style=flat-square&labelColor=101216)](#performance--benchmark-results)
[![p95: 87.5 ms (-59.6%)](https://img.shields.io/badge/p95-87.5%20ms%20(%E2%88%9259.6%25)-2EC27E?style=flat-square&labelColor=101216)](#performance--benchmark-results)
[![1% Low: 6.46 FPS (+182%)](https://img.shields.io/badge/1%25%20Low-6.46%20FPS%20(%2B182%25)-DC3E42?style=flat-square&labelColor=101216)](#performance--benchmark-results)
[![Platform: Windows x64](https://img.shields.io/badge/Platform-Windows%2011%20x64-16191F?style=flat-square&labelColor=101216)](#getting-started)

**Clean-room Windows x64 DirectX 12 compatibility & renderer-porting runtime for Xbox Series ("Scarlett") titles, written in Rust.**

[Download Release](https://github.com/monte-alt/vesper/releases/latest) · [How Benchmarking Works](#how-benchmarking-works) · [Build From Source](#build-from-source) · [Submit Telemetry](https://github.com/monte-alt/vesper/issues/new?template=telemetry_report.yml) · [Brand Kit](docs/brand/BRAND.md)

</div>

---

> [!IMPORTANT]
> **Bring Your Own Lawful Dump.** Vesper ships **zero game files, proprietary executables, decrypted assets, keys, or downloads**. Everything runs locally against user-supplied files under static clean-room enforcement (`cargo test -p xtask`). See [docs/asset-policy.md](docs/asset-policy.md).

---

## What `v0.9.0` Is About

`v0.9.0` is **not solely an FPS-chasing patch**—it is the **tooling, testing, and benchmarking foundation** that lets us measure every future optimization reliably across real hardware. Alongside major stutter, residency, and startup fixes, `v0.9.0` replaces manual batch scripts with a unified portable launcher, an automated 7-scene benchmark harness, a redesigned in-game telemetry HUD, and one-click local telemetry packaging.

| Pillar | What Shipped in `v0.9.0` |
|---|---|
| **Portable Desktop Launcher** | Single portable **`VesperLauncher.exe`** (automatically creates and manages its adjacent `vesper/` folder). Auto-detects paths with zero hardcoded directories, runs live Windows / WDDM / PCIe ReBAR / Developer Mode / Agility SDK readiness checks with Fix Guides, manages Warm Cache & Graphics profiles, bundles auto-redacted telemetry ZIPs, and pulls GitHub Releases updates. |
| **Deterministic Benchmarking** | Automated **7-scene in-engine benchmark suite** (`VESPER_BENCH_SCRIPT`), live per-scene progress & scorecard breakdown (Avg FPS, p50, p99, 1% Low), plus gameplay-anchored input record/replay (`VESPER_INPUT_RECORD` / `VESPER_INPUT_PLAY`) for apples-to-apples comparisons. |
| **Unified Vesper UI & Loading** | One shared Carbon-Graphite + Studio Crimson design language across `VesperLauncher.exe`, the in-game **`F3`** Telemetry HUD, the **`~`** Control Center, and the new **Vesper Data-Streaming Loading Screen** (live DirectStorage MB/s, active archive, pipeline hydration, auto-muted loading audio, and **`F3` Peek**). |
| **Startup, Stutter & Stability** | Isolated persistent AMD shader disk cache (`driver-cache` — cutting cold `D3D12CreateDevice` init from **25.45 s → 66 ms**), true Bink2 boot intro skip (`VESPER_SKIP_INTRO=1`), adaptive multi-worker pipeline warming, O(1) `CleanCache` epoch invalidation, serialized `xmem`/`watch` remap locks, and BVH reclaim / VRAM deadlock fixes (`Phase 1D–2C`). |

---

## Getting Started

### Option 1 — Portable Release (Recommended)

1. Download **`Vesper-v0.9.0-win64.zip`** from **[GitHub Releases](https://github.com/monte-alt/vesper/releases/latest)** and verify its checksum against **`SHA256SUMS.txt`**:
   ```powershell
   Get-FileHash .\Vesper-v0.9.0-win64.zip -Algorithm SHA256
   ```
2. Extract the archive anywhere **outside** any git repository (e.g. `D:\Vesper\`).
3. Run **`VesperLauncher.exe`** — it automatically creates and manages its portable `vesper\` workspace (`cache\`, `data\`, `telemetry\`, `launcher.json`) right beside the executable, with `vesper.exe` and DirectX 12 Agility SDK `1.614.1` (`D3D12\D3D12Core.dll`) pre-staged.
4. Open the **Paths** tab to point to your own lawful title directory, check **Windows & Runtime Checks** on **Home** (click any warning for a step-by-step Fix Guide), and launch.

> **In-Game Hotkeys:** `~` Control Center · `F3` Cycle Telemetry HUD (or Peek during loading) · `F2` Mouse Look

---

## How Benchmarking Works

> [!TIP]
> **Always Pre-Warm Shaders & Pipelines Before Benchmarking.**
> First-time shader translation and GPU driver PSO compilation cause heavy background CPU spikes that skew p95 frame times and 1% lows. Always warm your cache once per Vesper release or GPU driver update before recording numbers.

### Step-by-Step Benchmark & Telemetry Workflow

1. **Pre-Warm Your Cache (`Warm Cache` tab):**
   - Run **Compile Shaders** to populate `<cache_dir>\shaders\` ahead of time.
   - Run **Warm Pipelines Now** (with **Warm Used Pipelines Only** enabled for a fast ~2-minute pass) to pre-compile RDNA/DXIL pipelines into the isolated `<cache_dir>\driver-cache\`.
   - Progress updates every 100 pipelines (with early 25/50 ticks) so you can track live completion.
2. **Verify System Readiness (`Home` tab):**
   - Confirm **PCIe Resizable BAR / SAM**, **WDDM 3.1+**, **Windows Developer Mode** (required on Win11 23H2 for `GPU_UPLOAD` heaps; automatic on 24H2+), and **Agility SDK `1.614.1`** are green.
3. **Run Your Benchmark or Driving Session:**
   - **Deterministic Suite (`Benchmark` tab):** Runs the automated 7-scene open-world circuit covering coastal driving, downtown dense traffic, street walking, sunset/twilight RT lighting, aerial flyover, and open-water traversal—scoring each scene into a single composite scorecard.
   - **Open-World Play (`Home` tab):** Pick **1440p Native · HW RT** (or **Series S · Low RAM** on 8–12 GB GPUs) with **Telemetry** enabled and drive freely for 5–10 minutes.
4. **Submit Your Telemetry Issue (`Telemetry` tab):**
   - Telemetry is **100% local-only**—nothing is ever uploaded automatically, and local paths are automatically `<redacted>`.
   - Open a **[Telemetry & Benchmark Report](https://github.com/monte-alt/vesper/issues/new?template=telemetry_report.yml)**, paste `summary.txt`, and drag-and-drop your `vesper_report_*.zip` directly from the **Telemetry** tab.

---

## Performance & Benchmark Results

All measurements below were captured on **Windows 11**, **AMD Ryzen 7 5800X3D (8C/16T)**, **32 GB DDR4**, and **AMD Radeon RX 9070 XT (16 GB VRAM, SAM/ReBAR ON)** using **DirectX 12 Agility SDK `1.614.1`** at **Native Series X `2560x1440` (`VESPER_RENDER_SCALE=1.0`, HW RT)**—zero upscaling and zero frame generation.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/perf-progression-dark.svg?v=4">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/perf-progression-light.svg?v=4">
  <img src="docs/media/perf-progression-dark.svg?v=4" alt="Vesper Verified Driving Telemetry Progression (Phase 0 to v0.9.0)">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/cpu-ram-dark.svg?v=4">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/cpu-ram-light.svg?v=4">
  <img src="docs/media/cpu-ram-dark.svg?v=4" alt="Vesper Stall Elimination and v0.9.0 Release Snapshot">
</picture>

### Open-World Driving Progression (`1440p Native · HW RT`)

| Milestone | p50 FPS (ms) | p95 Frame Time | p99 / 1% Low | Frames > 100 ms | Key Engineering Win |
|---|---:|---:|---:|---:|---|
| Phase 0 (`8daed29`) | 18.27 (54.7 ms) | 216.4 ms | 436.1 ms (2.29 FPS) | 23.52% | Unoptimized baseline (`25` collapse windows) |
| Phase 1A (`04e1a70`) | 18.26 (54.8 ms) | 176.4 ms (`-18.5%`) | 313.6 ms (3.19 FPS) | 20.94% | Pre-warmed `128 MiB` `SEND_OWN` slab (`862.9 ms → 2.1 ms`) |
| Phase 1B (`52bda3b`) | 16.71 (59.8 ms) | 154.2 ms (`-28.7%`) | 233.9 ms (4.28 FPS) | 20.17% | Coalesced `xmem` mapping (`WrPushLock` `35.9% → 4.1%`) |
| Phase 1C (`45635f9`) | **20.69 (48.3 ms)** | 131.3 ms (`-39.3%`) | 221.4 ms (4.52 FPS) | 11.29% | O(log N) alias map, zero-alloc residency (`0` collapse windows) |
| **`v0.9.0` (`710a73f`)** | **20.08 (49.8 ms)** | **87.5 ms (`-59.6%`)** | **154.7 ms (6.46 FPS · `+182%`)** | **2.57% (`-89.1%`)** | **BVH/VRAM deadlock fix, O(1) CleanCache, `66 ms` D3D12 init** |

### 7-Scene Deterministic Benchmark Baseline (`v0.9.0`)

| Scene | 1440p Native · HW RT (Avg / p50) | Series S · Low RAM (Avg / 1% Low) |
|---|---:|---:|
| 1 · Coastal Highway Cruise | `19.44 FPS` (`42.5 ms`) | `21.65 FPS` (`10.47 FPS` 1% low) |
| 2 · Financial District (Sunset RT) | `14.86 FPS` (`64.7 ms`) | `15.51 FPS` (`7.60 FPS` 1% low) |
| 3 · Dense Downtown Drive (Midday) | `9.63 FPS` (`78.2 ms`) | `11.69 FPS` (`3.35 FPS` 1% low) |
| 4 · Downtown Street Walk | `16.71 FPS` (`55.7 ms`) | `17.94 FPS` (`9.74 FPS` 1% low) |
| 5 · Neon Boulevard (Twilight) | `15.13 FPS` (`63.4 ms`) | `16.44 FPS` (`8.18 FPS` 1% low) |
| 6 · High-Speed Aerial Flyover | `15.97 FPS` (`56.2 ms`) | `19.82 FPS` (`7.90 FPS` 1% low) |
| 7 · Open-Water Speedboat Run | **`26.28 FPS`** (`35.9 ms`) | **`29.24 FPS`** (`21.08 FPS` 1% low) |
| **7-Scene Composite** | **`16.85 FPS` avg · `4.84 FPS` 1% low** | **`18.89 FPS` avg · `7.38 FPS` 1% low** |

> **Target:** Locked **30 FPS native Xbox Series X `1440p` HW RT** before accepting upscaling or frame-generation tuning.

---

## Build From Source

Building Vesper locally requires **zero hardcoded paths** and takes one command:

### 1. Prerequisites
- **OS:** Windows 10/11 x64 (Windows 11 24H2+ recommended for automatic `GPU_UPLOAD` ReBAR support; enable Developer Mode on 23H2)
- **CPU / GPU:** AVX2 CPU · DirectX 12 GPU with Shader Model 6.6 & Mesh Shaders (16 GB+ VRAM / 32 GB+ RAM recommended for native 1440p HW RT)
- **Toolchain:** [rustup](https://rustup.rs/) (`rust-toolchain.toml` pins **`1.98.1-x86_64-pc-windows-msvc`** automatically) + Visual Studio C++ Build Tools
- **DirectX 12 Agility SDK `1.614.1`:** Place `D3D12Core.dll` under `D3D12\` next to `vesper.exe`

### 2. Clone, Configure & Build
```powershell
git clone https://github.com/monte-alt/vesper.git
cd vesper

# Copy example config and point `game_dir` at your lawful dump (outside the repo)
Copy-Item vesper.example.toml vesper.toml

# Build optimized native release binary
$env:RUSTFLAGS = "-C target-cpu=native"
cargo +1.98.1-x86_64-pc-windows-msvc build --release --locked --bin vesper
```

### 3. Verify Clean-Room Policy & Tests
```powershell
cargo +1.98.1-x86_64-pc-windows-msvc test --workspace --locked
```

### 4. Launcher Profile Presets

| Profile | Target & Scale | Ray Tracing | Best For |
|---|---|---|---|
| **1440p Native · HW RT** | Series X · `2560x1440`, `1.0x` | **HW RT** (`VESPER_HW_BVH=1`, `VESPER_BVH_BUILDER=1`) | **Primary Focus** · Native 30 FPS tuning & telemetry |
| **1080p Native · HW RT** | Series X · `1920x1080`, `1.0x` | **HW RT** | Lower pixel-load comparison on Series X path |
| **1440p Native · Non-RT Fast** | Series X · `2560x1440`, `1.0x` | **Raster** (`VESPER_HW_BVH=0`, `VESPER_BVH_NO_HIT=1`) | High-FPS raster baseline with calibrated ambient |
| **Series S · Low RAM** | Series S · Native, `1.0x` | **Raster** (`VESPER_HW_BVH=0`, `VESPER_BVH_BUILDER=0`) | Best-effort 8–12 GB VRAM / lower host RAM GPUs |
| **Clean Play · Zero Telemetry** | Series X · `2560x1440`, `1.0x` | **HW RT** | Pure play with CSV/DRED/PIX logging off |

<details>
<summary>Exact verified <code>VESPER_*</code> runtime switches emitted by the Launcher</summary>

All switches below are verified against Rust sources by `cargo test -p xtask`:

- **Display, HUD & Loading:** `VESPER_PRESET=auto`, `VESPER_RENDER_SCALE=1.0`, `VESPER_OUTPUT=2560x1440` (or `1920x1080`), `VESPER_BORDERLESS=1`, `VESPER_PANEL=1`, `VESPER_KBM_PC=1`, `VESPER_METER_OCCLUDED=1`, `VESPER_SKIP_INTRO=1`, `VESPER_LOADING_SCREEN=1` (set `0` for stock loading screen)
- **Ray Tracing & Ambient:** `VESPER_HW_BVH`, `VESPER_BVH_BUILDER`, `VESPER_BVH_NO_HIT`, `VESPER_BVH_INPUT_SKIP=0`, `VESPER_BVH_MAX_MB=1536`, `VESPER_AMBIENT`, `VESPER_AMBIENT_AIR`, `VESPER_AMBIENT_REFLECT`, `VESPER_AMBIENT_FLOOR`, `VESPER_HDR_SCRUB=1`
- **Command Lists, Barriers & Indirects:** `VESPER_MESH_LAUNCH=1`, `VESPER_ENHANCED_CLAMP=1`, `VESPER_COALESCE_BARRIERS=1`, `VESPER_DISPATCH_RUNS=1`, `VESPER_INDIRECT_MERGE=0`, `VESPER_INDIRECT_BATCH=2`, `VESPER_INDIRECT_WINDOW=1`, `VESPER_PARALLEL_LISTS=1`, `VESPER_THIN_BAKE=1`, `VESPER_TABLE_BATCH=1`, `VESPER_LIST_THREADS=8`, `VESPER_LANE_CORE=0`, `VESPER_MERGE_LISTS=192`, `VESPER_LIST_POOL_MAX=384`, `VESPER_SUBMIT_FRAMES=2`, `VESPER_JOIN_PARTS=16`, `VESPER_DSTORAGE_IO=direct`
- **Memory, ReBAR & Renderer Porting:** `VESPER_REBAR_STAGING=1`, `VESPER_REBAR_WINDOW_MB=0`, `VESPER_REBAR_UPLOAD=0`, `VESPER_INPLACE=0`, `VESPER_PORT_EXPAND=1`, `VESPER_INPLACE_HOT=1`, `VESPER_INPLACE_HOT_MB=512`, `VESPER_PORT_CONSTANTS=1`, `VESPER_PORT_DESCRIPTORS=1`, `VESPER_PORT_CBV=1`, `VESPER_PORT_JOURNAL=1`, `VESPER_PORT_RT=1`, `VESPER_PORT_GUARD=1`, `VESPER_GPU_ONLY_COPYBACK=2`, `VESPER_MAP_THREADS=1`, `VESPER_GPU_DETILE=1`, `VESPER_PARTIAL_DETILE=1`, `VESPER_TEXBACK_FREE=1`, `VESPER_SEND_OWN`, `VESPER_SEND_OWN_SLAB_MB`
- **Residency & Anti-Stutter Pacing:** `VESPER_RESIDENCY=1`, `VESPER_PRESSURE_PHYSICAL=1`, `VESPER_PRESSURE_FREE_MB=1536`, `VESPER_WAIT_RESIDENT=textures`, `VESPER_TEXTURE_NO_WAIT=1`, `VESPER_TEXTURE_STAGE_MS=6`, `VESPER_TEXTURE_STAGE_MB=64`, `VESPER_TEXTURE_CATCHUP=1`, `VESPER_DEFER_FREE_FRAMES=2`, `VESPER_MEMORY_CARD_MB=1792`, `VESPER_CARD_WINDOWS_MB=1536`, `VESPER_WINDOW_BUDGET_MB=1024`
- **Shader Tuning & Diagnostics:** `VESPER_RDNA_WAVE32=2`, `VESPER_NARROW_BARRIER=1`, `VESPER_LDS_INIT_HOIST=1`, `VESPER_FAST_RCP=1`, `VESPER_SHADER_OPT=3007`, `VESPER_D3D12_DRED=light`, `VESPER_PIX_MARKERS=1`, `VESPER_FRAME_CSV`, `VESPER_BENCH_SCRIPT`, `VESPER_INPUT_RECORD`, `VESPER_INPUT_PLAY`

</details>

---

## Reporting Issues & Contributing

Pick the right template so bugs and telemetry reach the right place immediately:

- **Share Benchmarks & Telemetry:** [Telemetry & Benchmark Report](https://github.com/monte-alt/vesper/issues/new?template=telemetry_report.yml)
- **Launcher UI / Updater / Paths Bug:** [Launcher Bug Report (`VesperLauncher.exe`)](https://github.com/monte-alt/vesper/issues/new?template=bug_launcher.yml)
- **In-Game Crash / Rendering / Audio / Loading Bug:** [Runtime / In-Game Bug Report (`vesper.exe`)](https://github.com/monte-alt/vesper/issues/new?template=bug_runtime.yml)
- **Claim a Roadmap Task:** Check [ROADMAP.md](ROADMAP.md) and open a [Task Claim](https://github.com/monte-alt/vesper/issues/new?template=claim_task.yml)

### Docs & Architecture
- [docs/architecture.md](docs/architecture.md) — Crate map, memory architecture, and renderer-porting pipeline
- [docs/brand/BRAND.md](docs/brand/BRAND.md) — Canonical Vesper design tokens, emblem SVGs, and typography
- [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md) — Hardware BVH4 ray-tracing architecture
- [docs/replay.md](docs/replay.md) — Single-frame GPU capture & replay debugging
- [docs/asset-policy.md](docs/asset-policy.md) — Strict clean-room repository rules
- [CONTRIBUTING.md](CONTRIBUTING.md) · [ROADMAP.md](ROADMAP.md) · [LICENSE](LICENSE) (GPL-3.0)
