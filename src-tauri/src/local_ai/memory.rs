//! The memory safeguard: the built-in local AI never loads a model that
//! doesn't fit this computer's free memory, and stops one that leaves the
//! computer short while it runs. Added after a benchmark run froze the test
//! laptop (2026-12-28); see docs/smart-setup-design.md, section 3a.
//!
//! Pure: the fit rule, the context fallback and the watchdog's decision are
//! all tested without loading anything.

use super::catalog::BuiltInModel;
use crate::hardware::FreeMemory;
use serde::{Deserialize, Serialize};
use specta::Type;

/// What must stay free for Windows and everything else, after the model.
pub const SPARE_MB: u64 = 4 * 1024;
/// The watchdog stops the model below this much free memory...
pub const LOW_MB: u64 = 2 * 1024;
/// ...if it stays that low this many checks in a row (every 5 s: 15 s).
pub const LOW_CHECKS: u32 = 3;
pub const CHECK_EVERY_SECS: u64 = 5;
/// The smallest context Kusema falls back to.
pub const MIN_CONTEXT: u32 = 8_192;

/// Whether `model` fits at `ctx` with the spare left over: in physical
/// memory (the file is read into memory, its context and buffers on top),
/// and in commit headroom (only the private part counts there: with
/// `--no-repack` the weights stay a read-only view of the file, which
/// Windows can drop under pressure instead of running out).
pub fn fits(model: &BuiltInModel, ctx: u32, free: FreeMemory) -> bool {
    let need = model.memory_at(ctx);
    let private = need.saturating_sub(model.size_mb());
    free.ram_free_mb >= need + SPARE_MB && free.commit_free_mb >= private + SPARE_MB
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Fit {
    /// Load it at this context.
    Fits { context: u32 },
    /// It doesn't fit even at the smallest context.
    TooBig {
        /// Free memory it needs, spare included.
        need_mb: u64,
        free_mb: u64,
    },
}

/// The context to load `model` at for a request of `wanted` tokens: the
/// smallest step that holds it, or if that doesn't fit, the largest
/// smaller step that does (down to 8k: the request is then split by the
/// caller). Refuses if not even 8k fits.
pub fn choose_context(model: &BuiltInModel, wanted: u32, free: FreeMemory) -> Fit {
    let steps: Vec<u32> = model.context_steps().collect();
    let target = steps
        .iter()
        .copied()
        .find(|&s| s >= wanted)
        .unwrap_or(model.max_context);
    for ctx in steps.iter().rev().copied().filter(|&s| s <= target) {
        if ctx < MIN_CONTEXT {
            break;
        }
        if fits(model, ctx, free) {
            return Fit::Fits { context: ctx };
        }
    }
    let need = model.memory_at(MIN_CONTEXT);
    let private = need.saturating_sub(model.size_mb());
    // Report whichever kind of memory is short: physical for nearly
    // everyone; commit only with a tiny page file.
    let (need_mb, free_mb) = if free.ram_free_mb < need + SPARE_MB {
        (need + SPARE_MB, free.ram_free_mb)
    } else {
        (private + SPARE_MB, free.commit_free_mb)
    };
    Fit::TooBig { need_mb, free_mb }
}

/// GB for a message: need rounded up, free rounded down, so the gap is
/// never understated.
pub fn gb_up(mb: u64) -> u64 {
    mb.div_ceil(1024)
}
pub fn gb_down(mb: u64) -> u64 {
    mb / 1024
}

/// The watchdog's count of low readings in a row.
#[derive(Default)]
pub struct Watchdog {
    low: u32,
}

impl Watchdog {
    /// One reading. True when the model must be stopped now.
    pub fn check(&mut self, free: FreeMemory) -> bool {
        if free.ram_free_mb < LOW_MB {
            self.low += 1;
        } else {
            self.low = 0;
        }
        self.low >= LOW_CHECKS
    }
}

/// Plain English, for logs and as the error text where no translation is
/// shown. The app shows these translated (local-ai-memory event).
pub fn refused_message(need_mb: u64, free_mb: u64) -> String {
    format!(
        "This AI model needs about {} GB of free memory, and this computer has {} GB free right now. \
Close some programs and try again, or choose a smaller model in Settings → AI Provider.",
        gb_up(need_mb),
        gb_down(free_mb)
    )
}

pub const STOPPED_MESSAGE: &str =
    "Kusema stopped the AI model because this computer was running low on memory. \
Your work is safe. Close some programs and try again, or choose a smaller model.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_ai::catalog::{model, MINISTRAL_8B, QWEN_35B, QWEN_4B, QWEN_9B};

    fn free(ram_gb: f64, commit_gb: f64) -> FreeMemory {
        FreeMemory {
            ram_free_mb: (ram_gb * 1024.0) as u64,
            commit_free_mb: (commit_gb * 1024.0) as u64,
        }
    }

    #[test]
    fn fits_only_with_four_gb_to_spare() {
        let m = model(QWEN_4B).unwrap();
        // 4B at 16k needs 5,430 MB: 9,526 MB free is the edge.
        let edge = FreeMemory {
            ram_free_mb: 5_430 + SPARE_MB,
            commit_free_mb: 20_000,
        };
        assert!(fits(m, 16_384, edge));
        assert!(!fits(
            m,
            16_384,
            FreeMemory {
                ram_free_mb: edge.ram_free_mb - 1,
                ..edge
            }
        ));
        // Commit counts only the private part: 5,430 - file.
        let private = 5_430 - m.size_mb();
        assert!(fits(
            m,
            16_384,
            FreeMemory {
                ram_free_mb: 20_000,
                commit_free_mb: private + SPARE_MB
            }
        ));
        assert!(!fits(
            m,
            16_384,
            FreeMemory {
                ram_free_mb: 20_000,
                commit_free_mb: private + SPARE_MB - 1
            }
        ));
    }

    #[test]
    fn the_context_falls_back_before_refusing() {
        let m = model(QWEN_9B).unwrap();
        // Plenty: a whole meeting gets 64k.
        assert_eq!(
            choose_context(m, 40_000, free(20.0, 20.0)),
            Fit::Fits { context: 65_536 }
        );
        // A short request gets the smallest step that holds it.
        assert_eq!(
            choose_context(m, 3_000, free(20.0, 20.0)),
            Fit::Fits { context: 8_192 }
        );
        // 13.5 GB free: 64k (10.2 + 4) doesn't fit; 32k (9.2 + 4) does.
        assert_eq!(
            choose_context(m, 60_000, free(13.5, 20.0)),
            Fit::Fits { context: 32_768 }
        );
        // 6 GB free: not even 8k. The message says 13 GB and 6 GB.
        match choose_context(m, 8_000, free(6.0, 20.0)) {
            Fit::TooBig { need_mb, free_mb } => {
                assert_eq!(gb_up(need_mb), 13);
                assert_eq!(gb_down(free_mb), 6);
                assert_eq!(
                    refused_message(need_mb, free_mb),
                    "This AI model needs about 13 GB of free memory, and this computer has 6 GB free right now. \
Close some programs and try again, or choose a smaller model in Settings → AI Provider."
                );
            }
            fit => panic!("{fit:?}"),
        }
    }

    #[test]
    fn the_freeze_cannot_happen_again() {
        // The test laptop at the freeze: about 13 GB free, 13 GB commit.
        let laptop = free(13.0, 13.2);
        assert!(matches!(
            choose_context(model(QWEN_35B).unwrap(), 16_384, laptop),
            Fit::TooBig { .. }
        ));
        // The 4B still fits there, even at 64k. Ministral doesn't (8k needs
        // 9.4 + 4 GB); with 14 GB free it gets 8k, not the 32k asked for.
        assert!(matches!(
            choose_context(model(QWEN_4B).unwrap(), 65_536, laptop),
            Fit::Fits { context: 65_536 }
        ));
        assert!(matches!(
            choose_context(model(MINISTRAL_8B).unwrap(), 32_768, laptop),
            Fit::TooBig { .. }
        ));
        assert_eq!(
            choose_context(model(MINISTRAL_8B).unwrap(), 32_768, free(14.0, 14.0)),
            Fit::Fits { context: 8_192 }
        );
        // A commit-starved computer is refused on commit, and says so.
        match choose_context(model(QWEN_4B).unwrap(), 8_192, free(30.0, 3.0)) {
            Fit::TooBig { free_mb, .. } => assert_eq!(gb_down(free_mb), 3),
            fit => panic!("{fit:?}"),
        }
    }

    #[test]
    fn the_watchdog_waits_fifteen_seconds() {
        let mut dog = Watchdog::default();
        assert!(!dog.check(free(1.5, 10.0)));
        assert!(!dog.check(free(1.5, 10.0)));
        // A recovery resets the count.
        assert!(!dog.check(free(3.0, 10.0)));
        assert!(!dog.check(free(1.9, 10.0)));
        assert!(!dog.check(free(1.9, 10.0)));
        assert!(dog.check(free(1.9, 10.0)));
    }
}
