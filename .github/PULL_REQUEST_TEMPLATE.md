## Summary

- **Claimed Task ID:** `VSP-__` (linked Task Claim issue: `#___`)
- **What this PR changes:**

## AI Assistance Disclosure

- [ ] No AI coding tools were used
- [ ] AI coding tools were used (specify model/tool and what you manually verified):

## Benchmark Comparison (Required for perf / GPU / memory changes)

Hardware (CPU / RAM / GPU / Driver) & `scripts\launch.cmd` profile:

| Metric | Before (`main`) | After (this PR) |
|---|---:|---:|
| p50 FPS / ms | | |
| p95 Frame Time (ms) | | |
| p99 ms (1% Low FPS) | | |
| Frames >100 ms (%) | | |
| Max >100 ms Streak (s) | | |
| Peak Private RAM (MB) | | |

## Mandatory Verification Checklist

- [ ] Diff obeys `AGENTS.md`, stays inside claimed `VSP-XX` files, and avoids the Maintainer Active Queue (`ROADMAP.md`)
- [ ] `cargo xtask policy` and `cargo test -p xtask --locked` pass cleanly
- [ ] `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` passes with 0 warnings
- [ ] `cargo xtask test-fast` and `cargo test --workspace --locked -- --test-threads=1` pass
- [ ] Safety gates remain enabled (`VESPER_WAIT_RESIDENT=textures`, indirect clamping intact) and steady-state visuals are verified clean
- [ ] Contains zero proprietary assets, keys, dumps, screenshots, or third-party studio/franchise names
- [ ] Ready for **3 independent peer reviews** (`peer-review-gate`) before maintainer review
