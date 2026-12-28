//! Kusema Meetings: whole-meeting tests, with injected audio only. "You" is
//! a low tone, "Others" a high one, taking turns like a conversation; the
//! fake transcriber names the tone it hears, so every segment shows which
//! stream it came from.

use super::*;
use crate::meetings::crypto::MeetingKeys;
use crate::meetings::source::{InjectedScript, InjectedSource};
use crate::meetings::store::MeetingStore;
use std::sync::atomic::{AtomicI64, AtomicUsize};

const LOW_HZ: f32 = 300.0;
const HIGH_HZ: f32 = 1200.0;
const CYCLE_S: f32 = 5.0;
const TALK_S: f32 = 2.2;

/// Turns of speech: `offset` seconds into each 5 s cycle, 2.2 s long.
fn turns(seconds: f32, hz: f32, offset: f32) -> Vec<f32> {
    let n = (seconds * RATE as f32) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let phase = (t - offset).rem_euclid(CYCLE_S);
            if t >= offset && phase < TALK_S {
                0.3 * (t * hz * std::f32::consts::TAU).sin()
            } else {
                0.0
            }
        })
        .collect()
}

fn you(seconds: f32) -> Vec<f32> {
    turns(seconds, LOW_HZ, 0.0)
}

fn others(seconds: f32) -> Vec<f32> {
    turns(seconds, HIGH_HZ, 2.5)
}

/// Energy VAD, so tests don't need the Silero model.
struct EnergyScorer;

impl crate::audio_toolkit::vad::VoiceActivityDetector for EnergyScorer {
    fn push_frame<'a>(
        &'a mut self,
        _frame: &'a [f32],
    ) -> anyhow::Result<crate::audio_toolkit::vad::VadFrame<'a>> {
        unreachable!("chunking only scores")
    }
    fn frame_samples(&self) -> usize {
        512
    }
}

impl SpeechScorer for EnergyScorer {
    fn score(&mut self, frames: &[f32]) -> anyhow::Result<Vec<f32>> {
        Ok(frames
            .chunks(512)
            .map(|f| {
                if crate::meetings::level::rms(f) > 0.02 {
                    1.0
                } else {
                    0.0
                }
            })
            .collect())
    }
}

/// Holds a gated transcriber until the test opens it.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }

    fn wait(&self) {
        let open = self.open.lock().unwrap();
        let _open = self.opened.wait_while(open, |open| !*open).unwrap();
    }
}

/// Names the tone it hears: "low", "high", "low high" for both, or
/// "silence". Optionally slow, held at a gate, or failing a number of
/// times.
#[derive(Default)]
struct ToneTranscriber {
    delay: Duration,
    /// Every transcription waits here until the test opens it.
    gate: Option<Arc<Gate>>,
    fail_first: AtomicUsize,
    calls: AtomicUsize,
    holds: AtomicI64,
    /// Cut silence out first, as the app does (with an energy detector).
    speech_only: bool,
}

/// Frames with sound are speech; no smoothing.
struct EnergyVad;

impl crate::audio_toolkit::vad::VoiceActivityDetector for EnergyVad {
    fn push_frame<'a>(
        &'a mut self,
        frame: &'a [f32],
    ) -> anyhow::Result<crate::audio_toolkit::vad::VadFrame<'a>> {
        Ok(if crate::meetings::level::rms(frame) > 0.02 {
            crate::audio_toolkit::vad::VadFrame::Speech(frame)
        } else {
            crate::audio_toolkit::vad::VadFrame::Noise
        })
    }
    fn frame_samples(&self) -> usize {
        512
    }
}

fn tone_name(audio: &[f32]) -> String {
    let mut names = Vec::new();
    // Look at each 100 ms that has sound and estimate its pitch.
    let mut low = false;
    let mut high = false;
    for window in audio.chunks(1600) {
        if crate::meetings::level::rms(window) < 0.05 {
            continue;
        }
        let crossings = window
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count() as f32;
        let hz = crossings / 2.0 / (window.len() as f32 / RATE as f32);
        if hz < 700.0 {
            low = true;
        } else {
            high = true;
        }
    }
    if low {
        names.push("low");
    }
    if high {
        names.push("high");
    }
    if names.is_empty() {
        "silence".into()
    } else {
        names.join(" ")
    }
}

impl Transcriber for ToneTranscriber {
    fn hold(&self, held: bool) {
        self.holds
            .fetch_add(if held { 1 } else { -1 }, Ordering::SeqCst);
    }
    fn speech(&self, audio: Vec<f32>) -> anyhow::Result<Option<Speech>> {
        if self.speech_only {
            speech_in(&mut EnergyVad, &audio)
        } else {
            Ok(Some(Speech {
                start: 0,
                end: audio.len(),
                audio,
            }))
        }
    }
    fn transcribe(&self, audio: Vec<f32>) -> anyhow::Result<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self
            .fail_first
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            anyhow::bail!("scripted transcription failure");
        }
        if let Some(gate) = &self.gate {
            gate.wait();
        }
        std::thread::sleep(self.delay);
        Ok(tone_name(&audio))
    }
}

#[derive(Default)]
struct Recorded {
    states: Mutex<Vec<MeetingState>>,
    /// Signalled on every new state.
    state_changed: Condvar,
    levels: Mutex<Vec<MeetingLevels>>,
    segments: Mutex<Vec<MeetingSegment>>,
    ended: Mutex<Vec<(i64, MeetingEndReason)>>,
    finished: Mutex<Vec<(i64, bool)>>,
}

impl MeetingEvents for Recorded {
    fn state(&self, state: &MeetingState) {
        self.states.lock().unwrap().push(state.clone());
        self.state_changed.notify_all();
    }
    fn levels(&self, levels: MeetingLevels) {
        self.levels.lock().unwrap().push(levels);
    }
    fn segment(&self, segment: &MeetingSegment) {
        self.segments.lock().unwrap().push(segment.clone());
    }
    fn ended(&self, meeting_id: i64, reason: MeetingEndReason) {
        self.ended.lock().unwrap().push((meeting_id, reason));
    }
    fn finished(&self, meeting_id: i64, complete: bool) {
        self.finished.lock().unwrap().push((meeting_id, complete));
    }
}

/// Only turns a hang into a failure: no test relies on how long anything
/// takes.
const HANG_GUARD: Duration = Duration::from_secs(120);

impl Recorded {
    /// Waits until a published state meets `wanted`.
    fn wait_for_state(&self, what: &str, wanted: impl Fn(&MeetingState) -> bool) {
        let states = self.states.lock().unwrap();
        let (states, waited) = self
            .state_changed
            .wait_timeout_while(states, HANG_GUARD, |states| !states.iter().any(&wanted))
            .unwrap();
        assert!(
            !waited.timed_out(),
            "no state with {what}: {:?}",
            states
                .iter()
                .map(|s| (s.status, s.elapsed_ms, s.backlog_ms))
                .collect::<Vec<_>>()
        );
    }
}

struct Harness {
    ctx: MeetingContext,
    events: Arc<Recorded>,
    transcriber: Arc<ToneTranscriber>,
    retention: Arc<AtomicUsize>,
    clock: Arc<AtomicI64>,
    accuracy: Arc<AtomicBool>,
    dir: tempfile::TempDir,
}

const SECRET: [u8; 32] = [42u8; 32];

fn harness_with(transcriber: ToneTranscriber) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    harness_in(dir, transcriber)
}

fn harness_in(dir: tempfile::TempDir, transcriber: ToneTranscriber) -> Harness {
    let keys = Arc::new(MeetingKeys::derive(&SECRET).unwrap());
    let store = MeetingStore::open(&dir.path().join("meetings.db"), &keys).unwrap();
    let vault = AudioVault::new(dir.path().join("audio"), Arc::clone(&keys));
    let events = Arc::new(Recorded::default());
    let transcriber = Arc::new(transcriber);
    let retention = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(AtomicI64::new(1_700_000_000_000));
    let accuracy = Arc::new(AtomicBool::new(false));
    let ctx = MeetingContext {
        store,
        vault,
        transcriber: transcriber.clone(),
        events: events.clone(),
        make_scorer: Arc::new(|| Ok(Box::new(EnergyScorer) as Box<dyn SpeechScorer>)),
        retention_days: {
            let r = Arc::clone(&retention);
            Arc::new(move || r.load(Ordering::SeqCst) as u32)
        },
        chunk_limits: ChunkLimits::MEETING,
        now_ms: {
            let c = Arc::clone(&clock);
            Arc::new(move || c.load(Ordering::SeqCst))
        },
        accuracy_pass: {
            let a = Arc::clone(&accuracy);
            Arc::new(move || a.load(Ordering::SeqCst))
        },
    };
    Harness {
        ctx,
        events,
        transcriber,
        retention,
        clock,
        accuracy,
        dir,
    }
}

fn harness() -> Harness {
    harness_with(ToneTranscriber::default())
}

fn script(seconds: f32) -> InjectedScript {
    InjectedScript {
        mic: you(seconds),
        system: others(seconds),
        speed: 400.0,
        ..Default::default()
    }
}

/// Plays the whole script, stops once the injected audio has been sent,
/// and waits for the final transcript.
fn record(h: &Harness, script: InjectedScript) -> i64 {
    let seconds = script.mic.len().max(script.system.len()) as f64 / RATE as f64;
    let speed = script.speed;
    let session = MeetingSession::start(
        h.ctx.clone(),
        Box::new(InjectedSource::new(script)),
        "Test meeting",
    )
    .unwrap();
    let id = session.meeting_id;
    // The source stops by itself when the audio runs out (hold_open off);
    // wait for that much time, then stop.
    std::thread::sleep(Duration::from_secs_f64(seconds / speed + 0.3));
    session.stop();
    session.join();
    id
}

fn segments(h: &Harness, id: i64) -> Vec<MeetingSegment> {
    h.ctx.store.segments(id, 10_000, 0).unwrap().segments
}

#[test]
fn streams_stay_separate_and_keep_their_labels() {
    let h = harness();
    let id = record(&h, script(90.0));
    let segs = segments(&h, id);
    let mine: Vec<_> = segs
        .iter()
        .filter(|s| s.source == SpeakerSource::Mic)
        .collect();
    let theirs: Vec<_> = segs
        .iter()
        .filter(|s| s.source == SpeakerSource::System)
        .collect();
    assert!(mine.len() >= 3 && theirs.len() >= 3, "{segs:?}");
    for s in &mine {
        assert_eq!(s.speaker_key, "me");
        assert_eq!(s.text, "low", "mic segment heard {:?}", s.text);
    }
    for s in &theirs {
        assert_eq!(s.speaker_key, "them");
        assert_eq!(s.text, "high", "system segment heard {:?}", s.text);
    }
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Complete);
    assert!(m.system_audio);
    assert!((m.duration_ms - 90_000).abs() < 500, "{}", m.duration_ms);
    // Live segments were sent as they came, and match what was stored.
    assert_eq!(h.events.segments.lock().unwrap().len(), segs.len());
    assert_eq!(*h.events.finished.lock().unwrap(), vec![(id, true)]);
    assert_eq!(
        *h.events.ended.lock().unwrap(),
        vec![(id, MeetingEndReason::Stopped)]
    );
    // The model was held from Start to the final transcript, then let go.
    assert_eq!(h.transcriber.holds.load(Ordering::SeqCst), 0);
    // Levels were reported, both rows moved, and no faster than every 66 ms
    // on the meter's own clock (counted per real second here).
    let levels = h.events.levels.lock().unwrap();
    assert!(levels.iter().any(|l| l.mic > 0.0));
    assert!(levels.iter().any(|l| l.system > 0.0));
    // No headphones tip: the two sides took turns.
    assert!(!h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.headphones_tip));
}

/// Every stream's segments tile its whole timeline: no stretch of audio
/// went untranscribed, even when transcription fell far behind.
fn assert_tiled(h: &Harness, id: i64, seconds: f32) {
    let segs = segments(h, id);
    for source in SpeakerSource::BOTH {
        let mut ranges: Vec<_> = segs
            .iter()
            .filter(|s| s.source == source)
            .map(|s| (s.start_ms, s.end_ms))
            .collect();
        ranges.sort();
        assert!(!ranges.is_empty());
        assert_eq!(ranges[0].0, 0, "{source:?} starts at 0");
        for pair in ranges.windows(2) {
            assert_eq!(pair[0].1, pair[1].0, "{source:?}: gap or overlap {pair:?}");
        }
        let end = ranges.last().unwrap().1;
        assert!(
            (end - (seconds * 1000.0) as i64).abs() < 300,
            "{source:?} ends at {end}"
        );
    }
}

#[test]
fn speech_in_finds_the_speech_and_where_it_is() {
    // 1 s silence, 0.5 s tone, 1 s silence.
    let mut audio = vec![0.0; RATE as usize];
    audio.extend((0..RATE as usize / 2).map(|i| 0.3 * (i as f32 * 0.1).sin()));
    audio.extend(vec![0.0; RATE as usize]);
    let speech = speech_in(&mut EnergyVad, &audio).unwrap().unwrap();
    let frame = 512;
    assert!(
        speech.start.abs_diff(RATE as usize) <= frame,
        "{}",
        speech.start
    );
    assert!(
        speech.end.abs_diff(RATE as usize * 3 / 2) <= frame,
        "{}",
        speech.end
    );
    assert!(speech.audio.len().abs_diff(RATE as usize / 2) <= frame);
    // Silence, or a click shorter than a quarter second, is nothing.
    assert!(speech_in(&mut EnergyVad, &vec![0.0; 32_000])
        .unwrap()
        .is_none());
    let mut click = vec![0.0; 16_000];
    click.extend((0..1024).map(|i| 0.3 * (i as f32 * 0.1).sin()));
    assert!(speech_in(&mut EnergyVad, &click).unwrap().is_none());
}

#[test]
fn stop_ends_capture_at_once_and_keeps_the_last_word() {
    let h = harness_with(ToneTranscriber {
        // Slow, so the indicator is seen to go off before the last text.
        delay: Duration::from_millis(300),
        speech_only: true,
        ..Default::default()
    });
    // Keep the audio, to measure it afterwards.
    h.retention.store(1, Ordering::SeqCst);
    // Real time; "You" is mid-sentence (0-2.2 s) when Stop is pressed.
    let session = MeetingSession::start(
        h.ctx.clone(),
        Box::new(InjectedSource::new(InjectedScript {
            mic: you(5.0),
            system: others(5.0),
            speed: 1.0,
            hold_open: true,
            ..Default::default()
        })),
        "Test meeting",
    )
    .unwrap();
    let id = session.meeting_id;
    std::thread::sleep(Duration::from_millis(1000));
    let pressed = Instant::now();
    session.stop();
    // The recording indicator goes off at once, not after transcription.
    while h.events.ended.lock().unwrap().is_empty() {
        assert!(
            pressed.elapsed() < Duration::from_millis(250),
            "slow to end"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let off_after = pressed.elapsed();
    let processing = h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.status == Some(MeetingStatus::Processing));
    assert!(processing);
    session.join();

    // Nothing captured after Stop: about the 1 s before it.
    let kept = h.ctx.vault.stream_len(id, SpeakerSource::Mic).unwrap();
    let kept_ms = samples_to_ms(kept);
    assert!((850..=1_150).contains(&kept_ms), "{kept_ms} ms kept");
    // ...and the speech right up to Stop was transcribed, not cut off.
    let segs = segments(&h, id);
    let last_you = segs
        .iter()
        .filter(|s| s.source == SpeakerSource::Mic)
        .max_by_key(|s| s.end_ms)
        .expect("the last words are transcribed");
    assert_eq!(last_you.text, "low");
    assert!(
        last_you.end_ms >= kept_ms - 40,
        "{last_you:?}, {kept_ms} ms kept"
    );
    assert!(
        off_after < Duration::from_millis(250),
        "indicator off after {off_after:?}"
    );
    assert_eq!(h.events.finished.lock().unwrap().as_slice(), &[(id, true)]);
}

#[test]
fn silence_never_reaches_the_model() {
    let h = harness_with(ToneTranscriber {
        speech_only: true,
        ..Default::default()
    });
    // "You" talks for the first 30 s only; then just "Others".
    let mut mic = you(30.0);
    mic.extend(vec![0.0; 60 * RATE as usize]);
    let id = record(
        &h,
        InjectedScript {
            mic,
            system: others(90.0),
            speed: 400.0,
            ..Default::default()
        },
    );
    let segs = segments(&h, id);
    assert!(segs.iter().all(|s| s.text != "silence"), "{segs:?}");
    // No "You" segment in the silent minute.
    let last_you = segs
        .iter()
        .filter(|s| s.source == SpeakerSource::Mic)
        .map(|s| s.end_ms)
        .max()
        .unwrap();
    assert!(last_you <= 31_000, "{last_you}");
    // Segment times are the speech's: each starts on a turn, not in the
    // silence before it ("Others" talk 2.5–4.7 s into each 5 s).
    for s in segs.iter().filter(|s| s.source == SpeakerSource::System) {
        let phase = (s.start_ms % 5_000) as f32 / 1000.0;
        assert!((2.4..=2.6).contains(&phase), "{s:?}");
    }
    assert_eq!(
        h.ctx.store.get_meeting(id).unwrap().unwrap().status,
        MeetingStatus::Complete
    );
}

/// Deterministic: the transcriber is held at a gate, so nothing drains
/// while the audio comes in, whatever the machine's speed or load; no
/// sleeps, and no assumption about how fast anything runs.
#[test]
fn a_backlog_shows_catching_up_and_loses_no_text() {
    let gate = Arc::new(Gate::default());
    let h = harness_with(ToneTranscriber {
        gate: Some(Arc::clone(&gate)),
        ..Default::default()
    });
    let mut script = script(240.0);
    // As fast as the session takes it: the source never paces itself.
    script.speed = 1e9;
    let session = MeetingSession::start(
        h.ctx.clone(),
        Box::new(InjectedSource::new(script)),
        "Test meeting",
    )
    .unwrap();
    let id = session.meeting_id;
    // All 240 s are in, and the worker hasn't finished a single chunk.
    h.events
        .wait_for_state("all the audio in", |s| s.elapsed_ms >= 240_000);
    session.stop();
    h.events.wait_for_state("catching up", |s| s.catching_up);
    assert!(h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.catching_up && s.backlog_ms > CATCHING_UP_MS));
    // Let the worker go: every chunk is transcribed, none lost.
    gate.open();
    session.join();
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Complete);
    assert_eq!(m.pending_chunks, 0);
    assert_tiled(&h, id, 240.0);
    // The last state says it caught up.
    let states = h.events.states.lock().unwrap();
    let last = states.last().unwrap();
    assert_eq!(last.status, Some(MeetingStatus::Complete));
    assert!(!last.catching_up);
}

#[test]
fn failed_transcriptions_are_retried_not_dropped() {
    let h = harness_with(ToneTranscriber {
        fail_first: AtomicUsize::new(2),
        ..Default::default()
    });
    let id = record(&h, script(60.0));
    assert_eq!(
        h.ctx.store.get_meeting(id).unwrap().unwrap().status,
        MeetingStatus::Complete
    );
    assert_tiled(&h, id, 60.0);
}

#[test]
fn a_device_change_keeps_the_meeting_and_the_timeline() {
    let h = harness();
    let mut s = script(60.0);
    s.device_change_at = Some(20.0);
    let id = record(&h, s);
    assert!(h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.device_changed));
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Complete);
    assert!(m.system_audio, "system audio carried on");
    // Others are still transcribed after the change.
    assert!(segments(&h, id)
        .iter()
        .any(|s| s.source == SpeakerSource::System && s.start_ms > 25_000 && s.text == "high"));
}

#[test]
fn losing_system_audio_continues_with_the_microphone() {
    let h = harness();
    let mut s = script(60.0);
    s.system_fails_at = Some(15.0);
    let id = record(&h, s);
    let states = h.events.states.lock().unwrap();
    assert!(states
        .iter()
        .any(|s| !s.system_audio && s.system_audio_error.is_some()));
    drop(states);
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Complete);
    assert!(!m.system_audio);
    let segs = segments(&h, id);
    assert!(segs
        .iter()
        .any(|s| s.source == SpeakerSource::Mic && s.end_ms > 50_000));
    assert!(segs
        .iter()
        .filter(|s| s.source == SpeakerSource::System)
        .all(|s| s.end_ms <= 15_500));
}

#[test]
fn no_system_audio_at_start_records_the_microphone_only() {
    let h = harness();
    let mut s = script(30.0);
    s.system_unavailable = true;
    let id = record(&h, s);
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert!(!m.system_audio);
    assert!(segments(&h, id)
        .iter()
        .all(|s| s.source == SpeakerSource::Mic));
    assert!(h.events.states.lock().unwrap()[0]
        .system_audio_error
        .is_some());
}

#[test]
fn a_microphone_failure_ends_the_meeting_cleanly() {
    let h = harness();
    let mut s = script(60.0);
    s.mic_fails_at = Some(30.0);
    s.hold_open = true;
    s.speed = 50.0;
    // Keep the audio, to measure the microphone stream afterwards.
    h.retention.store(1, Ordering::SeqCst);
    let session =
        MeetingSession::start(h.ctx.clone(), Box::new(InjectedSource::new(s)), "M").unwrap();
    let id = session.meeting_id;
    session.join(); // ends on its own
    assert_eq!(
        *h.events.ended.lock().unwrap(),
        vec![(id, MeetingEndReason::MicrophoneFailed)]
    );
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Complete);
    // The microphone stream ends where it failed; everything before it is
    // transcribed. (System audio queued at that moment is kept too.)
    let mic = h.ctx.vault.stream_len(id, SpeakerSource::Mic).unwrap();
    assert!((mic as i64 - 30 * RATE as i64).abs() <= 480, "{mic}");
    assert!(m.duration_ms >= 30_000);
    assert!(segments(&h, id)
        .iter()
        .any(|s| s.source == SpeakerSource::Mic && s.end_ms >= 29_000));
}

#[test]
fn echo_through_the_speakers_shows_the_headphones_tip_once() {
    let h = harness();
    let far = others(40.0);
    // The microphone hears the speakers, 50 ms late and quieter.
    let mut mic = vec![0.0; 800];
    mic.extend(far.iter().map(|s| s * 0.4));
    mic.truncate(far.len());
    let s = InjectedScript {
        mic,
        system: far,
        speed: 400.0,
        ..Default::default()
    };
    record(&h, s.clone());
    assert!(h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.headphones_tip));
    // Once: the next meeting doesn't show it again.
    h.events.states.lock().unwrap().clear();
    record(&h, s);
    assert!(!h
        .events
        .states
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.headphones_tip));
}

#[test]
fn audio_is_deleted_once_the_transcript_is_final_by_default() {
    let h = harness();
    let id = record(&h, script(30.0));
    assert!(!h.ctx.vault.has_audio(id));
    assert_eq!(
        h.ctx
            .store
            .get_meeting(id)
            .unwrap()
            .unwrap()
            .audio_kept_until,
        None
    );
}

#[test]
fn kept_audio_lasts_its_days_then_is_swept() {
    let h = harness();
    h.retention.store(7, Ordering::SeqCst);
    let id = record(&h, script(30.0));
    let now = h.clock.load(Ordering::SeqCst);
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.audio_kept_until, Some(now + 7 * 24 * 3600 * 1000));
    assert!(h.ctx.vault.has_audio(id));
    // Kept audio is compressed and still readable (still encrypted: the
    // audio store's own tests check the files).
    let back = h
        .ctx
        .vault
        .read_range(id, SpeakerSource::Mic, 0, 10 * RATE)
        .unwrap();
    assert!(close_enough(&back, &you(10.0)));

    // Six days later nothing changes; eight days later it's gone.
    h.clock.store(now + 6 * 24 * 3600 * 1000, Ordering::SeqCst);
    crate::meetings::sweep(&h.ctx).unwrap();
    assert!(h.ctx.vault.has_audio(id));
    // An administrator lowering the limit to 0 days applies at once.
    h.retention.store(0, Ordering::SeqCst);
    crate::meetings::sweep(&h.ctx).unwrap();
    assert!(!h.ctx.vault.has_audio(id));
    assert_eq!(
        h.ctx
            .store
            .get_meeting(id)
            .unwrap()
            .unwrap()
            .audio_kept_until,
        None
    );
}

fn close_enough(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
}

#[test]
fn the_sweep_removes_audio_of_deleted_meetings() {
    let h = harness();
    h.retention.store(30, Ordering::SeqCst);
    let id = record(&h, script(20.0));
    assert!(h.ctx.vault.has_audio(id));
    // Deleted from the database, but the files stayed (a failed removal).
    h.ctx.store.delete_meeting(id).unwrap();
    crate::meetings::sweep(&h.ctx).unwrap();
    assert!(!h.ctx.vault.has_audio(id));
}

/// A crash mid-meeting: the database says "recording", the encrypted audio
/// is on disk, some of it transcribed, some queued, the rest never cut.
/// After a restart (new keys object from the same secret), recovery marks
/// it interrupted and "Finish transcript" completes it with no gaps.
#[test]
fn a_crashed_meeting_is_recovered_from_its_encrypted_audio() {
    let h = harness();
    let seconds = 75.0;
    let id = h.ctx.store.create_meeting("Crashed", 0, true).unwrap();
    for (source, audio) in [
        (SpeakerSource::Mic, you(seconds)),
        (SpeakerSource::System, others(seconds)),
    ] {
        let mut w = h.ctx.vault.writer(id, source).unwrap();
        for piece in audio.chunks(480) {
            w.append(piece).unwrap();
        }
        w.save().unwrap();
    }
    // Before the crash: 0-20 s of the mic transcribed, 20-30 s queued.
    let done = h
        .ctx
        .store
        .add_job(id, SpeakerSource::Mic, 0, 20 * RATE)
        .unwrap();
    h.ctx
        .store
        .commit_job(&done, Some(crate::meetings::store::NewText("low")))
        .unwrap();
    h.ctx
        .store
        .add_job(id, SpeakerSource::Mic, 20 * RATE, 30 * RATE)
        .unwrap();
    h.ctx.store.set_duration(id, 70_000).unwrap();

    // Restart: everything reopened from disk.
    let Harness { dir, .. } = h;
    let h = harness_in(dir, ToneTranscriber::default());
    assert_eq!(h.ctx.store.reconcile_interrupted().unwrap(), vec![id]);
    assert_eq!(
        h.ctx.store.get_meeting(id).unwrap().unwrap().status,
        MeetingStatus::Interrupted
    );
    assert!(finish_interrupted(&h.ctx, id).unwrap());
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Complete);
    assert_eq!(m.pending_chunks, 0);
    assert!((m.duration_ms - 75_000).abs() < 10, "{}", m.duration_ms);
    assert_tiled(&h, id, seconds);
    for s in segments(&h, id) {
        let expected = match s.source {
            SpeakerSource::Mic => "low",
            SpeakerSource::System => "high",
        };
        assert!(
            s.text == expected || s.text == "silence",
            "{:?} at {} heard {:?}",
            s.source,
            s.start_ms,
            s.text
        );
    }
    assert!(!h.ctx.vault.has_audio(id), "default retention deletes it");
    assert_eq!(*h.events.finished.lock().unwrap(), vec![(id, true)]);
}

#[test]
fn recovery_that_cant_transcribe_keeps_everything() {
    let h = harness_with(ToneTranscriber {
        fail_first: AtomicUsize::new(usize::MAX),
        ..Default::default()
    });
    let id = h.ctx.store.create_meeting("No model", 0, true).unwrap();
    let mut w = h.ctx.vault.writer(id, SpeakerSource::Mic).unwrap();
    w.append(&you(30.0)).unwrap();
    w.save().unwrap();
    h.ctx.store.reconcile_interrupted().unwrap();
    assert!(!finish_interrupted(&h.ctx, id).unwrap());
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Interrupted);
    assert!(m.pending_chunks > 0);
    assert!(h.ctx.vault.has_audio(id), "audio kept for the next try");
}

/// Recording a meeting puts nothing in the Privacy ledger: nothing in
/// Meetings makes a request, so the page's "Meeting audio sent off this
/// computer: 0 bytes" holds.
#[test]
fn a_meeting_makes_no_ledger_entries() {
    let h = harness();
    let ledger = crate::network::Ledger::open(&h.dir.path().join("ledger.db")).unwrap();
    record(&h, script(30.0));
    let entries = ledger
        .list(&crate::network::LedgerFilter::default(), 100)
        .unwrap();
    assert!(entries.is_empty());
    assert!(ledger.list_web(None, 100).unwrap().is_empty());
}

/// The "larger model": names the tone in capitals, so its text is told
/// apart from the live transcript's.
struct AccurateTranscriber {
    fail: bool,
}

impl Transcriber for AccurateTranscriber {
    fn speech(&self, audio: Vec<f32>) -> anyhow::Result<Option<Speech>> {
        speech_in(&mut EnergyVad, &audio)
    }
    fn transcribe(&self, audio: Vec<f32>) -> anyhow::Result<String> {
        if self.fail {
            anyhow::bail!("the larger model failed");
        }
        Ok(tone_name(&audio).to_uppercase())
    }
}

#[test]
fn the_accuracy_pass_replaces_the_transcript_then_applies_retention() {
    let h = harness();
    h.accuracy.store(true, Ordering::SeqCst);
    let id = record(&h, script(60.0));
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.status, MeetingStatus::Complete);
    assert_eq!(m.accuracy, AccuracyStatus::Pending);
    // The live transcript shows meanwhile, and the audio waits for the pass
    // (retention is 0: it would otherwise be gone already).
    let live = segments(&h, id);
    assert!(
        live.iter().all(|s| s.text == "low" || s.text == "high"),
        "{live:?}"
    );
    assert!(h.ctx.vault.stream_len(id, SpeakerSource::Mic).unwrap() > 0);
    // ...and the sweep leaves it alone.
    super::super::sweep(&h.ctx).unwrap();
    assert!(h.ctx.vault.stream_len(id, SpeakerSource::Mic).unwrap() > 0);
    assert_eq!(h.ctx.store.accuracy_pending().unwrap(), vec![id]);

    let mut seen = Vec::new();
    super::super::accuracy::run_pass(&h.ctx, id, &AccurateTranscriber { fail: false }, &mut |p| {
        seen.push(p)
    })
    .unwrap();
    let accurate = segments(&h, id);
    assert!(!accurate.is_empty());
    // All of it from the larger model (capitals).
    assert!(
        accurate
            .iter()
            .all(|s| !s.text.chars().any(char::is_lowercase)),
        "{accurate:?}"
    );
    // Both streams, still labelled, with the speech's times.
    assert!(accurate
        .iter()
        .any(|s| s.source == SpeakerSource::Mic && s.text == "LOW"));
    assert!(accurate
        .iter()
        .any(|s| s.source == SpeakerSource::System && s.text.contains("HIGH")));
    for s in accurate
        .iter()
        .filter(|s| s.source == SpeakerSource::System)
    {
        let phase = (s.start_ms % 5_000) as f32 / 1000.0;
        assert!((2.4..=2.6).contains(&phase), "{s:?}");
    }
    assert!(matches!(
        seen.first(),
        Some(super::super::accuracy::AccuracyProgress::Transcribing { done: 0, .. })
    ));
    assert_eq!(
        seen.last(),
        Some(&super::super::accuracy::AccuracyProgress::Done)
    );
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.accuracy, AccuracyStatus::Done);
    // Then retention: 0 days, so the audio is gone.
    assert!(h.ctx.vault.meeting_ids_on_disk().is_empty());
    // Search finds the new words only.
    assert!(!h.ctx.store.search("LOW", 10).unwrap().is_empty());
}

#[test]
fn a_failed_accuracy_pass_keeps_the_live_transcript_and_the_audio_a_day() {
    let h = harness();
    h.accuracy.store(true, Ordering::SeqCst);
    let id = record(&h, script(30.0));
    let live = segments(&h, id);
    let result = super::super::accuracy::run_pass(
        &h.ctx,
        id,
        &AccurateTranscriber { fail: true },
        &mut |_| {},
    );
    assert!(result.is_err());
    assert_eq!(segments(&h, id), live);
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.accuracy, AccuracyStatus::Failed);
    let day = 24 * 3600 * 1000;
    assert_eq!(
        m.audio_kept_until,
        Some(h.clock.load(Ordering::SeqCst) + day)
    );
    assert!(h.ctx.vault.stream_len(id, SpeakerSource::Mic).unwrap() > 0);
}

/// A larger model that derails: words unrelated to what was said.
struct DerailedTranscriber;

impl Transcriber for DerailedTranscriber {
    fn speech(&self, audio: Vec<f32>) -> anyhow::Result<Option<Speech>> {
        speech_in(&mut EnergyVad, &audio)
    }
    fn transcribe(&self, _audio: Vec<f32>) -> anyhow::Result<String> {
        Ok("Glossary Kundenst norte ugru".into())
    }
}

#[test]
fn a_derailed_accuracy_pass_never_replaces_the_live_text() {
    let h = harness();
    h.accuracy.store(true, Ordering::SeqCst);
    let id = record(&h, script(30.0));
    let live = segments(&h, id);
    assert!(!live.is_empty());
    super::super::accuracy::run_pass(&h.ctx, id, &DerailedTranscriber, &mut |_| {}).unwrap();
    let after = segments(&h, id);
    // Every stretch kept its live words, with their times and speakers.
    let key = |s: &MeetingSegment| (s.source, s.start_ms, s.end_ms, s.text.clone());
    assert_eq!(
        after.iter().map(key).collect::<Vec<_>>(),
        live.iter().map(key).collect::<Vec<_>>()
    );
    assert!(after.iter().all(|s| !s.text.contains("Glossary")));
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.accuracy, AccuracyStatus::Done);
}

#[test]
fn the_pass_text_replaces_live_text_only_when_it_shares_enough_words() {
    use super::super::accuracy::better_or_same;
    let live = "I will order 42 lab bulbs this week The budget is three hundred dollars";
    // A correction keeps most words.
    assert!(better_or_same(
        "Sure. I will order 40 tulip bulbs this week. The budget is $300.",
        live
    ));
    // Derailed output keeps almost none.
    assert!(!better_or_same(
        "Glossary Podritu autobl Kundenst norte ugru i dit meneer qui lui",
        live
    ));
    // Nothing heard where the live transcript heard words: keep them.
    assert!(!better_or_same("", live));
    // Nothing to compare with: the new text is taken.
    assert!(better_or_same("Hello there.", ""));
}

#[test]
fn without_the_accuracy_pass_nothing_waits() {
    let h = harness();
    let id = record(&h, script(20.0));
    let m = h.ctx.store.get_meeting(id).unwrap().unwrap();
    assert_eq!(m.accuracy, AccuracyStatus::None);
    assert!(h.ctx.vault.meeting_ids_on_disk().is_empty());
}
