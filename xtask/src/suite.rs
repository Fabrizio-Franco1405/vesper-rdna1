//! Fast, surgical test suite runner for Vesper (`cargo xtask test-fast`).
//!
//! Skips slow PE fixture builds (`hle-probe`), `replay_big`, `title_dlls`, and
//! unrelated crates so developers and agents get sub-15s verification of
//! asset policy, switch hygiene, shader codegen invariants, and GPU host logic.

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, bail};

use crate::policy;

fn run_cargo(root: &Path, label: &str, args: &[&str]) -> Result<()> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    println!("\n==> [{label}] cargo {}", args.join(" "));
    let started = Instant::now();
    let status = Command::new(&cargo)
        .args(args)
        .current_dir(root)
        .status()
        .with_context(|| format!("running {label}"))?;
    if !status.success() {
        bail!("{label} failed with status {status}");
    }
    println!("<== [{label}] ok in {:.2}s", started.elapsed().as_secs_f64());
    Ok(())
}

pub fn run(root: &Path, gpu: bool) -> Result<()> {
    let total = Instant::now();

    println!("==> [policy] checking asset policy and 640 KiB file-size cap");
    policy::run(root, false)?;

    run_cargo(root, "xtask", &["test", "--locked", "-p", "xtask"])?;

    run_cargo(
        root,
        "vesper-hle::xmem",
        &["test", "--locked", "--lib", "-p", "vesper-hle", "xmem"],
    )?;

    // Run targeted pure-Rust shader unit tests (fast ~1-2s once built).
    run_cargo(
        root,
        "vesper-shader::unit",
        &[
            "test",
            "--locked",
            "--lib",
            "-p",
            "vesper-shader",
            "--",
            "opt::tests",
            "container::tests::psv0_mesh_info",
            "lower_opts::tests",
            "no_hit_stub_emits_zero_memory_or_fault_views",
            "fast_bvh_box32_straddle_guard_distinguishes_on_and_off",
        ],
    )?;

    // Run targeted pure-Rust GPU/host unit tests across v0.5.0 subsystems.
    run_cargo(
        root,
        "vesper-gpu::unit",
        &[
            "test",
            "--locked",
            "--lib",
            "-p",
            "vesper-gpu",
            "--",
            "host::config::",
            "host::reaper::",
            "host::heat::",
            "descriptor::bits::",
            "pipeline::tests",
            "ambient::tests::roles",
            "lightprobe::tests::roles",
            "host::rec::tests::merge_global",
            "list::tests::buffer_barrier_desc",
            "list::thin::tests::barrier_groups_round_trip",
            "draw::tests::buffer_sweep_part_spans",
            "draw::tests::pending_indirect_merge",
        ],
    )?;

    if gpu {
        run_cargo(
            root,
            "vesper-shader::gpu",
            &[
                "test",
                "--locked",
                "--lib",
                "-p",
                "vesper-shader",
                "--",
                "size_tests",
                "waterfall_tests",
                "rdna_wave32",
                "lds_accumulator",
                "narrow_barrier",
                "bindless_skip",
                "transmission_volumetrics",
            ],
        )?;

        run_cargo(
            root,
            "vesper-gpu::gpu",
            &[
                "test",
                "--locked",
                "--lib",
                "-p",
                "vesper-gpu",
                "--",
                "mesh_records_are_launched",
                "coalesces_enhanced_global_and_buffer_barriers",
                "the_passes_build",
                "hw_gpu_inplace_private_and_section_coherency",
            ],
        )?;
    }

    println!(
        "\n==> v0.5.0 test-fast complete ({}) in {:.2}s",
        if gpu { "cpu+gpu" } else { "cpu-only" },
        total.elapsed().as_secs_f64()
    );
    Ok(())
}
