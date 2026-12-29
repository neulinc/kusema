//! Kusema smart setup: what this computer can do. Read once for setup's
//! "Checking your computer" screen and the recommendation, and again before
//! every built-in local AI load (free memory changes with what's open).
//!
//! Behind [`HardwareProbe`], a platform interface: the Windows version reads
//! everything without WMI (well under a second); other platforms read what
//! they can and leave the rest at "unknown" until the Linux beta adds its own.
//! Nothing here is sent anywhere.

mod tier;
#[cfg(windows)]
mod windows;

pub use tier::{tier_for, Tier};

use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::Path;

/// One reading of the computer. Megabytes throughout (1 MB = 1,048,576 bytes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct HardwareInfo {
    pub ram_total_mb: u64,
    /// Physical memory free right now (Windows' "available").
    pub ram_free_mb: u64,
    /// Commit headroom right now: how much more memory programs may take
    /// before Windows runs out of virtual memory.
    pub commit_free_mb: u64,
    pub threads: u32,
    pub avx2: bool,
    /// For the summary only.
    pub cpu_name: String,
    /// The graphics card with the most memory of its own, if any.
    pub gpu_name: Option<String>,
    /// That card's own memory; 0 for integrated graphics or none.
    pub gpu_dedicated_mb: u64,
    /// The speech engine's Vulkan list has a GPU with at least that memory:
    /// the GPU tier needs both readings to agree.
    pub gpu_usable: bool,
    /// Free space on the drive that holds the models folder.
    pub disk_free_mb: u64,
    pub battery: bool,
    pub on_battery: bool,
    /// A debug override stands in for the real reading (never in release).
    pub simulated: bool,
}

/// Memory free right now, for the built-in local AI's fit check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct FreeMemory {
    pub ram_free_mb: u64,
    pub commit_free_mb: u64,
}

/// The platform interface.
pub trait HardwareProbe: Send + Sync {
    /// Everything but `gpu_usable`, which the caller sets from the speech
    /// engine's Vulkan list.
    fn read(&self, models_dir: &Path) -> HardwareInfo;
    /// Just the free memory: cheap, called every few seconds by the local
    /// AI's watchdog.
    fn free_memory(&self) -> FreeMemory;
}

/// This platform's probe, or the debug override.
pub fn probe() -> Box<dyn HardwareProbe> {
    #[cfg(debug_assertions)]
    if let Some(simulated) = Simulated::from_env() {
        return Box::new(simulated);
    }
    platform_probe()
}

#[cfg(windows)]
fn platform_probe() -> Box<dyn HardwareProbe> {
    Box::new(windows::WindowsProbe)
}

#[cfg(not(windows))]
fn platform_probe() -> Box<dyn HardwareProbe> {
    Box::new(BasicProbe)
}

/// Until the Linux beta's own probe: memory from /proc/meminfo where there
/// is one, threads from the standard library, the rest unknown.
#[cfg(not(windows))]
struct BasicProbe;

#[cfg(not(windows))]
impl BasicProbe {
    fn meminfo(field: &str) -> u64 {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with(field))
                    .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
            })
            .map(|kb| kb / 1024)
            .unwrap_or(0)
    }
}

#[cfg(not(windows))]
impl HardwareProbe for BasicProbe {
    fn read(&self, _models_dir: &Path) -> HardwareInfo {
        let free = self.free_memory();
        HardwareInfo {
            ram_total_mb: Self::meminfo("MemTotal:"),
            ram_free_mb: free.ram_free_mb,
            commit_free_mb: free.commit_free_mb,
            threads: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1),
            avx2: cpu_has_avx2(),
            cpu_name: String::new(),
            gpu_name: None,
            gpu_dedicated_mb: 0,
            gpu_usable: false,
            disk_free_mb: 0,
            battery: false,
            on_battery: false,
            simulated: false,
        }
    }

    fn free_memory(&self) -> FreeMemory {
        let available = Self::meminfo("MemAvailable:");
        FreeMemory {
            ram_free_mb: available,
            commit_free_mb: available + Self::meminfo("SwapFree:"),
        }
    }
}

/// AVX2, which the CPU builds of llama.cpp want for useful speed.
pub fn cpu_has_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2")
    }
    // ARM computers have NEON instead, which serves the same purpose.
    #[cfg(not(target_arch = "x86_64"))]
    {
        true
    }
}

/// Debug builds: `KUSEMA_DEBUG_HARDWARE=basic|standard|strong|gpu|big`
/// stands in for the reading, so every tier can be tried on one computer.
/// Free memory is never simulated upwards: the local AI's fit check uses the
/// smaller of the simulated and the real figure, so an override can't make
/// Kusema load a model this computer can't hold.
#[cfg(debug_assertions)]
struct Simulated {
    info: HardwareInfo,
    real: Box<dyn HardwareProbe>,
}

#[cfg(debug_assertions)]
impl Simulated {
    fn from_env() -> Option<Self> {
        let name = std::env::var("KUSEMA_DEBUG_HARDWARE").ok()?;
        let info = simulated_info(name.trim())?;
        log::info!("Hardware check: simulating a '{}' computer", name.trim());
        Some(Self {
            info,
            real: platform_probe(),
        })
    }
}

/// A made-up computer for each tier (and `big`, a 64 GB workstation).
#[cfg(debug_assertions)]
pub(crate) fn simulated_info(name: &str) -> Option<HardwareInfo> {
    let base = HardwareInfo {
        ram_total_mb: 8 * 1024,
        ram_free_mb: 4 * 1024,
        commit_free_mb: 6 * 1024,
        threads: 4,
        avx2: true,
        cpu_name: "Simulated processor".into(),
        gpu_name: None,
        gpu_dedicated_mb: 0,
        gpu_usable: false,
        disk_free_mb: 120 * 1024,
        battery: true,
        on_battery: false,
        simulated: true,
    };
    let gb = |n: u64| n * 1024;
    Some(match name {
        "basic" => base,
        "standard" => HardwareInfo {
            ram_total_mb: gb(12),
            ram_free_mb: gb(7),
            commit_free_mb: gb(9),
            threads: 8,
            ..base
        },
        // Standard (6 threads) with room for the 4B right now.
        "standard16" => HardwareInfo {
            ram_total_mb: gb(16),
            ram_free_mb: gb(11),
            commit_free_mb: gb(13),
            threads: 6,
            ..base
        },
        "strong" => HardwareInfo {
            ram_total_mb: gb(28),
            ram_free_mb: gb(16),
            commit_free_mb: gb(14),
            threads: 12,
            ..base
        },
        "gpu" => HardwareInfo {
            ram_total_mb: gb(32),
            ram_free_mb: gb(20),
            commit_free_mb: gb(24),
            threads: 16,
            gpu_name: Some("Simulated graphics card".into()),
            gpu_dedicated_mb: gb(8),
            gpu_usable: true,
            battery: false,
            ..base
        },
        "big" => HardwareInfo {
            ram_total_mb: gb(64),
            ram_free_mb: gb(48),
            commit_free_mb: gb(56),
            threads: 16,
            battery: false,
            ..base
        },
        _ => return None,
    })
}

#[cfg(debug_assertions)]
impl HardwareProbe for Simulated {
    fn read(&self, _models_dir: &Path) -> HardwareInfo {
        let mut info = self.info.clone();
        let real = self.real.free_memory();
        info.ram_free_mb = info.ram_free_mb.min(real.ram_free_mb);
        info.commit_free_mb = info.commit_free_mb.min(real.commit_free_mb);
        info
    }

    fn free_memory(&self) -> FreeMemory {
        let real = self.real.free_memory();
        FreeMemory {
            ram_free_mb: self.info.ram_free_mb.min(real.ram_free_mb),
            commit_free_mb: self.info.commit_free_mb.min(real.commit_free_mb),
        }
    }
}

/// The GPU tier needs the speech engine's Vulkan list to show a GPU with at
/// least the dedicated memory DXGI reported (within 10%: drivers round).
pub fn vulkan_agrees(dedicated_mb: u64, vulkan_gpus_mb: &[usize]) -> bool {
    dedicated_mb > 0
        && vulkan_gpus_mb
            .iter()
            .any(|&mb| mb as u64 * 10 >= dedicated_mb * 9)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gpu_must_be_in_the_vulkan_list_too() {
        assert!(vulkan_agrees(8192, &[0, 8100]));
        assert!(!vulkan_agrees(8192, &[4096]));
        assert!(!vulkan_agrees(8192, &[]));
        assert!(!vulkan_agrees(0, &[8192]));
    }

    #[test]
    fn every_simulated_computer_is_its_tier() {
        for (name, tier) in [
            ("basic", Tier::Basic),
            ("standard", Tier::Standard),
            ("strong", Tier::Strong),
            ("gpu", Tier::Gpu),
            ("big", Tier::Strong),
        ] {
            let info = simulated_info(name).unwrap();
            assert!(info.simulated);
            assert_eq!(tier_for(&info), tier, "{name}");
        }
        assert!(simulated_info("huge").is_none());
    }
}
