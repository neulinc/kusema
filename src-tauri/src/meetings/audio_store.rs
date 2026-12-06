//! Kusema Meetings: encrypted audio, per meeting and per stream.
//!
//! Each stream is stored as 10-second blocks, `<source>-<seq>.kma`: 16-bit
//! PCM at 16 kHz, sealed with XChaCha20-Poly1305 and bound to the meeting,
//! the stream and the block number, so blocks can't be swapped or replayed
//! into another meeting. Block `n` always starts at sample `n * BLOCK`, so a
//! stream's timeline needs no index; silence is stored as zeros.
//!
//! The block being filled is rewritten every couple of seconds (written to a
//! temporary file, then renamed), so a crash loses at most that much.
//!
//! Once the transcript is final the audio is deleted, unless the user keeps
//! it for some days: then each block is compressed losslessly (FLAC) and
//! sealed again as `<source>-<seq>.kfa`.

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::crypto::MeetingKeys;
use super::types::{SpeakerSource, RATE};

/// Samples per block: 10 s.
pub const BLOCK: u64 = 10 * RATE;
/// How much new audio before the open block is saved again: 2 s.
const PERSIST_EVERY: usize = 2 * RATE as usize;

const RAW_EXT: &str = "kma";
const FLAC_EXT: &str = "kfa";

#[derive(Clone)]
pub struct AudioVault {
    root: PathBuf,
    keys: Arc<MeetingKeys>,
}

impl AudioVault {
    pub fn new(root: PathBuf, keys: Arc<MeetingKeys>) -> Self {
        Self { root, keys }
    }

    pub fn meeting_dir(&self, meeting_id: i64) -> PathBuf {
        self.root.join(meeting_id.to_string())
    }

    fn block_path(&self, meeting_id: i64, source: SpeakerSource, seq: u64, ext: &str) -> PathBuf {
        self.meeting_dir(meeting_id)
            .join(format!("{}-{seq:06}.{ext}", source.as_db_str()))
    }

    fn context(meeting_id: i64, source: SpeakerSource, seq: u64, ext: &str) -> Vec<u8> {
        format!(
            "kusema-meeting:{meeting_id}/{}/{seq}/{ext}",
            source.as_db_str()
        )
        .into_bytes()
    }

    pub fn writer(&self, meeting_id: i64, source: SpeakerSource) -> Result<StreamWriter> {
        std::fs::create_dir_all(self.meeting_dir(meeting_id))?;
        Ok(StreamWriter {
            vault: self.clone(),
            meeting_id,
            source,
            seq: 0,
            block: Vec::with_capacity(BLOCK as usize),
            unsaved: 0,
            total: 0,
        })
    }

    /// Block numbers stored for a stream, in order, with their formats.
    fn blocks(&self, meeting_id: i64, source: SpeakerSource) -> Result<Vec<(u64, &'static str)>> {
        let dir = self.meeting_dir(meeting_id);
        let prefix = format!("{}-", source.as_db_str());
        let mut blocks = Vec::new();
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(blocks),
            Err(e) => return Err(e.into()),
        };
        for entry in entries {
            let name = entry?.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(rest) = name.strip_prefix(&prefix) else {
                continue;
            };
            let Some((seq, ext)) = rest.split_once('.') else {
                continue;
            };
            let ext = match ext {
                RAW_EXT => RAW_EXT,
                FLAC_EXT => FLAC_EXT,
                _ => continue,
            };
            if let Ok(seq) = seq.parse::<u64>() {
                blocks.push((seq, ext));
            }
        }
        blocks.sort();
        blocks.dedup_by_key(|(seq, _)| *seq);
        Ok(blocks)
    }

    /// The samples stored for a stream: every block but the last is whole.
    pub fn stream_len(&self, meeting_id: i64, source: SpeakerSource) -> Result<u64> {
        let blocks = self.blocks(meeting_id, source)?;
        let Some(&(last, _)) = blocks.last() else {
            return Ok(0);
        };
        let tail = self.read_block(meeting_id, source, last)?.len() as u64;
        Ok(last * BLOCK + tail)
    }

    fn read_block(&self, meeting_id: i64, source: SpeakerSource, seq: u64) -> Result<Vec<i16>> {
        let raw = self.block_path(meeting_id, source, seq, RAW_EXT);
        match std::fs::read(&raw) {
            Ok(sealed) => {
                let pcm = self
                    .keys
                    .open(&Self::context(meeting_id, source, seq, RAW_EXT), &sealed)
                    .with_context(|| format!("audio block {}", raw.display()))?;
                Ok(pcm
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| i16::from_le_bytes(*b))
                    .collect())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let flac = self.block_path(meeting_id, source, seq, FLAC_EXT);
                let sealed = std::fs::read(&flac)
                    .with_context(|| format!("audio block {seq} of meeting {meeting_id}"))?;
                let bytes = self
                    .keys
                    .open(&Self::context(meeting_id, source, seq, FLAC_EXT), &sealed)
                    .with_context(|| format!("audio block {}", flac.display()))?;
                decode_flac(&bytes)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Samples `start..end` of a stream, as f32. Past the stored audio is
    /// silence.
    pub fn read_range(
        &self,
        meeting_id: i64,
        source: SpeakerSource,
        start: u64,
        end: u64,
    ) -> Result<Vec<f32>> {
        if end <= start {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity((end - start) as usize);
        let mut seq = start / BLOCK;
        while seq * BLOCK < end {
            let block = match self.read_block(meeting_id, source, seq) {
                Ok(block) => block,
                Err(e) if seq * BLOCK >= self.stream_len(meeting_id, source)? => {
                    log::debug!("past the stored audio: {e:#}");
                    Vec::new()
                }
                Err(e) => return Err(e),
            };
            let block_start = seq * BLOCK;
            let from = start.saturating_sub(block_start) as usize;
            let to = ((end - block_start).min(BLOCK)) as usize;
            for i in from..to {
                out.push(block.get(i).map_or(0.0, |&s| s as f32 / 32768.0));
            }
            seq += 1;
        }
        Ok(out)
    }

    /// Compresses every block of a meeting (FLAC, then sealed again) and
    /// removes the uncompressed blocks: what "keep audio" stores.
    pub fn compress_meeting(&self, meeting_id: i64) -> Result<()> {
        for source in SpeakerSource::BOTH {
            for (seq, ext) in self.blocks(meeting_id, source)? {
                if ext != RAW_EXT {
                    continue;
                }
                let pcm = self.read_block(meeting_id, source, seq)?;
                let flac = encode_flac(&pcm)?;
                let sealed = self
                    .keys
                    .seal(&Self::context(meeting_id, source, seq, FLAC_EXT), &flac)?;
                write_atomically(&self.block_path(meeting_id, source, seq, FLAC_EXT), &sealed)?;
                std::fs::remove_file(self.block_path(meeting_id, source, seq, RAW_EXT))?;
            }
        }
        Ok(())
    }

    /// Removes a meeting's audio, if any.
    pub fn delete_meeting(&self, meeting_id: i64) -> Result<()> {
        match std::fs::remove_dir_all(self.meeting_dir(meeting_id)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(test)]
    pub fn has_audio(&self, meeting_id: i64) -> bool {
        SpeakerSource::BOTH
            .iter()
            .any(|&s| self.blocks(meeting_id, s).is_ok_and(|b| !b.is_empty()))
    }

    /// Meeting folders on disk, by id.
    pub fn meeting_ids_on_disk(&self) -> Vec<i64> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        entries
            .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
            .collect()
    }

    pub fn bytes_on_disk(&self) -> u64 {
        dir_size(&self.root)
    }
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .filter_map(|e| e.ok())
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Appends one stream's audio to its blocks.
pub struct StreamWriter {
    vault: AudioVault,
    meeting_id: i64,
    source: SpeakerSource,
    seq: u64,
    block: Vec<i16>,
    unsaved: usize,
    total: u64,
}

impl StreamWriter {
    /// Samples written so far: the stream's position on the meeting timeline.
    pub fn len(&self) -> u64 {
        self.total
    }

    pub fn append(&mut self, samples: &[f32]) -> Result<()> {
        let mut rest = samples;
        while !rest.is_empty() {
            let room = BLOCK as usize - self.block.len();
            let (now, later) = rest.split_at(room.min(rest.len()));
            self.block.extend(
                now.iter()
                    .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16),
            );
            self.unsaved += now.len();
            self.total += now.len() as u64;
            rest = later;
            if self.block.len() == BLOCK as usize {
                self.save()?;
                self.seq += 1;
                self.block.clear();
            }
        }
        if self.unsaved >= PERSIST_EVERY {
            self.save()?;
        }
        Ok(())
    }

    /// Saves the open block now: before a job that needs it is queued, and
    /// at the end.
    pub fn save(&mut self) -> Result<()> {
        if self.unsaved == 0 {
            return Ok(());
        }
        let mut pcm = Vec::with_capacity(self.block.len() * 2);
        for s in &self.block {
            pcm.extend_from_slice(&s.to_le_bytes());
        }
        let sealed = self.vault.keys.seal(
            &AudioVault::context(self.meeting_id, self.source, self.seq, RAW_EXT),
            &pcm,
        )?;
        write_atomically(
            &self
                .vault
                .block_path(self.meeting_id, self.source, self.seq, RAW_EXT),
            &sealed,
        )?;
        self.unsaved = 0;
        Ok(())
    }
}

fn encode_flac(pcm: &[i16]) -> Result<Vec<u8>> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    if pcm.is_empty() {
        return Ok(Vec::new());
    }
    let samples: Vec<i32> = pcm.iter().map(|&s| s as i32).collect();
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|e| anyhow!("FLAC config: {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(&samples, 1, 16, RATE as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, config.block_size)
        .map_err(|e| anyhow!("FLAC encode: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream
        .write(&mut sink)
        .map_err(|e| anyhow!("FLAC write: {e:?}"))?;
    Ok(sink.as_slice().to_vec())
}

fn decode_flac(bytes: &[u8]) -> Result<Vec<i16>> {
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut reader =
        claxon::FlacReader::new(std::io::Cursor::new(bytes)).context("reading kept audio")?;
    let samples = reader
        .samples()
        .map(|s| s.map(|v| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16))
        .collect::<Result<Vec<_>, _>>()
        .context("decoding kept audio")?;
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (AudioVault, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let keys = Arc::new(MeetingKeys::derive(&[9u8; 32]).unwrap());
        (AudioVault::new(dir.path().join("audio"), keys), dir)
    }

    fn tone(len: usize, hz: f32) -> Vec<f32> {
        (0..len)
            .map(|i| 0.5 * (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin())
            .collect()
    }

    fn close(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0 / 16000.0)
    }

    #[test]
    fn blocks_round_trip_across_boundaries() {
        let (vault, _dir) = vault();
        let audio = tone(25 * RATE as usize + 123, 440.0);
        let mut w = vault.writer(1, SpeakerSource::Mic).unwrap();
        for piece in audio.chunks(4_801) {
            w.append(piece).unwrap();
        }
        w.save().unwrap();
        assert_eq!(
            vault.stream_len(1, SpeakerSource::Mic).unwrap(),
            audio.len() as u64
        );
        let mid = vault
            .read_range(1, SpeakerSource::Mic, 9 * RATE, 21 * RATE)
            .unwrap();
        assert!(close(&mid, &audio[9 * RATE as usize..21 * RATE as usize]));
        // Past the end is silence, not an error.
        let past = vault
            .read_range(
                1,
                SpeakerSource::Mic,
                audio.len() as u64 - 10,
                audio.len() as u64 + 10,
            )
            .unwrap();
        assert_eq!(past.len(), 20);
        assert!(past[10..].iter().all(|&s| s == 0.0));
        // The other stream is separate.
        assert_eq!(vault.stream_len(1, SpeakerSource::System).unwrap(), 0);
    }

    #[test]
    fn files_hold_no_plain_audio_and_reject_tampering() {
        let (vault, _dir) = vault();
        // A recognisable pattern: if it were stored plainly it would show.
        let audio: Vec<f32> = (0..RATE as usize)
            .map(|i| ((i % 7) as f32) / 10.0)
            .collect();
        let mut w = vault.writer(5, SpeakerSource::System).unwrap();
        w.append(&audio).unwrap();
        w.save().unwrap();
        let path = vault.block_path(5, SpeakerSource::System, 0, RAW_EXT);
        let sealed = std::fs::read(&path).unwrap();
        let plain: Vec<u8> = audio[..64]
            .iter()
            .flat_map(|&s| ((s * 32767.0).round() as i16).to_le_bytes())
            .collect();
        assert!(!sealed.windows(16).any(|w| w == &plain[..16]));
        // A block moved to another meeting or stream doesn't open there.
        let other = vault.block_path(6, SpeakerSource::System, 0, RAW_EXT);
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::copy(&path, &other).unwrap();
        assert!(vault.read_range(6, SpeakerSource::System, 0, 100).is_err());
        // Nor with another key.
        let stranger = AudioVault::new(
            vault.root.clone(),
            Arc::new(MeetingKeys::derive(&[1u8; 32]).unwrap()),
        );
        assert!(stranger
            .read_range(5, SpeakerSource::System, 0, 100)
            .is_err());
    }

    #[test]
    fn kept_audio_is_compressed_lossless_and_still_sealed() {
        let (vault, _dir) = vault();
        let mut audio = tone(15 * RATE as usize, 220.0);
        audio.extend(std::iter::repeat_n(0.0, 5 * RATE as usize));
        let mut w = vault.writer(3, SpeakerSource::Mic).unwrap();
        w.append(&audio).unwrap();
        w.save().unwrap();
        let before = vault.bytes_on_disk();
        vault.compress_meeting(3).unwrap();
        let after = vault.bytes_on_disk();
        assert!(after < before, "{after} >= {before}");
        assert!(!vault.block_path(3, SpeakerSource::Mic, 0, RAW_EXT).exists());
        assert!(vault
            .block_path(3, SpeakerSource::Mic, 0, FLAC_EXT)
            .exists());
        let flac = std::fs::read(vault.block_path(3, SpeakerSource::Mic, 0, FLAC_EXT)).unwrap();
        assert!(!flac.windows(4).any(|w| w == b"fLaC"), "the FLAC is sealed");
        let back = vault
            .read_range(3, SpeakerSource::Mic, 0, audio.len() as u64)
            .unwrap();
        assert!(close(&back, &audio));
        vault.delete_meeting(3).unwrap();
        assert!(!vault.has_audio(3));
        assert_eq!(vault.bytes_on_disk(), 0);
    }
}
