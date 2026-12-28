//! Kusema Meetings: the accuracy pass. After a meeting's live transcript is
//! final, both streams are transcribed again from the stored (encrypted)
//! audio with a larger model, and the new transcript replaces the live one
//! in one transaction. The live transcript shows until then, and the audio
//! is kept until the pass is done; then the retention setting applies.
//!
//! If the pass fails, the live transcript stays, and the audio is kept for
//! a day (or the retention time, if longer) so it can be tried again.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use specta::Type;

use super::audio_store::BLOCK;
use super::session::{apply_retention, MeetingContext, Transcriber};
use super::types::*;

/// How a pass is going.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case", tag = "stage")]
pub enum AccuracyProgress {
    /// The model is downloading (percent).
    Downloading {
        percent: u32,
    },
    /// Transcribing chunk `done + 1` of `total`.
    Transcribing {
        done: u32,
        total: u32,
    },
    Done,
    Failed {
        error: String,
    },
}

/// Hours audio is kept after a failed pass when retention would delete it
/// at once, so "Try again" has something to work from.
const KEEP_AFTER_FAILURE_MS: i64 = 24 * 3600 * 1000;

/// Runs the pass for one complete meeting with `transcriber` (the larger
/// model). Replaces the transcript, then applies retention. On failure,
/// marks it failed and keeps the audio for a day.
pub fn run_pass(
    ctx: &MeetingContext,
    meeting_id: i64,
    transcriber: &dyn Transcriber,
    progress: &mut dyn FnMut(AccuracyProgress),
) -> Result<()> {
    let result = transcribe_again(ctx, meeting_id, transcriber, progress);
    match &result {
        Ok(segments) => {
            ctx.store.replace_segments(meeting_id, segments)?;
            ctx.store.set_accuracy(meeting_id, AccuracyStatus::Done)?;
            apply_retention(ctx, meeting_id)?;
            log::info!(
                "Meeting {meeting_id}: accuracy pass done, {} segments",
                segments.len()
            );
            progress(AccuracyProgress::Done);
            Ok(())
        }
        Err(e) => {
            log::warn!("Meeting {meeting_id}: accuracy pass failed: {e:#}");
            ctx.store.set_accuracy(meeting_id, AccuracyStatus::Failed)?;
            keep_after_failure(ctx, meeting_id)?;
            progress(AccuracyProgress::Failed {
                error: format!("{e:#}"),
            });
            result.map(|_| ())
        }
    }
}

/// Retention as usual, but at least a day of audio.
pub fn keep_after_failure(ctx: &MeetingContext, meeting_id: i64) -> Result<()> {
    if (ctx.retention_days)() > 0 {
        return apply_retention(ctx, meeting_id);
    }
    ctx.vault.compress_meeting(meeting_id)?;
    ctx.store
        .set_audio_kept_until(meeting_id, Some((ctx.now_ms)() + KEEP_AFTER_FAILURE_MS))?;
    Ok(())
}

/// The whole transcript again, from the stored audio: each stream re-cut
/// at pauses, silence cut out, each chunk transcribed.
fn transcribe_again(
    ctx: &MeetingContext,
    meeting_id: i64,
    transcriber: &dyn Transcriber,
    progress: &mut dyn FnMut(AccuracyProgress),
) -> Result<Vec<NewSegment>> {
    // Cut both streams first, so progress has a total.
    let mut chunks: Vec<(SpeakerSource, u64, u64)> = Vec::new();
    for source in SpeakerSource::BOTH {
        let len = ctx.vault.stream_len(meeting_id, source)?;
        let mut chunker = ctx.chunker();
        let mut start = 0u64;
        let mut at = 0u64;
        let mut record = |chunk_len: usize, start: &mut u64| {
            let end = *start + chunk_len as u64;
            chunks.push((source, *start, end));
            *start = end;
        };
        while at < len {
            let end = (at + BLOCK).min(len);
            for chunk in chunker.push(ctx.vault.read_range(meeting_id, source, at, end)?) {
                record(chunk.len(), &mut start);
            }
            at = end;
        }
        for chunk in chunker.finish() {
            record(chunk.len(), &mut start);
        }
    }
    let total = chunks.len() as u32;
    let mut segments = Vec::new();
    for (done, (source, start, end)) in chunks.into_iter().enumerate() {
        progress(AccuracyProgress::Transcribing {
            done: done as u32,
            total,
        });
        let audio = ctx.vault.read_range(meeting_id, source, start, end)?;
        let Some(speech) = transcriber.speech(audio)? else {
            continue;
        };
        let text = transcriber.transcribe(speech.audio)?;
        if text.trim().is_empty() {
            continue;
        }
        let from = start + speech.start as u64;
        let to = (start + speech.end as u64).min(end);
        segments.push(NewSegment {
            source,
            start_ms: samples_to_ms(from),
            end_ms: samples_to_ms(to),
            text,
        });
    }
    segments.sort_by_key(|s| (s.start_ms, s.source.index()));
    Ok(segments)
}
