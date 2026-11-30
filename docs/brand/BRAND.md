# Vesper Brand & Design System

**Vesper Launcher** (`VesperLauncher.exe`) is the canonical root design language for all Vesper surfaces: the portable desktop launcher, the in-game DirectX 12 telemetry HUD (`F3`), the live in-game Control Center overlay (`~`), documentation graphics, and the GitHub repository.

---

## 1. Visual Identity & Emblem

The **Vesper Prism (`V`)** is a sharp dual-facet geometric mark representing the bridge between Xbox Series ("Scarlett") execution and native Windows DirectX 12 hardware:

- **Left Facet (Neutral Silver):** `#F2F3F5` on dark surfaces (`#111318` on light surfaces)
- **Right Facet (Studio Crimson):** `#DC3E42`
- **Inner Prism Apex:** `#F47A7E` (`92%` opacity on dark; `#E85A5E` on light)
- **Tile Surface (App Icon / Lockup):** `#101216` rounded square (`rx="22%"`) with `1px` `rgba(255, 255, 255, 0.08)` hairline stroke

### Brand Assets (`docs/brand/`)

| Asset | File | Intended Surface |
|---|---|---|
| App Tile Mark | [`vesper-mark.svg`](vesper-mark.svg) | App icons, favicons, avatars, dark banners |
| Transparent Mark (Dark) | [`vesper-mark-transparent.svg`](vesper-mark-transparent.svg) | In-game HUD, dark headers, overlays |
| Transparent Mark (Light) | [`vesper-mark-light.svg`](vesper-mark-light.svg) | Light documentation, print, GitHub light mode |
| Horizontal Wordmark (Dark) | [`vesper-wordmark-dark.svg`](vesper-wordmark-dark.svg) | Dark headers, READMEs, release slides |
| Horizontal Wordmark (Light) | [`vesper-wordmark-light.svg`](vesper-wordmark-light.svg) | Light headers, GitHub light mode |

---

## 2. Canonical Color Tokens

All UI surfaces—React/Tailwind in the launcher, CPU-rasterized RGBA bitmaps in `vesper-gpu/src/host/panel`, and vector charts in `docs/media/`—share exact sRGB values.

### Surfaces & Borders (Carbon-Graphite)

| Token | Hex | Rust `[u8; 3]` | Role |
|---|---|---|---|
| `--vesper-canvas` | `#08090B` | `[8, 9, 11]` | Root window background, recessed wells, graph backdrop |
| `--vesper-surface` | `#101216` | `[16, 18, 22]` | Elevated Bento cards, HUD container, menu frame |
| `--vesper-control` | `#16191F` | `[22, 25, 31]` | Secondary buttons, inputs, inactive pills, track wells |
| `--vesper-control-hover` | `#1D2129` | `[29, 33, 41]` | Control hover state, subtle divider highlights |
| `--vesper-border` | `rgba(255,255,255,0.068)` | `[36, 40, 48]` | Hairline structural border on dark surfaces |
| `--vesper-border-hover` | `rgba(255,255,255,0.14)` | `[54, 60, 72]` | Interactive border hover / card focus |

### Brand Accent (Studio Crimson)

| Token | Hex | Rust `[u8; 3]` | Role |
|---|---|---|---|
| `--vesper-crimson` | `#DC3E42` | `[220, 62, 66]` | Primary CTA, active toggles, slider fill, progress bar |
| `--vesper-crimson-hover` | `#EB4B4F` | `[235, 75, 79]` | Primary CTA hover |
| `--vesper-crimson-active` | `#C53034` | `[197, 48, 52]` | Pressed state |
| `--vesper-crimson-soft` | `#F47A7E` | `[244, 122, 126]` | Active tab text, crimson pill labels, apex highlight |
| `--vesper-crimson-fill` | `rgba(220,62,66,0.14)` | `[36, 18, 22]` | Active tab pill fill, selected profile card wash |
| `--vesper-crimson-border` | `rgba(220,62,66,0.42)` | `[108, 38, 42]` | Selected card / active pill hairline border |

### Typography & Ink

| Token | Hex | Rust `[u8; 3]` | Role |
|---|---|---|---|
| `--vesper-text-primary` | `#F2F3F5` | `[242, 243, 245]` | Headings, primary values, active labels |
| `--vesper-text-secondary` | `#9CA1AC` | `[156, 161, 172]` | Descriptions, metric labels, secondary controls |
| `--vesper-text-muted` | `#656B78` | `[101, 107, 120]` | Captions, axis ticks, inactive hints |

### Semantic Telemetry & Readiness

| Token | Hex | Rust `[u8; 3]` | Role |
|---|---|---|---|
| `--vesper-emerald` | `#2EC27E` | `[46, 194, 126]` | Pass checks, 30+ FPS target, ReBAR active, healthy frametime |
| `--vesper-amber` | `#E5A50A` | `[229, 165, 10]` | Caution checks, 20–29 FPS, elevated latency |
| `--vesper-orange` | `#FB923C` | `[251, 146, 60]` | Tail latency (p95/p99) highlights |
| `--vesper-error` | `#F05252` | `[240, 82, 82]` | Critical failures, <20 FPS spikes, fatal errors |

---

## 3. Typography & Craft Principles

- **UI Sans:** `Inter` (Launcher & Web), `Montserrat` (In-Game DirectX 12 HUD & Control Center), fallback `Segoe UI, system-ui, sans-serif`.
- **Telemetry / Numeric Data:** `JetBrains Mono` with `font-variant-numeric: tabular-nums` so frame-time, FPS, VRAM, and cache counters never jitter horizontally.
- **Wordmark:** `VESPER` in uppercase Bold (`700–800`), wide tracking (`0.18em`–`0.26em`), crisp `#F2F3F5` (no gradient fills).
- **Restraint & Precision:**
  - Never use eyebrows/kickers above headings—let the heading carry its own weight.
  - Never use gradient text, zero-offset neon glows, or one-sided accent stripes on rounded boxes.
  - Use exponential ease-out (`cubic-bezier(0.16, 1, 0.3, 1)`) for UI transitions (`150ms` tabs, `170ms` overlays) and honor `prefers-reduced-motion`.
  - Keep tooltips deliberate (`450ms` hover settle delay) so pointer movement never causes visual chatter.
