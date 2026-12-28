// Portions adapted from SpeakoFlow (https://github.com/AbhishekBarali/SpeakoFlow, commit 5a79218e), Copyright (c) 2026 Abhishek Barali, MIT License.

//! Kusema Meetings: one live meeting, from Start to a final transcript.
//!
//! Three threads, so capture never waits on anything:
//! - the streams (devices, or injected audio) send samples into a channel;
//! - the **ingest** thread stores every sample (encrypted), feeds the level
//!   meter, and cuts each stream into chunks at pauses (Silero, through
//!   Kusema's long-form chunker), queueing each chunk as a job in the
//!   database;
//! - the **worker** transcribes jobs in order, reading their audio back from
//!   the encrypted store, and stores each text in the same transaction that
//!   removes its job.
//!
//! Transcript is never dropped. If transcription falls behind, jobs wait
//! (in the database, their audio on disk) and the UI shows "Catching up…".
//! After Stop, the rest is transcribed from the stored audio before the
//! meeting is marked complete. After a crash, recovery re-cuts whatever audio
//! had not been queued and finishes the same way.
//!
//! Stop order: capture ends at the instant of Stop (nothing that arrives
//! after it is kept) and the UI is told at once; then the audio captured
//! before Stop is stored, the chunkers flush their buffered tail into jobs
//! (so the last word is transcribed), and the worker drains and is joined.

use anyhow::{anyhow, Result};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::audio_store::{AudioVault, StreamWriter, BLOCK};
use super::level::{EchoDetector, LevelMeter};
use super::source::{MeetingAudioSource, StreamEvent};
use super::store::{MeetingStore, NewText};
use super::types::*;
use crate::audio_toolkit::chunking::{ChunkLimits, Chunker};
use crate::audio_toolkit::vad::{SpeechScorer, VadFrame, VoiceActivityDetector};

/// Levels go out no faster than this.
const LEVEL_INTERVAL: Duration = Duration::from_millis(66);
const STATE_INTERVAL: Duration = Duration::from_millis(500);
/// How often the captured length is saved, for recovery.
const DURATION_SAVE_INTERVAL: Duration = Duration::from_secs(5);
/// Waiting audio, beyond the chunk being transcribed, that counts as behind.
const CATCHING_UP_MS: i64 = 20_000;
/// Tries per job in one run before it is left for "Finish transcript".
const MAX_ATTEMPTS_PER_RUN: u32 = 3;
const HEADPHONES_TIP_KEY: &str = "headphones_tip_shown";
/// Audio is handed to the chunker half a second at a time: it re-plans its
/// cuts on every push, so fewer, larger pushes cost far less.
const CHUNKER_FEED: usize = (RATE / 2) as usize;

/// Turns audio into text. The app's is the transcription manager.
pub trait Transcriber: Send + Sync + 'static {
    /// Starts loading the model, so the first chunk doesn't wait for it.
    fn warm_up(&self) {}
    /// Keeps the model loaded from Start until the transcript is final.
    fn hold(&self, _held: bool) {}
    /// The speech in a chunk, with the silence around and inside it cut
    /// out; `None` when there is none. Silence never reaches the model:
    /// given seconds of it (the other side talking), models make up words.
    fn speech(&self, audio: Vec<f32>) -> Result<Option<Speech>> {
        Ok(Some(Speech {
            start: 0,
            end: audio.len(),
            audio,
        }))
    }
    fn transcribe(&self, audio: Vec<f32>) -> Result<String>;
}

/// What `Transcriber::speech` found.
pub struct Speech {
    /// Where the speech starts and ends in the chunk, in samples, so the
    /// segment's times are the speech's rather than the chunk's.
    pub start: usize,
    pub end: usize,
    /// The speech alone.
    pub audio: Vec<f32>,
}

/// Where a meeting reports to. The app's sends Tauri events.
pub trait MeetingEvents: Send + Sync + 'static {
    fn state(&self, state: &MeetingState);
    fn levels(&self, levels: MeetingLevels);
    fn segment(&self, segment: &MeetingSegment);
    /// Capture ended.
    fn ended(&self, meeting_id: i64, reason: MeetingEndReason);
    /// The transcript is final (`complete`), or some audio couldn't be
    /// transcribed and waits for "Finish transcript".
    fn finished(&self, meeting_id: i64, complete: bool);
}

pub type ScorerFactory = Arc<dyn Fn() -> Result<Box<dyn SpeechScorer>> + Send + Sync>;

/// Everything a meeting needs, shared by live meetings and recovery.
#[derive(Clone)]
pub struct MeetingContext {
    pub store: MeetingStore,
    pub vault: AudioVault,
    pub transcriber: Arc<dyn Transcriber>,
    pub events: Arc<dyn MeetingEvents>,
    pub make_scorer: ScorerFactory,
    /// Days to keep audio once the transcript is final (0: delete it).
    pub retention_days: Arc<dyn Fn() -> u32 + Send + Sync>,
    pub chunk_limits: ChunkLimits,
    pub now_ms: Arc<dyn Fn() -> i64 + Send + Sync>,
    /// Whether a complete meeting gets the accuracy pass: then its audio is
    /// kept (and retention waits) until the pass is done.
    pub accuracy_pass: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl MeetingContext {
    pub(crate) fn chunker(&self) -> Chunker {
        let make = Arc::clone(&self.make_scorer);
        Chunker::with_limits(Box::new(move || make()), self.chunk_limits)
    }
}

/// Less speech than this in a chunk (a cough, a click) isn't sent.
const MIN_SPEECH_SAMPLES: usize = (RATE / 4) as usize;

/// Runs a (smoothed) voice detector over a chunk: the speech it keeps, and
/// where that speech starts and ends.
pub fn speech_in(vad: &mut dyn VoiceActivityDetector, audio: &[f32]) -> Result<Option<Speech>> {
    let frame = vad.frame_samples();
    let mut kept = Vec::new();
    let mut span: Option<(usize, usize)> = None;
    // The partial last frame too, zero padded: at Stop it holds the very
    // end of the last word.
    let mut padded = vec![0.0; frame];
    for (i, chunk) in audio.chunks(frame).enumerate() {
        let chunk = if chunk.len() == frame {
            chunk
        } else {
            padded[..chunk.len()].copy_from_slice(chunk);
            padded.as_slice()
        };
        if let VadFrame::Speech(speech) = vad.push_frame(chunk)? {
            let end = ((i + 1) * frame).min(audio.len());
            // A detector with pre-roll hands back earlier frames too.
            let start = end.saturating_sub(speech.len());
            span = Some(match span {
                Some((first, _)) => (first, end),
                None => (start, end),
            });
            kept.extend_from_slice(speech);
        }
    }
    Ok(match span {
        Some((start, end)) if kept.len() >= MIN_SPEECH_SAMPLES => Some(Speech {
            start,
            end,
            audio: kept,
        }),
        _ => None,
    })
}

/* ─────────────────────────── job queue ─────────────────────────── */

#[derive(Default)]
struct QueueState {
    jobs: VecDeque<MeetingJob>,
    /// The job being transcribed, for the backlog.
    current: Option<MeetingJob>,
    closed: bool,
}

/// Jobs for the worker. Only job descriptions are held in memory; their
/// audio is read from the encrypted store when its turn comes, so a long
/// backlog costs no memory.
#[derive(Default)]
struct JobQueue {
    state: Mutex<QueueState>,
    ready: Condvar,
}

impl JobQueue {
    fn push(&self, job: MeetingJob) {
        self.state.lock().unwrap().jobs.push_back(job);
        self.ready.notify_one();
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.ready.notify_all();
    }

    /// The next job; none once closed and empty.
    fn next(&self) -> Option<MeetingJob> {
        let mut state = self.state.lock().unwrap();
        loop {
            if let Some(job) = state.jobs.pop_front() {
                state.current = Some(job);
                return Some(job);
            }
            state.current = None;
            if state.closed {
                return None;
            }
            state = self.ready.wait(state).unwrap();
        }
    }

    /// Audio waiting, beyond the job in progress, in milliseconds.
    fn backlog_ms(&self) -> i64 {
        let state = self.state.lock().unwrap();
        state.jobs.iter().map(MeetingJob::duration_ms).sum()
    }
}

/// Transcribes jobs until the queue closes. Returns whether every job was
/// done.
fn run_worker(ctx: &MeetingContext, queue: &JobQueue) -> bool {
    let mut all_done = true;
    let mut attempts: std::collections::HashMap<i64, u32> = Default::default();
    while let Some(job) = queue.next() {
        match transcribe_job(ctx, &job) {
            Ok(()) => {}
            Err(e) => {
                let n = attempts.entry(job.id).or_default();
                *n += 1;
                let _ = ctx.store.note_attempt(job.id);
                log::warn!(
                    "Meeting {}: transcribing {}-{} ms of {} failed (try {n}): {e:#}",
                    job.meeting_id,
                    job.start_ms(),
                    job.end_ms(),
                    job.source.as_db_str()
                );
                if *n < MAX_ATTEMPTS_PER_RUN {
                    std::thread::sleep(Duration::from_millis(500));
                    queue.push(job);
                } else {
                    // Kept in the database with its audio: nothing is lost,
                    // and "Finish transcript" tries again.
                    all_done = false;
                }
            }
        }
    }
    all_done
}

fn transcribe_job(ctx: &MeetingContext, job: &MeetingJob) -> Result<()> {
    let audio =
        ctx.vault
            .read_range(job.meeting_id, job.source, job.start_sample, job.end_sample)?;
    let Some(speech) = ctx.transcriber.speech(audio)? else {
        // Nothing said on this stream here: done, with no segment.
        ctx.store.commit_job(job, None)?;
        return Ok(());
    };
    let spoken = MeetingJob {
        start_sample: job.start_sample + speech.start as u64,
        end_sample: (job.start_sample + speech.end as u64).min(job.end_sample),
        ..*job
    };
    let text = ctx.transcriber.transcribe(speech.audio)?;
    if let Some(segment) = ctx.store.commit_job(&spoken, Some(NewText(&text)))? {
        ctx.events.segment(&segment);
    }
    Ok(())
}

/// After the last job: complete the meeting (and handle its audio), or
/// leave it interrupted for "Finish transcript". Returns whether complete.
fn finalize(ctx: &MeetingContext, meeting_id: i64) -> Result<bool> {
    if !ctx.store.complete_if_transcribed(meeting_id)? {
        ctx.store
            .set_status(meeting_id, MeetingStatus::Interrupted)?;
        return Ok(false);
    }
    if (ctx.accuracy_pass)() {
        // The audio stays for the pass; retention applies after it.
        ctx.store
            .set_accuracy(meeting_id, AccuracyStatus::Pending)?;
        return Ok(true);
    }
    apply_retention(ctx, meeting_id)?;
    Ok(true)
}

/// Deletes the audio of a complete meeting, or compresses it and keeps it
/// for the chosen number of days.
pub fn apply_retention(ctx: &MeetingContext, meeting_id: i64) -> Result<()> {
    let days = (ctx.retention_days)();
    if days == 0 {
        ctx.vault.delete_meeting(meeting_id)?;
        ctx.store.set_audio_kept_until(meeting_id, None)?;
    } else {
        ctx.vault.compress_meeting(meeting_id)?;
        let until = (ctx.now_ms)() + days as i64 * 24 * 3600 * 1000;
        ctx.store.set_audio_kept_until(meeting_id, Some(until))?;
    }
    Ok(())
}

/* ─────────────────────────── live session ─────────────────────────── */

/// A meeting being recorded. Dropping it doesn't stop it: call `stop`.
pub struct MeetingSession {
    pub meeting_id: i64,
    control: Sender<StreamEvent>,
    stopping: Arc<AtomicBool>,
    captured: Arc<(Mutex<bool>, Condvar)>,
    /// Detached in the app (the meeting finishes on its own); joined in tests.
    #[cfg_attr(not(test), allow(dead_code))]
    ingest: Option<JoinHandle<()>>,
}

/// The ingest thread's own sentinel: everything before it has arrived.
const STOP_MARK: &str = "\u{0}stop";

impl MeetingSession {
    /// Starts the streams, then the meeting. Fails (and creates nothing) if
    /// the microphone can't start.
    pub fn start(
        ctx: MeetingContext,
        mut source: Box<dyn MeetingAudioSource>,
        title: &str,
    ) -> Result<Self> {
        ctx.transcriber.hold(true);
        ctx.transcriber.warm_up();
        let (tx, rx) = std::sync::mpsc::channel();
        let system = match source.start(tx.clone()) {
            Ok(system) => system,
            Err(e) => {
                ctx.transcriber.hold(false);
                return Err(e);
            }
        };
        let started_at = (ctx.now_ms)();
        let meeting_id = match ctx.store.create_meeting(title, started_at, system.is_ok()) {
            Ok(id) => id,
            Err(e) => {
                source.stop();
                ctx.transcriber.hold(false);
                return Err(e);
            }
        };
        log::info!(
            "Meeting {meeting_id} started{}",
            if system.is_ok() {
                ""
            } else {
                " (microphone only)"
            }
        );

        let stopping = Arc::new(AtomicBool::new(false));
        let captured = Arc::new((Mutex::new(false), Condvar::new()));
        let ingest = {
            let ctx = ctx.clone();
            let stopping = Arc::clone(&stopping);
            let captured = Arc::clone(&captured);
            std::thread::Builder::new()
                .name("meeting-ingest".into())
                .spawn(move || {
                    let mut ingest = match Ingest::new(ctx.clone(), meeting_id, system) {
                        Ok(ingest) => ingest,
                        Err(e) => {
                            log::error!("Meeting {meeting_id} couldn't store audio: {e:#}");
                            source.stop();
                            let _ = ctx.store.set_status(meeting_id, MeetingStatus::Interrupted);
                            ctx.transcriber.hold(false);
                            ctx.events.ended(meeting_id, MeetingEndReason::Stopped);
                            ctx.events.finished(meeting_id, false);
                            mark_captured(&captured);
                            return;
                        }
                    };
                    ingest.run(rx, source, &stopping, &captured);
                })?
        };
        Ok(Self {
            meeting_id,
            control: tx,
            stopping,
            captured,
            ingest: Some(ingest),
        })
    }

    /// Asks the meeting to stop. Returns at once; capture ends, then the
    /// transcript is finished in the background.
    pub fn stop(&self) {
        if !self.stopping.swap(true, Ordering::AcqRel) {
            let _ = self.control.send(StreamEvent::Failed {
                source: SpeakerSource::Mic,
                error: STOP_MARK.into(),
            });
        }
    }

    /// Stops and waits up to `timeout` for capture to end and all audio to
    /// be stored (the app is quitting). Transcription left over finishes
    /// next time, through recovery.
    pub fn stop_before_exit(&self, timeout: Duration) -> bool {
        self.stop();
        let (lock, cv) = &*self.captured;
        let guard = lock.lock().unwrap();
        let (guard, _) = cv
            .wait_timeout_while(guard, timeout, |done| !*done)
            .unwrap();
        *guard
    }

    /// Waits for the whole meeting, transcript included (tests).
    #[cfg(test)]
    pub fn join(mut self) {
        if let Some(handle) = self.ingest.take() {
            let _ = handle.join();
        }
    }
}

fn mark_captured(captured: &(Mutex<bool>, Condvar)) {
    *captured.0.lock().unwrap() = true;
    captured.1.notify_all();
}

struct Ingest {
    ctx: MeetingContext,
    meeting_id: i64,
    writers: [StreamWriter; 2],
    chunkers: [Option<Chunker>; 2],
    /// Where each stream's chunker started on the timeline.
    chunked: [u64; 2],
    /// Audio waiting to go to each chunker.
    feed: [Vec<f32>; 2],
    meter: LevelMeter,
    echo: EchoDetector,
    tip_shown: bool,
    state: MeetingState,
    queue: Arc<JobQueue>,
    worker: Option<JoinHandle<bool>>,
    storage_failed: bool,
}

impl Ingest {
    fn new(ctx: MeetingContext, meeting_id: i64, system: Result<(), String>) -> Result<Self> {
        let writers = [
            ctx.vault.writer(meeting_id, SpeakerSource::Mic)?,
            ctx.vault.writer(meeting_id, SpeakerSource::System)?,
        ];
        let queue = Arc::new(JobQueue::default());
        let worker = {
            let ctx = ctx.clone();
            let queue = Arc::clone(&queue);
            std::thread::Builder::new()
                .name("meeting-transcribe".into())
                .spawn(move || run_worker(&ctx, &queue))?
        };
        let tip_shown = ctx.store.meta(HEADPHONES_TIP_KEY).ok().flatten().is_some();
        let state = MeetingState {
            meeting_id: Some(meeting_id),
            status: Some(MeetingStatus::Recording),
            system_audio: system.is_ok(),
            system_audio_error: system.err(),
            ..Default::default()
        };
        Ok(Self {
            chunkers: [Some(ctx.chunker()), Some(ctx.chunker())],
            ctx,
            meeting_id,
            writers,
            chunked: [0, 0],
            feed: [Vec::new(), Vec::new()],
            meter: LevelMeter::default(),
            echo: EchoDetector::default(),
            tip_shown,
            state,
            queue,
            worker: Some(worker),
            storage_failed: false,
        })
    }

    fn run(
        &mut self,
        rx: Receiver<StreamEvent>,
        mut source: Box<dyn MeetingAudioSource>,
        stopping: &AtomicBool,
        captured: &(Mutex<bool>, Condvar),
    ) {
        self.ctx.events.state(&self.state);
        let mut last_levels = Instant::now();
        let mut last_state = Instant::now();
        let mut last_duration = Instant::now();
        let mut reason = MeetingEndReason::Stopped;
        let mut stopped_by_user = false;
        loop {
            match rx.recv_timeout(Duration::from_millis(33)) {
                Ok(StreamEvent::Failed { error, .. }) if error == STOP_MARK => {
                    stopped_by_user = true;
                    break;
                }
                Ok(StreamEvent::Failed {
                    source: SpeakerSource::Mic,
                    error,
                }) => {
                    log::error!(
                        "Meeting {}: the microphone failed: {error}",
                        self.meeting_id
                    );
                    reason = MeetingEndReason::MicrophoneFailed;
                    stopping.store(true, Ordering::Release);
                    break;
                }
                Ok(event) => self.handle(event),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if last_levels.elapsed() >= LEVEL_INTERVAL {
                last_levels = Instant::now();
                self.ctx.events.levels(self.meter.levels());
            }
            if last_state.elapsed() >= STATE_INTERVAL {
                last_state = Instant::now();
                self.publish_state();
            }
            if last_duration.elapsed() >= DURATION_SAVE_INTERVAL {
                last_duration = Instant::now();
                let _ = self
                    .ctx
                    .store
                    .set_duration(self.meeting_id, self.duration_ms());
            }
        }

        // Stop the streams; everything they sent is already in the channel.
        source.stop();
        let mut after_stop = 0usize;
        while let Ok(event) = rx.try_recv() {
            match event {
                StreamEvent::Failed { .. } => {}
                // Sent after Stop was pressed: not part of the meeting.
                StreamEvent::Audio { samples, .. } if stopped_by_user => {
                    after_stop += samples.len();
                }
                event => self.handle(event),
            }
        }
        if after_stop > 0 {
            log::debug!(
                "Meeting {}: {} ms of audio after Stop not kept",
                self.meeting_id,
                samples_to_ms(after_stop as u64)
            );
        }
        self.end_capture(reason);
        // The audio captured before Stop: its buffered tail goes through the
        // chunkers (and so the detector and the model) like the rest.
        for source in SpeakerSource::BOTH {
            self.flush_stream(source);
        }
        mark_captured(captured);

        // The rest of the transcript, from the stored audio.
        self.queue.close();
        let all_done = self
            .worker
            .take()
            .map(|w| w.join().unwrap_or(false))
            .unwrap_or(false);
        let complete = if all_done {
            finalize(&self.ctx, self.meeting_id).unwrap_or_else(|e| {
                // Its audio stays; the startup sweep deletes it if due.
                log::error!("Meeting {}: finishing failed: {e:#}", self.meeting_id);
                false
            })
        } else {
            let _ = self
                .ctx
                .store
                .set_status(self.meeting_id, MeetingStatus::Interrupted);
            false
        };
        self.ctx.transcriber.hold(false);
        self.state.status = Some(if complete {
            MeetingStatus::Complete
        } else {
            MeetingStatus::Interrupted
        });
        self.state.catching_up = false;
        self.state.backlog_ms = 0;
        self.ctx.events.state(&self.state);
        self.ctx.events.finished(self.meeting_id, complete);
        log::info!(
            "Meeting {} {}",
            self.meeting_id,
            if complete {
                "complete"
            } else {
                "left unfinished; its audio is kept"
            }
        );
    }

    fn duration_ms(&self) -> i64 {
        samples_to_ms(self.writers[0].len().max(self.writers[1].len()))
    }

    fn publish_state(&mut self) {
        let backlog = self.queue.backlog_ms();
        self.state.elapsed_ms = samples_to_ms(self.writers[0].len());
        self.state.backlog_ms = backlog;
        self.state.catching_up = backlog > CATCHING_UP_MS;
        self.ctx.events.state(&self.state);
    }

    fn handle(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Audio { source, samples } => self.audio(source, &samples),
            StreamEvent::SystemDeviceChanged => {
                log::info!("Meeting {}: output device changed", self.meeting_id);
                self.state.device_changed = true;
                self.publish_state();
                // The notice shows once per change; the UI hides it.
                self.state.device_changed = false;
            }
            StreamEvent::Failed {
                source: SpeakerSource::System,
                error,
            } => {
                log::warn!(
                    "Meeting {}: system audio lost, continuing with the microphone: {error}",
                    self.meeting_id
                );
                self.flush_stream(SpeakerSource::System);
                self.chunkers[1] = None;
                self.meter.silence(SpeakerSource::System);
                self.state.system_audio = false;
                self.state.system_audio_error = Some(error);
                let _ = self.ctx.store.set_system_audio(self.meeting_id, false);
                self.publish_state();
            }
            StreamEvent::Failed { .. } => {}
        }
    }

    fn audio(&mut self, source: SpeakerSource, samples: &[f32]) {
        let i = source.index();
        if source == SpeakerSource::System && self.chunkers[1].is_none() {
            // Arrived after system audio was given up: ignore.
            return;
        }
        if let Err(e) = self.writers[i].append(samples) {
            self.storage_error(e);
        }
        self.meter.push(source, samples);
        if !self.tip_shown && self.echo.push(source, samples) {
            self.tip_shown = true;
            self.state.headphones_tip = true;
            let _ = self.ctx.store.set_meta(HEADPHONES_TIP_KEY, "1");
            self.publish_state();
        }
        self.feed[i].extend_from_slice(samples);
        if self.feed[i].len() < CHUNKER_FEED {
            return;
        }
        let pcm = std::mem::take(&mut self.feed[i]);
        let Some(chunker) = self.chunkers[i].as_mut() else {
            return;
        };
        let chunks = chunker.push(pcm);
        self.queue_chunks(source, chunks);
    }

    fn queue_chunks(&mut self, source: SpeakerSource, chunks: Vec<Vec<f32>>) {
        if chunks.is_empty() {
            return;
        }
        let i = source.index();
        // The worker reads a job's audio from disk: save it first.
        if let Err(e) = self.writers[i].save() {
            self.storage_error(e);
        }
        for chunk in chunks {
            let start = self.chunked[i];
            let end = start + chunk.len() as u64;
            self.chunked[i] = end;
            match self.ctx.store.add_job(self.meeting_id, source, start, end) {
                Ok(job) => self.queue.push(job),
                Err(e) => {
                    // The audio is stored; recovery re-cuts from the last
                    // queued position, so this stretch isn't lost either.
                    log::error!("Meeting {}: couldn't queue a chunk: {e:#}", self.meeting_id);
                }
            }
        }
    }

    fn flush_stream(&mut self, source: SpeakerSource) {
        let i = source.index();
        if let Err(e) = self.writers[i].save() {
            self.storage_error(e);
        }
        let pcm = std::mem::take(&mut self.feed[i]);
        if let Some(chunker) = self.chunkers[i].as_mut() {
            let mut chunks = chunker.push(pcm);
            chunks.extend(chunker.finish());
            self.queue_chunks(source, chunks);
        }
    }

    fn storage_error(&mut self, e: anyhow::Error) {
        if !self.storage_failed {
            log::error!("Meeting {}: couldn't save audio: {e:#}", self.meeting_id);
            self.storage_failed = true;
            self.state.storage_error = Some(e.to_string());
            self.publish_state();
        }
    }

    /// Capture is over: records it and tells the UI (the recording
    /// indicator goes off) before any of the remaining work.
    fn end_capture(&mut self, reason: MeetingEndReason) {
        let duration = self.duration_ms();
        if let Err(e) =
            self.ctx
                .store
                .finish_capture(self.meeting_id, (self.ctx.now_ms)(), duration)
        {
            log::error!("Meeting {}: {e:#}", self.meeting_id);
        }
        self.meter = LevelMeter::default();
        self.ctx.events.levels(self.meter.levels());
        self.state.status = Some(MeetingStatus::Processing);
        self.state.elapsed_ms = duration;
        self.publish_state();
        self.ctx.events.ended(self.meeting_id, reason);
        log::info!(
            "Meeting {}: capture ended ({reason:?}), {} s",
            self.meeting_id,
            duration / 1000
        );
    }
}

/* ─────────────────────────── recovery ─────────────────────────── */

/// Finishes an interrupted meeting from its stored audio: re-cuts whatever
/// was never queued, transcribes every waiting job, then completes it.
/// Returns whether it is complete.
pub fn finish_interrupted(ctx: &MeetingContext, meeting_id: i64) -> Result<bool> {
    let meeting = ctx
        .store
        .get_meeting(meeting_id)?
        .ok_or_else(|| anyhow!("no meeting {meeting_id}"))?;
    if matches!(meeting.status, MeetingStatus::Recording) {
        return Err(anyhow!("meeting {meeting_id} is recording"));
    }
    ctx.transcriber.hold(true);
    ctx.transcriber.warm_up();
    let result = (|| {
        ctx.store
            .set_status(meeting_id, MeetingStatus::Processing)?;
        let mut longest = 0;
        for source in SpeakerSource::BOTH {
            let len = ctx.vault.stream_len(meeting_id, source)?;
            longest = longest.max(len);
            let from = ctx.store.chunked_until(meeting_id, source)?;
            if len <= from {
                continue;
            }
            log::info!(
                "Meeting {meeting_id}: re-cutting {} s of {} audio",
                (len - from) / RATE,
                source.as_db_str()
            );
            let mut chunker = ctx.chunker();
            let mut chunks = Vec::new();
            let mut at = from;
            while at < len {
                let end = (at + BLOCK).min(len);
                chunks.extend(chunker.push(ctx.vault.read_range(meeting_id, source, at, end)?));
                at = end;
            }
            chunks.extend(chunker.finish());
            let mut start = from;
            for chunk in chunks {
                let end = start + chunk.len() as u64;
                ctx.store.add_job(meeting_id, source, start, end)?;
                start = end;
            }
        }
        ctx.store.set_duration(meeting_id, samples_to_ms(longest))?;
        let queue = JobQueue::default();
        for job in ctx.store.pending_jobs(meeting_id)? {
            queue.push(job);
        }
        queue.close();
        let all_done = run_worker(ctx, &queue);
        if !all_done {
            ctx.store
                .set_status(meeting_id, MeetingStatus::Interrupted)?;
            return Ok(false);
        }
        finalize(ctx, meeting_id)
    })();
    ctx.transcriber.hold(false);
    if result.is_err() {
        let _ = ctx.store.set_status(meeting_id, MeetingStatus::Interrupted);
    }
    let complete = *result.as_ref().unwrap_or(&false);
    ctx.events.finished(meeting_id, complete);
    result
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
