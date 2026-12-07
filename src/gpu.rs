// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Graphics cards: detection (with nvidia-smi, which comes with the driver) and
//! choice of the device for the models. CUDA support lives in a separate build
//! of the executable, `scandaglio-cuda` (feature "cuda"), because it links to
//! the CUDA libraries and would not start where they are missing: `scandaglio`
//! stays CPU-only and runs everywhere. If the card or the build is missing, the
//! CPU is used.

use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;

/// Name of the CUDA build, next to the executable.
pub const CUDA_EXE: &str = "scandaglio-cuda";

#[derive(Serialize, Clone, Debug)]
pub struct Gpu {
    pub index: u32,
    pub name: String,
    pub total_mb: u64,
    pub free_mb: u64,
    pub util: u32,
}

/// The NVIDIA cards present (empty if there are none or the driver is missing).
pub fn detect() -> Vec<Gpu> {
    let Ok(out) = Command::new("nvidia-smi")
        .args(["--query-gpu=index,name,memory.total,memory.free,utilization.gpu", "--format=csv,noheader,nounits"])
        .output()
    else {
        return vec![];
    };
    if !out.status.success() {
        return vec![];
    }
    String::from_utf8_lossy(&out.stdout).lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<Gpu> {
    let f: Vec<&str> = line.split(',').map(str::trim).collect();
    if f.len() < 5 {
        return None;
    }
    Some(Gpu { index: f[0].parse().ok()?, name: f[1].to_string(), total_mb: f[2].parse().ok()?, free_mb: f[3].parse().ok()?, util: f[4].parse().unwrap_or(0) })
}

/// The CUDA build next to the executable, if present.
pub fn cuda_exe() -> Option<PathBuf> {
    let p = crate::config::exe_dir()?.join(CUDA_EXE);
    p.is_file().then_some(p)
}

/// Where the vector computation runs, and why.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// On card `index`, with batches of `batch` pages.
    Gpu { index: u32, name: String, batch: usize },
    /// On the CPU; the reason is a catalog key (admin.gpu.why_*).
    Cpu { why: &'static str },
}

/// Batch size suited to the free memory: about 25 MB per page in an e5-small batch at 128 tokens, with margin.
fn batch_for(free_mb: u64) -> usize {
    ((free_mb.saturating_sub(512)) / 25).clamp(8, 256) as usize
}

/// Decides based on the configuration ([gpu]), the cards and the CUDA build.
pub fn plan(gpus: &[Gpu], cuda_available: bool) -> Plan {
    let cfg = crate::config::current();
    let g = &cfg.gpu;
    match g.mode.as_str() {
        "cpu" => return Plan::Cpu { why: "why_off" },
        "auto" | "gpu" => {}
        _ => return Plan::Cpu { why: "why_off" },
    }
    let Some(card) = gpus.iter().find(|c| c.index == g.device).or_else(|| (g.mode == "auto").then(|| gpus.iter().max_by_key(|c| c.free_mb)).flatten()) else {
        return Plan::Cpu { why: if gpus.is_empty() { "why_none" } else { "why_no_device" } };
    };
    if !cuda_available {
        return Plan::Cpu { why: "why_no_cuda" };
    }
    if card.free_mb < g.min_free_mb {
        return Plan::Cpu { why: "why_memory" };
    }
    Plan::Gpu { index: card.index, name: card.name.clone(), batch: batch_for(card.free_mb) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_and_choice() {
        let g = parse_line("0, Quadro RTX 3000, 6144, 3897, 6").unwrap();
        assert_eq!((g.index, g.name.as_str(), g.total_mb, g.free_mb), (0, "Quadro RTX 3000", 6144, 3897));
        assert_eq!(plan(&[], true), Plan::Cpu { why: "why_none" });
        assert_eq!(plan(std::slice::from_ref(&g), false), Plan::Cpu { why: "why_no_cuda" });
        assert!(matches!(plan(&[g], true), Plan::Gpu { index: 0, batch: 135, .. }));
    }
}
