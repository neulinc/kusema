//! Kusema Meetings: the accuracy pass. After a meeting's live transcript is
//! final, both streams are transcribed again from the stored (encrypted)
//! audio with a larger model, and the new transcript replaces the live one
//! in one transaction. The live transcript shows until then, and the audio
//! is kept until the pass is done; then the retention setting applies.
//!
//! If the pass fails, the live transcript stays, and the audio is kept for
//! a day (or the retention time, if longer) so it can be tried again.
//!
//! The pass never makes a stretch worse than the live transcript: where its
//! text shares almost no words with the live text for the same stretch (a
//! larger model can derail, for instance on a long vocabulary prompt), or
//! where it hears nothing the live transcript heard, the live text stays.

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
    /// The model isn't downloaded and the user hasn't allowed it yet:
    /// ask "Download the accuracy model?" (size in MB).
    NeedsDownload {
        size_mb: u64,
    },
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

/// Below this share of the live words found again, a chunk's new text is
/// taken for a derailed model and the live text stays. A real correction
/// keeps most words (about 0.8 in tests); derailed output keeps almost none.
const MIN_SHARED_WORDS: f32 = 0.3;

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
    let live = ctx.store.all_segments(meeting_id)?;
    let mut segments = Vec::new();
    let mut kept_live = 0usize;
    for (done, (source, start, end)) in chunks.into_iter().enumerate() {
        progress(AccuracyProgress::Transcribing {
            done: done as u32,
            total,
        });
        // The live segments of this stretch: those whose middle falls in it
        // (chunks cover the stream end to end, so each has exactly one).
        let (from_ms, to_ms) = (samples_to_ms(start), samples_to_ms(end));
        let live_here: Vec<&MeetingSegment> = live
            .iter()
            .filter(|s| {
                s.source == source && (from_ms..to_ms).contains(&((s.start_ms + s.end_ms) / 2))
            })
            .collect();
        let audio = ctx.vault.read_range(meeting_id, source, start, end)?;
        let new = match transcriber.speech(audio)? {
            Some(speech) => {
                let text = transcriber.transcribe(speech.audio)?;
                let from = start + speech.start as u64;
                let to = (start + speech.end as u64).min(end);
                Some(NewSegment {
                    source,
                    start_ms: samples_to_ms(from),
                    end_ms: samples_to_ms(to),
                    text,
                })
            }
            None => None,
        };
        let live_text: Vec<&str> = live_here.iter().map(|s| s.text.as_str()).collect();
        match new {
            Some(seg) if better_or_same(&seg.text, &live_text.join(" ")) => {
                if !seg.text.trim().is_empty() {
                    segments.push(seg);
                }
            }
            _ => {
                if !live_here.is_empty() {
                    kept_live += 1;
                }
                segments.extend(live_here.iter().map(|s| NewSegment {
                    source: s.source,
                    start_ms: s.start_ms,
                    end_ms: s.end_ms,
                    text: s.text.clone(),
                }));
            }
        }
    }
    if kept_live > 0 {
        log::warn!(
            "Meeting {meeting_id}: accuracy pass kept the live text for {kept_live} of {total} stretches"
        );
    }
    segments.sort_by_key(|s| (s.start_ms, s.source.index()));
    Ok(segments)
}

/// Whether the pass's `new` text may replace `live` for the same stretch:
/// always when there was no live text, otherwise only when it finds enough
/// of the live words again (an empty `new` never replaces live text).
pub fn better_or_same(new: &str, live: &str) -> bool {
    let live_words = words(live);
    if live_words.is_empty() {
        return true;
    }
    let new_words: std::collections::HashSet<String> = words(new).into_iter().collect();
    if new_words.is_empty() {
        return false;
    }
    let found = live_words.iter().filter(|w| new_words.contains(*w)).count();
    found as f32 / live_words.len() as f32 >= MIN_SHARED_WORDS
}

/// Lowercase words, punctuation dropped.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}
