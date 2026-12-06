// Portions adapted from SpeakoFlow (https://github.com/AbhishekBarali/SpeakoFlow, commit 5a79218e), Copyright (c) 2026 Abhishek Barali, MIT License.

//! Kusema Meetings: system audio on Windows, by WASAPI loopback of the
//! default output device (what the call app plays: the other people).
//!
//! Delivered as 16 kHz mono on one continuous timeline:
//! - packets flagged silent become zeros;
//! - when nothing plays at all, Windows sends no packets, so the gap is
//!   filled with zeros from the clock;
//! - when the default output device changes (headphones plugged in, a
//!   Bluetooth headset connecting), an `IMMNotificationClient` notices and
//!   capture reopens on the new device without stopping the meeting; the
//!   reopen gap is silence too.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eConsole, eRender, EDataFlow, ERole, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    DEVICE_STATE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

use super::source::{interleaved_to_mono, Resampler16k, StreamEvent};
use super::types::{SpeakerSource, RATE};

/// WASAPI buffer: 200 ms, generous on purpose. This capture competes with a
/// video call for CPU, and an overrun loses audio for good; nothing listens
/// live, so latency doesn't matter.
const BUFFER_DURATION_100NS: i64 = 200 * 10_000;
/// Sleep when no packet is ready: short enough that the buffer can't fill.
const IDLE_POLL: Duration = Duration::from_millis(5);
/// With no packets for this long, the gap is filled with silence.
const IDLE_BEFORE_FILL: Duration = Duration::from_millis(200);
/// Reopen attempts (one a second) before system audio is given up.
const REOPEN_ATTEMPTS: u32 = 10;
/// A bounded wait for the first open: a wedged COM call can't hang the start.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// Why system audio couldn't start. Each says something different to the
/// user; none silently degrades to microphone-only.
#[derive(Debug, Clone)]
pub enum LoopbackError {
    /// No active output device to capture.
    NoDevice(String),
    Failed(String),
}

impl std::fmt::Display for LoopbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDevice(m) | Self::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for LoopbackError {}

/// A running capture. Dropping it stops it.
pub struct LoopbackCapture {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LoopbackCapture {
    /// Starts capturing, or says why it can't (within five seconds).
    pub fn start(events: Sender<StreamEvent>) -> Result<Self, LoopbackError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), LoopbackError>>(1);
        let worker_stop = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("meeting-loopback".into())
            .spawn(move || unsafe {
                // Ignore "already initialised": a compatible model is fine.
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if let Err(e) = run(&worker_stop, &ready_tx, &events) {
                    // Before readiness the error goes back to `start`;
                    // after, the meeting hears about it as a failure.
                    if ready_tx.try_send(Err(e.clone())).is_err() {
                        let _ = events.send(StreamEvent::Failed {
                            source: SpeakerSource::System,
                            error: e.to_string(),
                        });
                    }
                    log::error!("System audio capture ended: {e}");
                }
                CoUninitialize();
            })
            .map_err(|e| {
                LoopbackError::Failed(format!("Couldn't start the capture thread: {e}"))
            })?;

        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                stop,
                handle: Some(handle),
            }),
            Ok(Err(e)) => {
                stop.store(true, Ordering::SeqCst);
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                let _ = handle.join();
                Err(LoopbackError::Failed(
                    "Timed out starting system audio.".into(),
                ))
            }
        }
    }

    /// Stops and waits for the thread: a meeting restarted at once must not
    /// race two captures on one device.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            if handle.join().is_err() {
                log::warn!("The system audio thread panicked on shutdown");
            }
        }
    }
}

impl Drop for LoopbackCapture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Notes default output device changes for the capture thread.
#[implement(IMMNotificationClient)]
struct DeviceWatcher {
    changed: Arc<AtomicBool>,
}

impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
    fn OnDeviceStateChanged(
        &self,
        _id: &PCWSTR,
        _state: DEVICE_STATE,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _id: &PCWSTR,
    ) -> windows::core::Result<()> {
        // Called on a Windows thread: only flag it, never block here.
        if flow == eRender && role == eConsole {
            self.changed.store(true, Ordering::Release);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

/// One open endpoint.
struct Endpoint {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    kind: SampleKind,
    resampler: Resampler16k,
}

#[derive(Clone, Copy)]
enum SampleKind {
    F32,
    I16,
}

unsafe fn open_endpoint(enumerator: &IMMDeviceEnumerator) -> Result<Endpoint, LoopbackError> {
    // eConsole: the device the user listens to calls on.
    let device = enumerator
        .GetDefaultAudioEndpoint(eRender, eConsole)
        .map_err(|e| LoopbackError::NoDevice(format!("No active output device to capture: {e}")))?;
    let client: IAudioClient = device
        .Activate(CLSCTX_ALL, None)
        .map_err(|e| LoopbackError::Failed(format!("Couldn't open the output device: {e}")))?;
    let format = client
        .GetMixFormat()
        .map_err(|e| LoopbackError::Failed(format!("Couldn't read the output format: {e}")))?;
    if format.is_null() {
        return Err(LoopbackError::Failed(
            "The output device has no format.".into(),
        ));
    }
    let channels = (*format).nChannels as usize;
    let rate = (*format).nSamplesPerSec;
    let bits = (*format).wBitsPerSample;
    log::info!("System audio: {rate} Hz, {channels} ch, {bits}-bit");
    // Shared-mode mix formats are 32-bit float in practice; 16-bit integer
    // is accepted in case.
    let kind = match bits {
        32 => SampleKind::F32,
        16 => SampleKind::I16,
        other => {
            CoTaskMemFree(Some(format as *const _));
            return Err(LoopbackError::Failed(format!(
                "Unsupported output sample size: {other}-bit"
            )));
        }
    };
    let init = client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK,
        BUFFER_DURATION_100NS,
        0,
        format,
        None,
    );
    CoTaskMemFree(Some(format as *const _));
    init.map_err(|e| {
        // Nearly always another app holding the device in exclusive mode.
        LoopbackError::Failed(format!(
            "Couldn't capture this output device (another app may have exclusive control of it): {e}"
        ))
    })?;
    let capture: IAudioCaptureClient = client
        .GetService()
        .map_err(|e| LoopbackError::Failed(format!("Couldn't open the capture service: {e}")))?;
    client
        .Start()
        .map_err(|e| LoopbackError::Failed(format!("Couldn't start capturing: {e}")))?;
    let resampler = Resampler16k::new(rate).map_err(|e| LoopbackError::Failed(e.to_string()))?;
    Ok(Endpoint {
        client,
        capture,
        channels,
        kind,
        resampler,
    })
}

/// Keeps the timeline whole: counts what was sent, and fills silence up to
/// the clock when the device sends nothing.
struct Timeline {
    started: Instant,
    sent: u64,
}

impl Timeline {
    fn send(&mut self, events: &Sender<StreamEvent>, samples: Vec<f32>) -> bool {
        if samples.is_empty() {
            return true;
        }
        self.sent += samples.len() as u64;
        events
            .send(StreamEvent::Audio {
                source: SpeakerSource::System,
                samples,
            })
            .is_ok()
    }

    /// Zeros up to the clock.
    fn fill_to_now(&mut self, events: &Sender<StreamEvent>) -> bool {
        let due = (self.started.elapsed().as_secs_f64() * RATE as f64) as u64;
        if due <= self.sent {
            return true;
        }
        let gap = (due - self.sent) as usize;
        self.send(events, vec![0.0; gap])
    }
}

unsafe fn run(
    stop: &AtomicBool,
    ready: &SyncSender<Result<(), LoopbackError>>,
    events: &Sender<StreamEvent>,
) -> Result<(), LoopbackError> {
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
            .map_err(|e| LoopbackError::Failed(format!("Couldn't list audio devices: {e}")))?;
    let changed = Arc::new(AtomicBool::new(false));
    let watcher: IMMNotificationClient = DeviceWatcher {
        changed: Arc::clone(&changed),
    }
    .into();
    if let Err(e) = enumerator.RegisterEndpointNotificationCallback(&watcher) {
        // Capture still works; it reopens on a device error instead.
        log::warn!("Can't watch for output device changes: {e}");
    }
    let result = capture_loop(stop, ready, events, &enumerator, &changed);
    let _ = enumerator.UnregisterEndpointNotificationCallback(&watcher);
    result
}

unsafe fn capture_loop(
    stop: &AtomicBool,
    ready: &SyncSender<Result<(), LoopbackError>>,
    events: &Sender<StreamEvent>,
    enumerator: &IMMDeviceEnumerator,
    changed: &AtomicBool,
) -> Result<(), LoopbackError> {
    let mut endpoint = open_endpoint(enumerator)?;
    let _ = ready.try_send(Ok(()));
    log::info!("System audio capture started");

    let mut timeline = Timeline {
        started: Instant::now(),
        sent: 0,
    };
    let mut last_packet = Instant::now();
    let mut scratch = Vec::<f32>::new();
    let mut mono = Vec::<f32>::new();
    let mut out = Vec::<f32>::new();

    while !stop.load(Ordering::Relaxed) {
        let mut reopen = changed.swap(false, Ordering::AcqRel);
        if !reopen {
            match endpoint.capture.GetNextPacketSize() {
                Ok(0) => {
                    if last_packet.elapsed() >= IDLE_BEFORE_FILL && !timeline.fill_to_now(events) {
                        break;
                    }
                    std::thread::sleep(IDLE_POLL);
                    continue;
                }
                Ok(_) => {}
                Err(e) => {
                    // Usually AUDCLNT_E_DEVICE_INVALIDATED: the device went away.
                    log::warn!("System audio device error ({e}); reopening");
                    reopen = true;
                }
            }
        }
        if reopen {
            let _ = endpoint.client.Stop();
            endpoint = match reopen_endpoint(stop, events, enumerator, &mut timeline) {
                Ok(endpoint) => endpoint,
                Err(_) if stop.load(Ordering::Relaxed) => return Ok(()),
                Err(e) => return Err(e),
            };
            last_packet = Instant::now();
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let _ = events.send(StreamEvent::SystemDeviceChanged);
            continue;
        }

        let mut data: *mut u8 = std::ptr::null_mut();
        let mut frames: u32 = 0;
        let mut flags: u32 = 0;
        if let Err(e) = endpoint
            .capture
            .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
        {
            log::warn!("System audio read failed ({e}); reopening");
            changed.store(true, Ordering::Release);
            continue;
        }
        let count = frames as usize * endpoint.channels;
        scratch.clear();
        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
            scratch.resize(count, 0.0);
        } else {
            match endpoint.kind {
                SampleKind::F32 => {
                    scratch.extend_from_slice(std::slice::from_raw_parts(data as *const f32, count))
                }
                SampleKind::I16 => scratch.extend(
                    std::slice::from_raw_parts(data as *const i16, count)
                        .iter()
                        .map(|&s| s as f32 / 32768.0),
                ),
            }
        }
        // Release before any work: holding the shared buffer invites overruns.
        if let Err(e) = endpoint.capture.ReleaseBuffer(frames) {
            log::warn!("System audio release failed ({e}); reopening");
            changed.store(true, Ordering::Release);
            continue;
        }
        last_packet = Instant::now();
        interleaved_to_mono(&scratch, endpoint.channels, &mut mono);
        out.clear();
        if let Err(e) = endpoint.resampler.push(&mono, &mut out) {
            return Err(LoopbackError::Failed(e.to_string()));
        }
        if !timeline.send(events, std::mem::take(&mut out)) {
            break;
        }
    }
    let _ = endpoint.client.Stop();
    log::info!("System audio capture stopped");
    Ok(())
}

/// Opens the (new) default device, retrying once a second while filling
/// the timeline with silence; gives up after [`REOPEN_ATTEMPTS`].
unsafe fn reopen_endpoint(
    stop: &AtomicBool,
    events: &Sender<StreamEvent>,
    enumerator: &IMMDeviceEnumerator,
    timeline: &mut Timeline,
) -> Result<Endpoint, LoopbackError> {
    let mut last_error = None;
    for attempt in 0..REOPEN_ATTEMPTS {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if attempt > 0 {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(50));
                timeline.fill_to_now(events);
                if stop.load(Ordering::Relaxed) {
                    break;
                }
            }
        }
        match open_endpoint(enumerator) {
            Ok(endpoint) => {
                timeline.fill_to_now(events);
                log::info!("System audio moved to the new output device");
                return Ok(endpoint);
            }
            Err(e) => {
                log::warn!("Reopening system audio: {e}");
                last_error = Some(e);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| LoopbackError::Failed("System audio stopped.".into())))
}
