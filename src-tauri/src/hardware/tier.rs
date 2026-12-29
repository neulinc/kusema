//! The four hardware tiers smart setup recommends by. Pure: tested without a
//! computer to match.

use super::HardwareInfo;
use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// A graphics card with at least 8 GB of its own that Vulkan can use.
    Gpu,
    /// 16 GB or more and 8 threads, with AVX2.
    Strong,
    /// 12 GB or more and 4 threads, with AVX2.
    Standard,
    /// Anything else.
    Basic,
}

/// Windows reports a little less than the installed memory (some is
/// reserved for the hardware), so "16 GB" is anything from 15 GB.
const GB_16: u64 = 15 * 1024;
const GB_12: u64 = 11 * 1024 + 512;
const GB_8: u64 = 7 * 1024 + 512;
const GPU_MB: u64 = 8 * 1024 - 256;

/// First match wins.
pub fn tier_for(info: &HardwareInfo) -> Tier {
    if info.gpu_usable && info.gpu_dedicated_mb >= GPU_MB && info.ram_total_mb >= GB_8 {
        Tier::Gpu
    } else if info.ram_total_mb >= GB_16 && info.threads >= 8 && info.avx2 {
        Tier::Strong
    } else if info.ram_total_mb >= GB_12 && info.threads >= 4 && info.avx2 {
        Tier::Standard
    } else {
        Tier::Basic
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computer(ram_gb: f64, threads: u32, avx2: bool, gpu_mb: u64, usable: bool) -> HardwareInfo {
        HardwareInfo {
            ram_total_mb: (ram_gb * 1024.0) as u64,
            ram_free_mb: 0,
            commit_free_mb: 0,
            threads,
            avx2,
            cpu_name: String::new(),
            gpu_name: None,
            gpu_dedicated_mb: gpu_mb,
            gpu_usable: usable,
            disk_free_mb: 0,
            battery: false,
            on_battery: false,
            simulated: false,
        }
    }

    #[test]
    fn tiers_at_their_edges() {
        // The test laptop: 27.9 GB, 12 threads, a 4 GB card.
        assert_eq!(
            tier_for(&computer(27.9, 12, true, 4096, true)),
            Tier::Strong
        );
        // An 8 GB card that Vulkan lists.
        assert_eq!(tier_for(&computer(16.0, 8, true, 8192, true)), Tier::Gpu);
        // ...but not if Vulkan can't use it, or with too little memory.
        assert_eq!(
            tier_for(&computer(16.0, 8, true, 8192, false)),
            Tier::Strong
        );
        assert_eq!(tier_for(&computer(6.0, 8, true, 8192, true)), Tier::Basic);
        // A "16 GB" laptop reports 15.8.
        assert_eq!(tier_for(&computer(15.8, 8, true, 0, false)), Tier::Strong);
        assert_eq!(tier_for(&computer(15.8, 6, true, 0, false)), Tier::Standard);
        assert_eq!(tier_for(&computer(11.8, 4, true, 0, false)), Tier::Standard);
        assert_eq!(tier_for(&computer(11.0, 8, true, 0, false)), Tier::Basic);
        assert_eq!(tier_for(&computer(32.0, 16, false, 0, false)), Tier::Basic);
        assert_eq!(tier_for(&computer(12.0, 2, true, 0, false)), Tier::Basic);
    }
}
