// Portions adapted from SpeakoFlow (https://github.com/AbhishekBarali/SpeakoFlow, commit 5a79218e), Copyright (c) 2026 Abhishek Barali, MIT License.

//! Kusema Meetings: the dual level meter (You / Others), and the check behind
//! the headphones tip.
//!
//! Each stream is measured against its own slowly decaying loudness
//! reference: a microphone without gain control and a call app's normalised
//! output are on unrelated scales, and one fixed full scale would leave one
//! row stuck low and the other stuck high. A silence gate keeps an idle
//! stream flat, so "the other side isn't being heard" stays visible.

use super::types::{MeetingLevels, SpeakerSource};

/// Samples per meter frame: 30 ms at 16 kHz.
const FRAME: usize = 480;
/// RMS at or below which a stream reads as silent.
const SILENCE_RMS: f32 = 0.004;
/// Smallest reference a stream is measured against.
const REFERENCE_FLOOR: f32 = 0.01;
/// Per 30 ms frame: halves the reference in about 7 s.
const REFERENCE_DECAY: f32 = 0.997;
const LEVEL_CURVE: f32 = 0.7;
/// Per frame, when the level falls: meters rise at once and fall slowly.
const LEVEL_RELEASE: f32 = 0.72;

#[derive(Default)]
struct StreamMeter {
    level: f32,
    reference: f32,
    partial: Vec<f32>,
}

impl StreamMeter {
    fn push(&mut self, samples: &[f32]) {
        self.partial.extend_from_slice(samples);
        let whole = self.partial.len() / FRAME * FRAME;
        for frame in self.partial[..whole].as_chunks::<FRAME>().0 {
            let rms = rms(frame);
            self.reference = next_reference(rms, self.reference.max(REFERENCE_FLOOR));
            self.level = smooth_level(self.level, stream_level(rms, self.reference));
        }
        self.partial.drain(..whole);
    }
}

/// Both meters. Fed on the session thread; read every ~66 ms for the UI.
#[derive(Default)]
pub struct LevelMeter {
    streams: [StreamMeter; 2],
}

impl LevelMeter {
    pub fn push(&mut self, source: SpeakerSource, samples: &[f32]) {
        self.streams[source.index()].push(samples);
    }

    /// A stream that stopped (system audio lost) reads as silent.
    pub fn silence(&mut self, source: SpeakerSource) {
        self.streams[source.index()].level = 0.0;
    }

    pub fn levels(&self) -> MeetingLevels {
        MeetingLevels {
            mic: self.streams[0].level,
            system: self.streams[1].level,
        }
    }
}

pub fn rms(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt()
}

fn next_reference(rms: f32, reference: f32) -> f32 {
    if rms > reference {
        rms
    } else {
        (reference * REFERENCE_DECAY).max(REFERENCE_FLOOR)
    }
}

fn stream_level(rms: f32, reference: f32) -> f32 {
    if rms <= SILENCE_RMS {
        return 0.0;
    }
    (rms / reference.max(REFERENCE_FLOOR))
        .clamp(0.0, 1.0)
        .powf(LEVEL_CURVE)
}

fn smooth_level(previous: f32, current: f32) -> f32 {
    if current >= previous {
        current
    } else {
        previous * LEVEL_RELEASE
    }
}

/* ───────────────────────── headphones tip ───────────────────────── */

/// Envelope window: 50 ms.
const WINDOW: usize = 800;
/// Windows looked at: the last 12 s.
const HISTORY: usize = 240;
/// Windows with the other side talking (and the mic hearing something)
/// needed before deciding: 4 s.
const MIN_ACTIVE: usize = 80;
/// The microphone hears the speakers a little late: up to 300 ms.
const MAX_LAG: usize = 6;
const ECHO_CORRELATION: f32 = 0.75;
const ACTIVE_RMS: f32 = 0.01;

/// Notices when the microphone is picking up the call from the speakers:
/// both streams then carry the same speech, so "Others" also lands under
/// "You". Compares the two streams' loudness envelopes over the last few
/// seconds; real echo follows the far side's speech closely, two people
/// talking don't. (Removing the echo is a later stage.)
#[derive(Default)]
pub struct EchoDetector {
    partial: [Vec<f32>; 2],
    /// One RMS per window, per stream, on the shared timeline.
    envelopes: [Vec<f32>; 2],
}

impl EchoDetector {
    /// Adds audio; returns true when echo is detected.
    pub fn push(&mut self, source: SpeakerSource, samples: &[f32]) -> bool {
        let i = source.index();
        self.partial[i].extend_from_slice(samples);
        let whole = self.partial[i].len() / WINDOW * WINDOW;
        let mut added = false;
        for window in self.partial[i][..whole].as_chunks::<WINDOW>().0 {
            self.envelopes[i].push(rms(window));
            added = true;
        }
        self.partial[i].drain(..whole);
        // Keep the two envelopes to the last HISTORY windows both have.
        let both = self.envelopes[0].len().min(self.envelopes[1].len());
        if both > 4 * HISTORY {
            let drop = both - HISTORY;
            self.envelopes[0].drain(..drop);
            self.envelopes[1].drain(..drop);
        }
        added && self.check()
    }

    fn check(&self) -> bool {
        let both = self.envelopes[0].len().min(self.envelopes[1].len());
        if both < HISTORY {
            return false;
        }
        let mic = &self.envelopes[0][both - HISTORY..both];
        let system = &self.envelopes[1][both - HISTORY..both];
        (0..=MAX_LAG).any(|lag| {
            // Mic window t + lag against system window t, where the other
            // side is talking and the mic hears something.
            let pairs: Vec<(f32, f32)> = (0..HISTORY - lag)
                .filter(|&t| system[t] > ACTIVE_RMS && mic[t + lag] > SILENCE_RMS)
                .map(|t| (log_level(mic[t + lag]), log_level(system[t])))
                .collect();
            pairs.len() >= MIN_ACTIVE && correlation(&pairs) > ECHO_CORRELATION
        })
    }
}

fn log_level(rms: f32) -> f32 {
    rms.max(1e-5).ln()
}

fn correlation(pairs: &[(f32, f32)]) -> f32 {
    let n = pairs.len() as f32;
    let (mx, my) = pairs
        .iter()
        .fold((0.0, 0.0), |(a, b), &(x, y)| (a + x / n, b + y / n));
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for &(x, y) in pairs {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx) * (x - mx);
        syy += (y - my) * (y - my);
    }
    if sxx <= f32::EPSILON || syy <= f32::EPSILON {
        return 0.0;
    }
    sxy / (sxx.sqrt() * syy.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speech-like audio: noise under a syllable-rate envelope, seeded.
    fn babble(seconds: usize, seed: u64) -> Vec<f32> {
        let mut state = seed;
        let mut next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 33) as f32 / (1u64 << 31) as f32) - 0.5
        };
        let mut envelope = 0.0f32;
        let mut target = 0.0f32;
        (0..seconds * 16_000)
            .map(|i| {
                if i % 2400 == 0 {
                    target = if next() > 0.0 {
                        0.3 + next().abs()
                    } else {
                        0.0
                    };
                }
                envelope += (target - envelope) * 0.002;
                next() * envelope
            })
            .collect()
    }

    #[test]
    fn silence_reads_flat_and_speech_moves_the_meter() {
        let mut meter = LevelMeter::default();
        meter.push(SpeakerSource::Mic, &vec![0.001; 4800]);
        assert_eq!(meter.levels().mic, 0.0);
        meter.push(SpeakerSource::System, &babble(2, 1));
        let levels = meter.levels();
        assert_eq!(levels.mic, 0.0);
        assert!(levels.system > 0.0);
        meter.silence(SpeakerSource::System);
        assert_eq!(meter.levels().system, 0.0);
    }

    #[test]
    fn each_stream_is_scaled_to_itself() {
        let mut meter = LevelMeter::default();
        let quiet: Vec<f32> = babble(6, 2).iter().map(|s| s * 0.05).collect();
        let loud = babble(6, 3);
        let (mut mic_max, mut system_max) = (0.0f32, 0.0f32);
        for (q, l) in quiet.chunks(480).zip(loud.chunks(480)) {
            meter.push(SpeakerSource::Mic, q);
            meter.push(SpeakerSource::System, l);
            mic_max = mic_max.max(meter.levels().mic);
            system_max = system_max.max(meter.levels().system);
        }
        // Both reach the top of their rows despite a 20x difference in
        // loudness: neither is stuck low.
        assert!(mic_max > 0.9, "{mic_max}");
        assert!(system_max > 0.9, "{system_max}");
    }

    #[test]
    fn echo_of_the_far_side_is_detected() {
        // The mic hears the speakers late (on and off the window grid),
        // quieter, plus room noise.
        for delay in [0usize, 800, 1200, 3000] {
            let mut detector = EchoDetector::default();
            let far = babble(20, 7);
            let mut mic = vec![0.0; delay];
            mic.extend(far.iter().map(|s| s * 0.3));
            mic.truncate(far.len());
            let room = babble(20, 99);
            let mic: Vec<f32> = mic.iter().zip(&room).map(|(m, r)| m + r * 0.002).collect();
            let mut found = false;
            for (m, s) in mic.chunks(480).zip(far.chunks(480)) {
                found |= detector.push(SpeakerSource::Mic, m);
                found |= detector.push(SpeakerSource::System, s);
            }
            assert!(found, "missed echo {delay} samples late");
        }
    }

    #[test]
    fn two_people_talking_is_not_echo() {
        let mut detector = EchoDetector::default();
        let far = babble(20, 7);
        let me = babble(20, 8);
        let mut found = false;
        for (m, s) in me.chunks(480).zip(far.chunks(480)) {
            found |= detector.push(SpeakerSource::Mic, m);
            found |= detector.push(SpeakerSource::System, s);
        }
        assert!(!found);
    }
}
