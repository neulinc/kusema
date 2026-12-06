// Portions adapted from SpeakoFlow (https://github.com/AbhishekBarali/SpeakoFlow, commit 5a79218e), Copyright (c) 2026 Abhishek Barali, MIT License.

//! Kusema Meetings: where a meeting's audio comes from.
//!
//! A meeting has two streams, never mixed: the microphone ("You") and what
//! the computer plays ("Others"). [`MeetingAudioSource`] delivers both as
//! 16 kHz mono f32, on one continuous timeline per stream (silence arrives
//! as zeros, so sample positions are meeting time).
//!
//! Implementations:
//! - [`DeviceSource`]: the microphone chosen in Kusema's settings (through
//!   handy-recorder) plus system audio. On Windows, system audio is WASAPI
//!   loopback of the default output device (`loopback_windows`), reopened
//!   when that device changes.
//!   - macOS would plug in here with a Core Audio process tap (macOS 14.2+,
//!     through cpal 0.17 or later); never a virtual driver such as BlackHole.
//!   - Linux would capture the default sink's monitor source through
//!     PulseAudio or PipeWire, which cpal sees as an ordinary input device.
//!
//!   Until then, other platforms record the microphone only, with a notice.
//! - [`InjectedSource`]: debug builds and tests only. Plays two WAV files (or
//!   sample buffers) as the two streams, in real time or faster, and can
//!   simulate a device change or a failure. Isolated test runs can't open a
//!   real microphone or capture real system audio: they must use this.

use anyhow::{anyhow, Result};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::types::{SpeakerSource, RATE};

/// What the streams report to the meeting.
#[derive(Debug)]
pub enum StreamEvent {
    Audio {
        source: SpeakerSource,
        samples: Vec<f32>,
    },
    /// System audio moved to a new default output device; the meeting goes on.
    SystemDeviceChanged,
    /// The stream ended and won't come back.
    Failed {
        source: SpeakerSource,
        error: String,
    },
}

/// Both streams of a meeting.
pub trait MeetingAudioSource: Send {
    /// Starts both streams, sending their audio to `events`. Fails if the
    /// microphone can't start (no meeting without it). A system-audio
    /// failure isn't an error here: it comes back in the result, and the
    /// meeting continues with the microphone only.
    fn start(&mut self, events: Sender<StreamEvent>) -> Result<SystemAudioStart>;

    /// Stops both streams. Every sample delivered before this returns.
    fn stop(&mut self);
}

/// Whether system audio started; the reason if not.
pub type SystemAudioStart = std::result::Result<(), String>;

/* ─────────────────────────── devices ─────────────────────────── */

/// Microphone samples per delivery: 30 ms.
const MIC_FRAMES: usize = 480;

/// The microphone chosen in the settings, plus system audio.
pub struct DeviceSource {
    app: tauri::AppHandle,
    mic: Option<handy_recorder::Recorder<MicSink>>,
    #[cfg(windows)]
    loopback: Option<super::loopback_windows::LoopbackCapture>,
}

impl DeviceSource {
    pub fn new(app: tauri::AppHandle) -> Self {
        Self {
            app,
            mic: None,
            #[cfg(windows)]
            loopback: None,
        }
    }
}

/// Hands each microphone chunk to the meeting.
pub struct MicSink {
    events: Sender<StreamEvent>,
}

impl MicSink {
    pub fn new(events: Sender<StreamEvent>) -> Self {
        Self { events }
    }
}

impl handy_recorder::Sink for MicSink {
    fn process_chunk(&mut self, chunk: handy_recorder::AudioChunk<'_>) {
        let real = chunk.valid_frames * chunk.channels as usize;
        let samples = if chunk.channels <= 1 {
            chunk.samples[..real].to_vec()
        } else {
            chunk.samples[..real]
                .chunks_exact(chunk.channels as usize)
                .map(|f| f.iter().sum::<f32>() / f.len() as f32)
                .collect()
        };
        let _ = self.events.send(StreamEvent::Audio {
            source: SpeakerSource::Mic,
            samples,
        });
    }
}

/// Opens and starts a recorder into a [`MicSink`], whose failures end the
/// meeting.
pub fn start_mic(
    open: impl FnOnce(
        Box<dyn Fn(handy_recorder::Error) + Send + Sync>,
    )
        -> std::result::Result<handy_recorder::Recorder<MicSink>, handy_recorder::Error>,
    events: &Sender<StreamEvent>,
) -> Result<handy_recorder::Recorder<MicSink>> {
    let failures = events.clone();
    let recorder = open(Box::new(move |e| {
        let _ = failures.send(StreamEvent::Failed {
            source: SpeakerSource::Mic,
            error: e.to_string(),
        });
    }))
    .map_err(|e| anyhow!("The microphone couldn't start: {e}"))?;
    recorder
        .start(MicSink::new(events.clone()))
        .map_err(|e| anyhow!("The microphone couldn't start: {}", e.error))?;
    Ok(recorder)
}

impl MeetingAudioSource for DeviceSource {
    fn start(&mut self, events: Sender<StreamEvent>) -> Result<SystemAudioStart> {
        use tauri::Manager;
        let audio = self
            .app
            .try_state::<Arc<crate::managers::audio::AudioRecordingManager>>()
            .ok_or_else(|| anyhow!("audio isn't ready"))?;
        let mic = start_mic(
            |on_failure| audio.open_meeting_microphone(MIC_FRAMES, on_failure),
            &events,
        )?;
        self.mic = Some(mic);

        #[cfg(windows)]
        {
            match super::loopback_windows::LoopbackCapture::start(events) {
                Ok(capture) => {
                    self.loopback = Some(capture);
                    Ok(Ok(()))
                }
                Err(e) => Ok(Err(e.to_string())),
            }
        }
        #[cfg(not(windows))]
        {
            drop(events);
            Ok(Err(
                "System audio isn't supported on this platform yet.".into()
            ))
        }
    }

    fn stop(&mut self) {
        if let Some(mic) = self.mic.take() {
            if let Err(e) = mic.stop() {
                log::warn!("Stopping the meeting microphone: {e}");
            }
            let _ = mic.close();
        }
        #[cfg(windows)]
        if let Some(loopback) = self.loopback.take() {
            loopback.stop();
        }
    }
}

/* ─────────────────────────── resampling ─────────────────────────── */

/// Mono audio at a device's rate in, 16 kHz out, a step at a time, delay
/// removed. rubato, as Kusema's file decoding uses it.
pub struct Resampler16k {
    stage: Option<ResampleStage>,
}

struct ResampleStage {
    resampler: rubato::Fft<f32>,
    pending: Vec<f32>,
    scratch: Vec<f32>,
    delay_left: usize,
}

impl Resampler16k {
    pub fn new(rate: u32) -> Result<Self> {
        use rubato::{FixedSync, Resampler};
        if rate as u64 == RATE {
            return Ok(Self { stage: None });
        }
        let resampler =
            rubato::Fft::<f32>::new(rate as usize, RATE as usize, 1024, 1, FixedSync::Input)
                .map_err(|e| anyhow!("resampling from {rate} Hz: {e}"))?;
        Ok(Self {
            stage: Some(ResampleStage {
                pending: Vec::with_capacity(4096),
                scratch: vec![0.0; resampler.output_frames_max()],
                delay_left: resampler.output_delay(),
                resampler,
            }),
        })
    }

    /// Adds input; appends whatever 16 kHz output is ready to `out`.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<()> {
        use rubato::audioadapter_buffers::direct::InterleavedSlice;
        use rubato::{Indexing, Resampler};
        let Some(stage) = self.stage.as_mut() else {
            out.extend_from_slice(input);
            return Ok(());
        };
        stage.pending.extend_from_slice(input);
        let mut taken = 0;
        while stage.pending.len() - taken >= stage.resampler.input_frames_next() {
            let input = InterleavedSlice::new(&stage.pending[..], 1, stage.pending.len())
                .map_err(|e| anyhow!("resample: {e}"))?;
            let len = stage.scratch.len();
            let mut output = InterleavedSlice::new_mut(&mut stage.scratch[..], 1, len)
                .map_err(|e| anyhow!("resample: {e}"))?;
            let indexing = Indexing::new().input_offset(taken);
            let (used, produced) = stage
                .resampler
                .process_into_buffer(&input, &mut output, Some(&indexing))
                .map_err(|e| anyhow!("resample: {e}"))?;
            let dropped = stage.delay_left.min(produced);
            stage.delay_left -= dropped;
            out.extend_from_slice(&stage.scratch[dropped..produced]);
            taken += used;
        }
        stage.pending.drain(..taken);
        Ok(())
    }
}

/// Folds interleaved frames to mono by averaging the first two channels:
/// surround and array channels (LFE, rears, beamforming residue) aren't
/// more of the same signal, and averaging them in only weakens the voices.
pub fn interleaved_to_mono(src: &[f32], channels: usize, out: &mut Vec<f32>) {
    out.clear();
    if channels <= 1 {
        out.extend_from_slice(src);
        return;
    }
    out.reserve(src.len() / channels + 1);
    for frame in src.chunks_exact(channels) {
        out.push((frame[0] + frame[1]) * 0.5);
    }
}

/* ─────────────────────────── injected ─────────────────────────── */

/// A scripted pair of streams, for tests and isolated runs.
#[derive(Clone, Debug, Default)]
pub struct InjectedScript {
    pub mic: Vec<f32>,
    pub system: Vec<f32>,
    /// Playback speed: 1.0 is real time; tests use much more.
    pub speed: f64,
    /// Repeat the audio until stopped (a long meeting from a short file).
    pub repeat: bool,
    /// After the audio, keep delivering silence until stopped.
    pub hold_open: bool,
    /// Report a system output device change at this many seconds, with a
    /// short gap filled with silence, as the real loopback does.
    pub device_change_at: Option<f64>,
    pub system_fails_at: Option<f64>,
    pub mic_fails_at: Option<f64>,
    /// System audio doesn't start at all.
    pub system_unavailable: bool,
}

impl InjectedScript {
    /// Debug builds: `KUSEMA_DEBUG_MEETING_SOURCES`, a JSON object:
    /// `{"mic": "you.wav", "system": "others.wav", "speed": 1, "repeat": true,
    ///   "device_change_at": 30, "system_fails_at": null, "mic_fails_at": null}`.
    /// WAV files must be 16 kHz mono (16-bit or float).
    #[cfg(debug_assertions)]
    pub fn from_env() -> Option<Result<Self>> {
        let json = std::env::var("KUSEMA_DEBUG_MEETING_SOURCES").ok()?;
        Some(Self::from_json(&json))
    }

    #[cfg(debug_assertions)]
    fn from_json(json: &str) -> Result<Self> {
        let v: serde_json::Value = serde_json::from_str(json)?;
        let wav = |key: &str| -> Result<Vec<f32>> {
            match v.get(key).and_then(|p| p.as_str()) {
                Some(path) => read_wav_16k_mono(std::path::Path::new(path)),
                None => Ok(Vec::new()),
            }
        };
        let num = |key: &str| v.get(key).and_then(|x| x.as_f64());
        let flag = |key: &str| v.get(key).and_then(|x| x.as_bool()).unwrap_or(false);
        Ok(Self {
            mic: wav("mic")?,
            system: wav("system")?,
            speed: num("speed").unwrap_or(1.0),
            repeat: flag("repeat"),
            hold_open: !v.get("hold_open").is_some_and(|x| x == false),
            device_change_at: num("device_change_at"),
            system_fails_at: num("system_fails_at"),
            mic_fails_at: num("mic_fails_at"),
            system_unavailable: flag("system_unavailable"),
        })
    }
}

#[cfg(debug_assertions)]
pub fn read_wav_16k_mono(path: &std::path::Path) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)
        .map_err(|e| anyhow!("injected audio {}: {e}", path.display()))?;
    let spec = reader.spec();
    if spec.sample_rate as u64 != RATE || spec.channels != 1 {
        return Err(anyhow!(
            "injected audio {} must be 16 kHz mono, not {} Hz x{}",
            path.display(),
            spec.sample_rate,
            spec.channels
        ));
    }
    Ok(match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|s| s as f32 / scale))
                .collect::<Result<_, _>>()?
        }
    })
}

/// Plays an [`InjectedScript`].
pub struct InjectedSource {
    script: InjectedScript,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl InjectedSource {
    pub fn new(script: InjectedScript) -> Self {
        Self {
            script,
            stop: Arc::new(AtomicBool::new(false)),
            threads: Vec::new(),
        }
    }

    fn spawn_stream(&mut self, source: SpeakerSource, events: Sender<StreamEvent>) {
        let script = self.script.clone();
        let stop = Arc::clone(&self.stop);
        let handle = std::thread::Builder::new()
            .name(format!("meeting-injected-{}", source.as_db_str()))
            .spawn(move || play(script, source, events, stop))
            .expect("spawn injected stream");
        self.threads.push(handle);
    }
}

/// 30 ms per delivery, like the microphone.
const INJECT_FRAME: usize = 480;

fn play(
    script: InjectedScript,
    source: SpeakerSource,
    events: Sender<StreamEvent>,
    stop: Arc<AtomicBool>,
) {
    let audio = match source {
        SpeakerSource::Mic => &script.mic,
        SpeakerSource::System => &script.system,
    };
    let fails_at = match source {
        SpeakerSource::Mic => script.mic_fails_at,
        SpeakerSource::System => script.system_fails_at,
    };
    let speed = if script.speed > 0.0 {
        script.speed
    } else {
        1.0
    };
    let started = Instant::now();
    let mut sent: u64 = 0;
    let mut changed = false;
    let at = |seconds: f64| (seconds * RATE as f64) as u64;
    while !stop.load(Ordering::Acquire) {
        if fails_at.is_some_and(|s| sent >= at(s)) {
            let _ = events.send(StreamEvent::Failed {
                source,
                error: "injected failure".into(),
            });
            return;
        }
        if source == SpeakerSource::System
            && !changed
            && script.device_change_at.is_some_and(|s| sent >= at(s))
        {
            changed = true;
            // The reopen gap, as silence: the timeline never skips.
            let gap = vec![0.0; (RATE / 5) as usize];
            sent += gap.len() as u64;
            let _ = events.send(StreamEvent::Audio {
                source,
                samples: gap,
            });
            let _ = events.send(StreamEvent::SystemDeviceChanged);
        }
        let position = if script.repeat && !audio.is_empty() {
            (sent % audio.len() as u64) as usize
        } else {
            sent as usize
        };
        let frame: Vec<f32> = if position < audio.len() {
            audio[position..(position + INJECT_FRAME).min(audio.len())].to_vec()
        } else if script.hold_open {
            vec![0.0; INJECT_FRAME]
        } else {
            return;
        };
        sent += frame.len() as u64;
        if events
            .send(StreamEvent::Audio {
                source,
                samples: frame,
            })
            .is_err()
        {
            return;
        }
        // Pace to `speed` times real time.
        let due = Duration::from_secs_f64(sent as f64 / RATE as f64 / speed);
        if let Some(wait) = due.checked_sub(started.elapsed()) {
            std::thread::sleep(wait.min(Duration::from_millis(50)));
        }
    }
}

impl MeetingAudioSource for InjectedSource {
    fn start(&mut self, events: Sender<StreamEvent>) -> Result<SystemAudioStart> {
        self.stop.store(false, Ordering::Release);
        self.spawn_stream(SpeakerSource::Mic, events.clone());
        if self.script.system_unavailable {
            return Ok(Err("injected: no system audio".into()));
        }
        self.spawn_stream(SpeakerSource::System, events);
        Ok(Ok(()))
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_folds_the_front_pair_only() {
        let mut out = Vec::new();
        interleaved_to_mono(&[1.0, 1.0, 0.0, 0.0, 0.0, 0.0], 6, &mut out);
        assert_eq!(out, vec![1.0]);
        interleaved_to_mono(&[1.0, 0.0, 0.0, 1.0], 2, &mut out);
        assert_eq!(out, vec![0.5, 0.5]);
        interleaved_to_mono(&[0.1, 0.2], 1, &mut out);
        assert_eq!(out, vec![0.1, 0.2]);
        // A partial trailing frame is dropped, never half-used.
        interleaved_to_mono(&[1.0, 1.0, 0.5], 2, &mut out);
        assert_eq!(out, vec![1.0]);
    }

    #[test]
    fn resampler_keeps_length_and_pitch() {
        let rate = 48_000u32;
        let input: Vec<f32> = (0..rate as usize * 2)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.5)
            .collect();
        let mut r = Resampler16k::new(rate).unwrap();
        let mut out = Vec::new();
        for piece in input.chunks(441) {
            r.push(piece, &mut out).unwrap();
        }
        // Within one resampler step of 2 s at 16 kHz.
        assert!((out.len() as i64 - 32_000).abs() < 1_100, "{}", out.len());
        // 440 Hz: about 880 zero crossings a second.
        let crossings = out[1000..17000]
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        assert!((860..900).contains(&crossings), "{crossings}");
    }

    #[test]
    fn mic_sink_delivers_the_microphone_stream() {
        use handy_recorder::testing::FakeMic;
        use handy_recorder::{Channels, RecorderConfig};
        let fake = FakeMic::new(16_000, 1);
        let (tx, rx) = std::sync::mpsc::channel();
        let recorder = start_mic(
            |on_failure| {
                fake.open(
                    RecorderConfig {
                        channels: Channels::MixToMono,
                        frames_per_chunk: Some(MIC_FRAMES),
                        ..RecorderConfig::speech()
                    },
                    Some(Box::new(on_failure)),
                    Duration::from_secs(2),
                )
            },
            &tx,
        )
        .unwrap();
        for _ in 0..10 {
            assert!(fake.push(&[0.25; 480]));
        }
        let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        match first {
            StreamEvent::Audio { source, samples } => {
                assert_eq!(source, SpeakerSource::Mic);
                assert_eq!(samples.len(), MIC_FRAMES);
            }
            other => panic!("{other:?}"),
        }
        // A lost device reaches the meeting as a microphone failure.
        fake.report_error(handy_recorder::testing::FakeError::DeviceNotAvailable);
        let failed = (0..100).find_map(|_| match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(StreamEvent::Failed { source, .. }) => Some(source),
            _ => None,
        });
        assert_eq!(failed, Some(SpeakerSource::Mic));
        let _ = recorder.stop();
    }
}
