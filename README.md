<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/hero-dark.svg?v=6">
  <source media="(prefers-color-scheme: light)" srcset="docs/media/hero-light.svg?v=6">
  <img src="docs/media/hero-dark.svg?v=6" alt="Vesper RDNA 1 Fork - AMD Radeon DirectX 12 Compatibility Runtime for Windows x64">
</picture>

<div align="center">

**[Join the Vesper community on Fluxer](https://fluxer.gg/vn3HEm5r)** for project updates, setup help, and AMD Radeon benchmark reports.

[![Base: v0.9.2](https://img.shields.io/badge/Base-v0.9.2-DC3E42?style=flat-square&labelColor=101216)](https://github.com/monte-alt/vesper/releases/latest)
[![GPU: AMD Radeon RDNA 1–4](https://img.shields.io/badge/GPU-AMD%20Radeon%20(RDNA%201%E2%80%934)-DC3E42?style=flat-square&labelColor=101216)](#current-scope--requirements)
[![Target: 1080p RDNA 1 Bring-Up](https://img.shields.io/badge/Target-1080p%20RDNA%201%20Bring--Up-16191F?style=flat-square&labelColor=101216)](#benchmarks-rdna-1-bring-up)
[![Current Status: 2–5 FPS (3D Scene Rendering)](https://img.shields.io/badge/Status-2%E2%80%935%20FPS%20(3D%20Rendering)-2EC27E?style=flat-square&labelColor=101216)](#benchmarks-rdna-1-bring-up)
[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-2EC27E?style=flat-square&labelColor=101216)](LICENSE)

**Clean-room Windows x64 DirectX 12 compatibility and renderer-porting runtime for Xbox Series ("Scarlett") titles, built in Rust for AMD Radeon GPUs — with experimental software Mesh Shader emulation for RDNA 1 (RX 5000 series).**

[Current Scope](#current-scope--requirements) · [RDNA 1 Bring-Up Metrics](#benchmarks-rdna-1-bring-up) · [Build From Source](#build-from-source)

</div>

---

> [!IMPORTANT]
> **Bring Your Own Lawful Dump.** Vesper ships zero game files, proprietary executables, decrypted assets, keys, or downloads. Everything runs locally against user-supplied files under strict static clean-room checks (`cargo test -p xtask`). See [docs/asset-policy.md](docs/asset-policy.md).

---

## Current Scope & Requirements

Read this before building or testing this fork:

- **AMD Radeon RDNA 1–4 support:** This fork preserves native hardware Mesh Shader and BVH paths for **RDNA 2, RDNA 3, and RDNA 4** GPUs (RX 6000 / 7000 / 9000 series), while adding **experimental software Mesh Shader emulation** (`cs_6_6` compute lowering + passthrough Vertex Shader + GPU indirect argument translation) so **RDNA 1 (RX 5000 series, e.g. RX 5700 XT)** can render mesh-shader geometry without hardware mesh shaders.
- **Active focus (bring-up & performance):** Full 3D scenes, characters, lighting, and shadows now render on RDNA 1 at `1080p`. Current work is focused on eliminating per-draw GPU barrier overhead, reducing ring-buffer stalls, and improving loading and frame times from early bring-up speeds (`2–5 FPS`).
- **Hardware tested:** Active development of this fork is tested on an **AMD Ryzen 7 5700G**, **32 GB DDR4-3600**, **AMD Radeon RX 5700 XT (8 GB VRAM)**, and a **1080p 144 Hz** display.

| Requirement | Fork Test Target (RDNA 1) |
|---|---|
| **OS** | Windows 11 x64 |
| **GPU** | AMD Radeon RX 5700 XT (RDNA 1 / GFX10, 8 GB VRAM, SM 6.6) — RDNA 2/3/4 remain supported natively |
| **CPU / RAM** | AMD Ryzen 7 5700G, **32 GB DDR4 3600 MHz**, SSD |
| **Display** | `1920x1080` @ 144 Hz |
| **Runtime** | DirectX 12 Agility SDK `1.614.1` (placed under `D3D12\`) |

---

## What's New in This RDNA 1 Fork

- **Software Mesh Shader Emulation (`VESPER_MESH_EMU_DRAW=1`):** Lowers GFX10 mesh shaders (`HwStage::Ms`) to `cs_6_6` compute shaders writing vertices and triangle indices into VRAM-resident ring buffers (`mesh_emu.rs`), followed by a generated passthrough Vertex Shader (`vs_6_6`) paired with the title's translated Pixel Shader.
- **Indirect Mesh Dispatch Support:** Translates GPU-written `DispatchMesh` indirect arguments on the GPU (`INDIRECT_PREP_HLSL`) into `Dispatch` + `DrawIndexedInstanced` indirect calls with dynamic group clamping.
- **Descriptor Table Binding for Emulated Mesh Stages:** Properly runs `State::tables()` and resolves dynamic descriptor table offsets for the emulated compute stage, fixing missing geometry and zeroed vertex transforms.
- **Pipeline Library Caching for Emulated PSOs:** Caches emulated compute and passthrough graphics PSOs through Vesper's D3D12 pipeline library (`pipeline/host.rs`).
- **RDNA 1 Barycentric Fallback:** Safely falls back when hardware `SV_Barycentrics` is unavailable on GFX10.

---

## Getting Started

1. Build `vesper.exe` from source (see [Build From Source](#build-from-source)) and place DirectX 12 Agility SDK `1.614.1` (`D3D12Core.dll`) under `D3D12\` next to `vesper.exe`.
2. Run with software mesh emulation enabled on RDNA 1:
```powershell
$env:VESPER_MESH_EMU_DRAW = "1"
$env:VESPER_LOG = "warn"
$env:RUST_LOG = "warn"
.\target\release\vesper.exe run --execute "<path-to-your-lawful-title-executable>"
```

> **In-Game Hotkeys:** `~` Control Center · `F3` Cycle Telemetry HUD (or Peek during loading) · `F2` Mouse Look

---

## Benchmarks: RDNA 1 Bring-Up

All measurements below were captured on **Windows 11 x64**, **AMD Ryzen 7 5700G**, **32 GB DDR4 3600 MHz**, and **AMD Radeon RX 5700 XT (8 GB VRAM)** on a **1080p 144 Hz** monitor using **DirectX 12 Agility SDK `1.614.1`** with software Mesh Shader emulation (`VESPER_MESH_EMU_DRAW=1`).

### Current Bring-Up Progression (RX 5700 XT · 1080p)

| Milestone | Scene / Load | Avg FPS | Frame Time | Draws / Frame | Visual Status |
|---|---|---:|---:|---:|---|
| Loading / Title Screens | 2D / Menu / Loading | 17–30 FPS | 33–59 ms | — | Working |
| Initial 3D Bring-Up (v34) | Interior Prologue | 1–2 FPS | 575–1627 ms | 2,803–5,074 | Full 3D scene, lighting & characters rendering |
| Group Cap Tuning (v36) | Interior Prologue | ~5 FPS | 196.8 ms | 6,905 | Full 3D scene rendering (with barrier tuning in progress) |
| Current Safe Baseline (v38) | Interior Prologue | ~2 FPS | 605.3 ms | 6,854 | Clean lighting & geometry, no stretched triangles |

> **Note:** Performance optimization for the emulated mesh path (batching compute dispatches, reducing per-draw UAV barriers, and minimizing ring-buffer stalls) is actively in progress.

---

## Build From Source

### 1. Toolchain & Prerequisites
- **OS & Hardware:** Windows 11 x64, AVX2 CPU, AMD Radeon RX 5700 XT (RDNA 1) or RDNA 2/3/4 GPU, 32 GB RAM recommended.
- **Rust:** [rustup](https://rustup.rs/) (`rust-toolchain.toml` pins `1.98.1-x86_64-pc-windows-msvc`) + Visual Studio C++ Build Tools.
- **DirectX 12 Agility SDK `1.614.1`:** Place `D3D12Core.dll` under `D3D12\` next to `vesper.exe`.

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

### 3. Verify Policy & Tests
```powershell
cargo +1.98.1-x86_64-pc-windows-msvc test -p xtask --locked
cargo +1.98.1-x86_64-pc-windows-msvc test --workspace --locked
```

- **RDNA 1 Mesh Emulation:** `VESPER_MESH_EMULATE=1`, `VESPER_MESH_EMU_DRAW=1`, `VESPER_MESH_EMU_INDIRECT=1`, `VESPER_MESH_EMU_INDIRECT_CAP=128`, `VESPER_MESH_EMU_INDIRECT_RECORDS=16`, `VESPER_MESH_EMU_NO_CULL=1` (debug), `VESPER_MESH_EMU_DUMP=1` (debug)
- **Display, HUD & Loading:** `VESPER_RENDER_SCALE=1.0`, `VESPER_OUTPUT=1920x1080`, `VESPER_BORDERLESS=1`, `VESPER_PANEL=1`, `VESPER_KBM_PC=1`, `VESPER_METER_OCCLUDED=1`, `VESPER_SKIP_INTRO=1`, `VESPER_LOADING_SCREEN=1`
- **Command Lists, Barriers & Indirects:** `VESPER_ENHANCED_CLAMP=1`, `VESPER_COALESCE_BARRIERS=1`, `VESPER_DISPATCH_RUNS=1`, `VESPER_INDIRECT_MERGE=0`, `VESPER_INDIRECT_BATCH=2`, `VESPER_INDIRECT_WINDOW=1`, `VESPER_PARALLEL_LISTS=1`, `VESPER_THIN_BAKE=1`, `VESPER_TABLE_BATCH=1`, `VESPER_LIST_THREADS=8`, `VESPER_COPY_QUEUE=0`, `VESPER_DSTORAGE_IO=direct`
- **Memory & Residency:** `VESPER_RESIDENCY=1`, `VESPER_PRESSURE_PHYSICAL=1`, `VESPER_PRESSURE_FREE_MB=1536`, `VESPER_WAIT_RESIDENT=textures`, `VESPER_TEXTURE_NO_WAIT=1`, `VESPER_TEXTURE_STAGE_MS=6`, `VESPER_TEXTURE_STAGE_MB=64`, `VESPER_TEXTURE_CATCHUP=1`, `VESPER_TEXTURE_ROOM_PERCENT=88`, `VESPER_TEXTURE_KEEP_PERCENT=85`
- **Shader Tuning & Diagnostics:** `VESPER_RDNA_WAVE32=2`, `VESPER_NARROW_BARRIER=1`, `VESPER_LDS_INIT_HOIST=1`, `VESPER_FAST_RCP=1`, `VESPER_SHADER_OPT=3007`, `VESPER_D3D12_DRED=light`, `VESPER_PIX_MARKERS=1`, `VESPER_FRAME_CSV`

---

## Docs

- [docs/architecture.md](docs/architecture.md) — Crate map, memory layout, and renderer-porting pipeline
- [docs/fork-ray-tracing.md](docs/fork-ray-tracing.md) — Hardware BVH4 ray-tracing architecture
- [docs/replay.md](docs/replay.md) — Single-frame GPU capture & replay debugging
- [docs/asset-policy.md](docs/asset-policy.md) — Clean-room repository rules
- [docs/brand/BRAND.md](docs/brand/BRAND.md) — Brand tokens and SVG marks
- [CONTRIBUTING.md](CONTRIBUTING.md) · [ROADMAP.md](ROADMAP.md) · [LICENSE](LICENSE) (GPL-3.0)
