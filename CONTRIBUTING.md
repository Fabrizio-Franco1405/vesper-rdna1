# Contributing to Vesper

Vesper is an AMD Radeon DirectX 12 port targeting a stable **30 FPS native Xbox Series X (`2560x1440`, HW RT)** on Windows x64. Because multiple contributors (human and AI-assisted) work across `vesper-gpu`, `vesper-hle`, and `vesper-shader`, every PR goes through a 4-stage pipeline so maintainers only review verified, peer-checked work.

> **Current Focus Rules:**
> - **AMD Radeon focus:** Active testing and optimization target AMD Radeon RX 6000, 7000, and 9000 series GPUs (RDNA 2+, 16 GB+ VRAM, 32 GB+ RAM). Low-end builds and non-AMD GPUs are not supported right now.
> - **Telemetry is our #1 need:** Finish **Step 2: Build Cache** in `VesperLauncher.exe`, then submit native 1440p driving or 7-scene benchmark runs (`summary.txt` + `vesper_report_<run>.zip`) via [Telemetry & Benchmark Report](.github/ISSUE_TEMPLATE/telemetry_report.yml).
> - **Maintainer Active Queue = Hands Off:** Do not open PRs touching `crates/vesper-gpu/src/shadow.rs`, `crates/vesper-gpu/src/host.rs`, `crates/vesper-gpu/src/watch.rs`, or `crates/vesper-gpu/src/list/thin.rs` (see [`ROADMAP.md`](ROADMAP.md)).
> - **No Upscaling / Frame-Gen PRs Yet:** Upscaling (FSR/DLSS/XeSS) and frame-generation PRs are not accepted until native 1440p 30 FPS is reached.

---

## 1. The 4-Stage PR Approval Pipeline

1. **Claim (`VSP-XX`):** Pick an **Open** task in [`ROADMAP.md`](ROADMAP.md) and open a `Task Claim` issue first. One active claim per contributor; claims release after **72 hours** without progress.
2. **Scoped Implementation & Automated Gate (`CI` + `pr-intake`):** Stay inside your claimed task's file scope, follow [`AGENTS.md`](AGENTS.md), and pass `xtask`, `clippy`, and local tests.
3. **3 Independent Peer Reviews (`peer-review-gate`):** Every PR needs `APPROVED` reviews from at least **3 distinct independent reviewers** (excluding the PR author and bots, with zero unresolved `CHANGES_REQUESTED`) before maintainer `@monte-alt` reviews it.
4. **Maintainer Final Review & Merge (`@monte-alt`):** Final sign-off once `check`, `pr-intake`, and `peer-review-gate` (3/3 approvals) are green.

---

## 2. Policy on AI Coding Agents

AI coding tools are welcome, but unverified AI output and unclaimed drive-by PRs are closed automatically.

AI agents load Vesper's rules via [`AGENTS.md`](AGENTS.md), [`CLAUDE.md`](CLAUDE.md), [`.cursor/rules/vesper.mdc`](.cursor/rules/vesper.mdc), and [`.github/copilot-instructions.md`](.github/copilot-instructions.md):
- **Explicit disclosure** in the PR template stating which tool/model assisted and what you personally verified.
- **No unclaimed PRs or drive-by refactors** outside the claimed `VSP-XX` file scope or inside the Maintainer Active Queue.
- **Local command proof required:** Never claim tests passed without running them.
- **No fake-FPS hacks:** Never disable `VESPER_WAIT_RESIDENT=textures`, bypass `VESPER_INDIRECT_CLAMP`, or drop valid geometry.

---

## 3. The 3-Independent-Peer-Review Gate

Follow [`AGENTS.md`](AGENTS.md) Section 6 and verify all 6 items before submitting an `APPROVE` review:

1. **Claim & File Scope:** Links an active `VSP-XX` claim `#NNN`, modifies only allowed files, and avoids the Maintainer Active Queue.
2. **Safety & Visual Integrity:** Keeps `VESPER_WAIT_RESIDENT=textures`, indirect clamping, and barrier dependencies intact with clean visuals.
3. **Reproducible Benchmarks:** For GPU/CPU/RAM PRs, includes native 1440p Before vs. After metrics (`p50`, `p95`, `p99`, `>100 ms %`, `Peak Priv RAM`) on identical hardware and duration.
4. **Build & Test Proof:** `cargo xtask policy`, `cargo xtask test-fast`, `cargo test -p xtask --locked`, `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`, and `cargo test --workspace --locked -- --test-threads=1` are all clean.
5. **Clean-Room Compliance:** Zero proprietary assets, screenshots, keys, or third-party studio/franchise/executable names.
6. **Code Correctness:** No duplicated logic, sound `unsafe` blocks (`// SAFETY:` comments documented), and no new bottlenecks.

*Rubber-stamp "+1 / LGTM" approvals without substantive review comments will be dismissed.*

---

## 4. Mandatory Local Commands & Asset Policy

Install the pre-commit policy hook once after cloning:

```powershell
cargo xtask install-hooks
```

Run before opening or updating any PR:

```powershell
cargo xtask policy
cargo xtask test-fast
cargo test -p xtask --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked -- --test-threads=1
```

Never commit executables, decrypted assets, keys, dumps, screenshots, or third-party franchise/studio names ([Asset Policy](docs/asset-policy.md)).
