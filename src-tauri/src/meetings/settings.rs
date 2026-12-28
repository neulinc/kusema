//! Kusema Meetings: the user's settings for meetings (models, AI, templates),
//! kept in the app settings under `meetings`. Custom templates are meeting
//! content and live in the encrypted meetings database instead.

use serde::{Deserialize, Serialize};
use specta::Type;

/// The higher-accuracy model for the pass after a meeting: Whisper
/// large-v3-turbo, from Kusema's own mirror with a pinned SHA-256 (see the
/// `turbo` entry in `managers/model.rs`).
pub const ACCURACY_MODEL: &str = "turbo";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
#[serde(default)]
pub struct MeetingSettings {
    /// Speech model for live meeting transcripts. None: the dictation
    /// model.
    pub model: Option<String>,
    /// Re-transcribe both streams with a larger model after the meeting.
    /// None: on when this computer can handle it.
    pub accuracy_pass: Option<bool>,
    pub accuracy_model: String,
    /// The user said yes to downloading the accuracy model. Until then the
    /// pass asks first; it never downloads on its own.
    pub accuracy_download_approved: bool,
    /// Translate meeting speech to English. Dictation's own setting never
    /// applies to meetings.
    pub translate_to_english: bool,
    /// AI for notes and questions. None: automatic (AI on this computer
    /// first).
    pub ai_provider_id: Option<String>,
    /// Overrides the provider's model for meetings.
    pub ai_model: Option<String>,
    /// The context window of the local AI's model, in tokens: notes and
    /// questions are cut to fit it.
    pub local_context_tokens: u32,
    /// Template for new meetings' notes: a built-in id, or `custom:<id>`.
    pub default_template: String,
    /// Billable time is rounded up to this many minutes (6 = 0.1 hour);
    /// 0: not rounded.
    pub billing_increment_minutes: u32,
}

impl Default for MeetingSettings {
    fn default() -> Self {
        Self {
            model: None,
            accuracy_pass: None,
            accuracy_model: ACCURACY_MODEL.to_string(),
            accuracy_download_approved: false,
            translate_to_english: false,
            ai_provider_id: None,
            ai_model: None,
            local_context_tokens: 4096,
            default_template: "general".to_string(),
            billing_increment_minutes: 6,
        }
    }
}

/// What the accuracy pass needs from the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Hardware {
    pub memory_gb: u32,
    pub logical_cores: u32,
    /// The largest GPU's memory, if transcription can use a GPU (0 when
    /// the GPU doesn't report it).
    pub gpu_memory_mb: Option<u32>,
}

impl Hardware {
    /// Whether the pass is on by default: a GPU with room for the model, or
    /// a fast CPU with plenty of memory (it runs after the meeting, so a CPU
    /// only needs to finish in reasonable time).
    pub fn handles_accuracy_pass(&self) -> bool {
        if self.memory_gb < 8 {
            return false;
        }
        match self.gpu_memory_mb {
            // Unreported memory: integrated or unknown; the CPU rule decides.
            Some(mb) if mb >= 3_000 => true,
            _ => self.memory_gb >= 16 && self.logical_cores >= 8,
        }
    }

    pub fn detect(gpu_memory_mb: Vec<usize>) -> Self {
        Self {
            memory_gb: total_memory_gb(),
            logical_cores: std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(1),
            gpu_memory_mb: gpu_memory_mb.into_iter().max().map(|mb| mb as u32),
        }
    }
}

#[cfg(windows)]
fn total_memory_gb() -> u32 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is a valid MEMORYSTATUSEX with its length set.
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
        ((status.ullTotalPhys + (1 << 29)) >> 30) as u32
    } else {
        0
    }
}

#[cfg(not(windows))]
fn total_memory_gb() -> u32 {
    // /proc/meminfo on Linux; elsewhere unknown (the pass stays opt-in).
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map(|kb| ((kb + (1 << 19)) >> 20) as u32)
        .unwrap_or(0)
}

/// Whether the accuracy pass runs: the user's choice, or the hardware's.
pub fn accuracy_pass_on(settings: &MeetingSettings, hardware: &Hardware) -> bool {
    settings
        .accuracy_pass
        .unwrap_or_else(|| hardware.handles_accuracy_pass())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accuracy_pass_defaults_by_hardware() {
        let gpu = Hardware {
            memory_gb: 16,
            logical_cores: 4,
            gpu_memory_mb: Some(6_000),
        };
        let fast_cpu = Hardware {
            memory_gb: 32,
            logical_cores: 12,
            gpu_memory_mb: None,
        };
        let small = Hardware {
            memory_gb: 8,
            logical_cores: 4,
            gpu_memory_mb: Some(0),
        };
        let tiny = Hardware {
            memory_gb: 4,
            logical_cores: 8,
            gpu_memory_mb: Some(8_000),
        };
        assert!(gpu.handles_accuracy_pass());
        assert!(fast_cpu.handles_accuracy_pass());
        assert!(!small.handles_accuracy_pass());
        assert!(!tiny.handles_accuracy_pass());

        let auto = MeetingSettings::default();
        assert!(accuracy_pass_on(&auto, &gpu));
        assert!(!accuracy_pass_on(&auto, &small));
        let off = MeetingSettings {
            accuracy_pass: Some(false),
            ..Default::default()
        };
        assert!(!accuracy_pass_on(&off, &gpu));
        let on = MeetingSettings {
            accuracy_pass: Some(true),
            ..Default::default()
        };
        assert!(accuracy_pass_on(&on, &small));
    }

    #[test]
    fn old_settings_files_get_the_defaults() {
        let s: MeetingSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, MeetingSettings::default());
        assert_eq!(s.accuracy_model, ACCURACY_MODEL);
        assert_eq!(s.billing_increment_minutes, 6);
    }
}
