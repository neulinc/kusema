// Portions adapted from SpeakoFlow (https://github.com/AbhishekBarali/SpeakoFlow, commit 5a79218e), Copyright (c) 2026 Abhishek Barali, MIT License.

//! Kusema Meetings: the shared types.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::audio_toolkit::constants::WHISPER_SAMPLE_RATE;

/// Samples per second of every meeting stream.
pub const RATE: u64 = WHISPER_SAMPLE_RATE as u64;

/// Which device a stretch of audio came from. The two streams are never
/// mixed: the microphone is the user ("You"), the computer's output is
/// everyone else on the call ("Others"). That is a fact of the device, not a
/// guess, and it is lost the moment the streams are summed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum SpeakerSource {
    Mic,
    System,
}

impl SpeakerSource {
    pub const BOTH: [SpeakerSource; 2] = [SpeakerSource::Mic, SpeakerSource::System];

    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Mic => "mic",
            Self::System => "system",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "mic" => Self::Mic,
            _ => Self::System,
        }
    }

    /// The speaker a segment gets until diarization (a later stage) splits
    /// "Others" into people.
    pub fn default_speaker_key(self) -> &'static str {
        match self {
            Self::Mic => "me",
            Self::System => "them",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Mic => 0,
            Self::System => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum MeetingStatus {
    /// Capturing now.
    Recording,
    /// Stopped; the rest of the transcript is being made from the stored audio.
    Processing,
    Complete,
    /// Kusema stopped (a crash, a power cut) or transcription couldn't finish.
    /// The audio is kept; "Finish transcript" completes it.
    Interrupted,
}

impl MeetingStatus {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Processing => "processing",
            Self::Complete => "complete",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "recording" => Self::Recording,
            "processing" => Self::Processing,
            "interrupted" => Self::Interrupted,
            _ => Self::Complete,
        }
    }
}

/// A meeting as listed and opened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct Meeting {
    pub id: i64,
    pub title: String,
    /// Milliseconds since the epoch.
    pub started_at: i64,
    pub ended_at: Option<i64>,
    /// Audio captured, in milliseconds.
    pub duration_ms: i64,
    pub status: MeetingStatus,
    /// Whether the computer's audio ("Others") was recorded for all of it.
    pub system_audio: bool,
    /// The user's private notes.
    pub notes: String,
    pub segment_count: i64,
    /// Stretches of audio still to transcribe.
    pub pending_chunks: i64,
    /// When kept audio is deleted (ms since the epoch); none when no audio
    /// is kept.
    pub audio_kept_until: Option<i64>,
    /// Notes the AI wrote (and the user may have edited), as markdown.
    pub ai_notes: String,
    /// The template they were written with.
    pub ai_notes_template: String,
    pub ai_notes_at: Option<i64>,
    /// Template for this meeting's notes; empty: the user's default.
    pub template_id: String,
    /// The title is Kusema's (notes may replace it) until the user edits it.
    pub title_auto: bool,
    /// Notes and questions about this meeting use AI on this computer only.
    pub local_ai_only: bool,
    /// Client or matter, for a billable time entry.
    pub matter: String,
    pub accuracy: AccuracyStatus,
    pub tags: Vec<String>,
}

/// The higher-accuracy pass after a meeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum AccuracyStatus {
    /// Not run (off, or a meeting from before it existed).
    None,
    /// Waiting or running; the live transcript shows until it's done, and
    /// the audio is kept until then.
    Pending,
    /// The transcript is the higher-accuracy one.
    Done,
    /// It couldn't run (the model couldn't be downloaded, or failed); the
    /// live transcript stays.
    Failed,
    /// Waiting for the user to allow the model's download (it is never
    /// downloaded without asking). The audio is kept for a day meanwhile.
    #[serde(rename = "needs_download")]
    NeedsDownload,
}

impl AccuracyStatus {
    pub fn as_db_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pending => "pending",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::NeedsDownload => "needs_download",
        }
    }

    pub fn from_db_str(s: &str) -> Self {
        match s {
            "pending" => Self::Pending,
            "done" => Self::Done,
            "failed" => Self::Failed,
            "needs_download" => Self::NeedsDownload,
            _ => Self::None,
        }
    }
}

/// A meeting's speaker, with the name the user gave it (empty: You or
/// Others).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct MeetingSpeaker {
    pub speaker_key: String,
    pub source: SpeakerSource,
    pub display_name: String,
}

/// A segment for [`crate::meetings::store::MeetingStore::replace_segments`].
#[derive(Clone, Debug, PartialEq)]
pub struct NewSegment {
    pub source: SpeakerSource,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// One transcribed stretch of one stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct MeetingSegment {
    pub id: i64,
    pub meeting_id: i64,
    pub source: SpeakerSource,
    pub speaker_key: String,
    /// From the start of the meeting.
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PagedSegments {
    pub segments: Vec<MeetingSegment>,
    pub has_more: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PagedMeetings {
    pub meetings: Vec<Meeting>,
    pub has_more: bool,
}

/// A stretch of one stream waiting to be transcribed. Kept in the database
/// until its text is, so a backlog or a crash never loses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeetingJob {
    pub id: i64,
    pub meeting_id: i64,
    pub source: SpeakerSource,
    /// Sample positions in the stream, from the start of the meeting.
    pub start_sample: u64,
    pub end_sample: u64,
}

impl MeetingJob {
    pub fn start_ms(&self) -> i64 {
        samples_to_ms(self.start_sample)
    }
    pub fn end_ms(&self) -> i64 {
        samples_to_ms(self.end_sample)
    }
    pub fn duration_ms(&self) -> i64 {
        self.end_ms() - self.start_ms()
    }
}

pub fn samples_to_ms(samples: u64) -> i64 {
    (samples * 1000 / RATE) as i64
}

/// What the live meeting is doing, sent as `meeting-state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct MeetingState {
    pub meeting_id: Option<i64>,
    pub status: Option<MeetingStatus>,
    pub elapsed_ms: i64,
    /// System audio is being captured.
    pub system_audio: bool,
    /// Why system audio stopped or never started, for the notice.
    pub system_audio_error: Option<String>,
    /// The output device changed and system audio moved to the new one.
    pub device_changed: bool,
    /// Transcription is behind: shows "Catching up…".
    pub catching_up: bool,
    /// Audio waiting to be transcribed, in milliseconds.
    pub backlog_ms: i64,
    /// Both streams carry the same speech: suggest headphones.
    pub headphones_tip: bool,
    /// Audio couldn't be saved (disk full?).
    pub storage_error: Option<String>,
}

/// Levels for the dual meter, 0..1, sent as `meeting-level`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct MeetingLevels {
    pub mic: f32,
    pub system: f32,
}

/// Why a meeting ended, in `meeting-ended`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum MeetingEndReason {
    Stopped,
    MicrophoneFailed,
    AppExit,
}

/// Disk used by meetings, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Type)]
pub struct MeetingStorage {
    pub database_bytes: f64,
    pub audio_bytes: f64,
}
