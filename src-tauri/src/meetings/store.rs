// Portions adapted from SpeakoFlow (https://github.com/AbhishekBarali/SpeakoFlow, commit 5a79218e), Copyright (c) 2026 Abhishek Barali, MIT License.

//! Kusema Meetings: the meetings database.
//!
//! A separate SQLite file, encrypted whole with SQLCipher (pages, indexes and
//! the full-text search index alike) under a key derived from the user's
//! DPAPI-protected secret. Without the key the file is noise: no table
//! names, no words. History and the ledger are separate, unencrypted
//! databases and are not affected.

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use rusqlite_migration::{Migrations, M};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

use super::crypto::MeetingKeys;
use super::types::*;

/// The speaker columns are here from the first version: diarization (a later
/// stage) relabels "Others" into people without a migration of old rows.
static MIGRATIONS: &[M] = &[M::up(
    "CREATE TABLE meetings (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        title TEXT NOT NULL,
        started_at INTEGER NOT NULL,
        ended_at INTEGER,
        duration_ms INTEGER NOT NULL DEFAULT 0,
        status TEXT NOT NULL DEFAULT 'recording',
        system_audio INTEGER NOT NULL DEFAULT 1,
        notes TEXT NOT NULL DEFAULT '',
        audio_kept_until INTEGER
    );

    CREATE TABLE meeting_segments (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        meeting_id INTEGER NOT NULL,
        source TEXT NOT NULL,
        speaker_key TEXT NOT NULL,
        start_ms INTEGER NOT NULL,
        end_ms INTEGER NOT NULL,
        text TEXT NOT NULL,
        FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE
    );

    CREATE TABLE meeting_speakers (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        meeting_id INTEGER NOT NULL,
        speaker_key TEXT NOT NULL,
        source TEXT NOT NULL,
        display_name TEXT NOT NULL DEFAULT '',
        FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE,
        UNIQUE (meeting_id, speaker_key)
    );

    -- How far each stream has been cut into jobs: recovery re-chunks from here.
    CREATE TABLE meeting_streams (
        meeting_id INTEGER NOT NULL,
        source TEXT NOT NULL,
        chunked_until INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (meeting_id, source),
        FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE
    );

    -- Audio cut but not yet transcribed. A row leaves only in the same
    -- transaction that stores its text.
    CREATE TABLE meeting_jobs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        meeting_id INTEGER NOT NULL,
        source TEXT NOT NULL,
        start_sample INTEGER NOT NULL,
        end_sample INTEGER NOT NULL,
        attempts INTEGER NOT NULL DEFAULT 0,
        FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE
    );

    CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

    CREATE INDEX idx_meeting_segments_lookup ON meeting_segments (meeting_id, start_ms);
    CREATE INDEX idx_meeting_jobs_lookup ON meeting_jobs (meeting_id, start_sample);
    CREATE INDEX idx_meetings_started ON meetings (started_at DESC);

    -- External-content full-text index: the words are stored once, in
    -- meeting_segments; the index lives in the same encrypted file.
    CREATE VIRTUAL TABLE meeting_segments_fts USING fts5(
        text,
        content='meeting_segments',
        content_rowid='id'
    );
    CREATE TRIGGER meeting_segments_fts_insert AFTER INSERT ON meeting_segments BEGIN
        INSERT INTO meeting_segments_fts (rowid, text) VALUES (new.id, new.text);
    END;
    CREATE TRIGGER meeting_segments_fts_delete AFTER DELETE ON meeting_segments BEGIN
        INSERT INTO meeting_segments_fts (meeting_segments_fts, rowid, text)
            VALUES ('delete', old.id, old.text);
    END;
    CREATE TRIGGER meeting_segments_fts_update AFTER UPDATE OF text ON meeting_segments BEGIN
        INSERT INTO meeting_segments_fts (meeting_segments_fts, rowid, text)
            VALUES ('delete', old.id, old.text);
        INSERT INTO meeting_segments_fts (rowid, text) VALUES (new.id, new.text);
    END;",
)];

const MEETING_COLUMNS: &str = "m.id, m.title, m.started_at, m.ended_at, m.duration_ms, m.status,
    m.system_audio, m.notes, m.audio_kept_until,
    (SELECT COUNT(*) FROM meeting_segments s WHERE s.meeting_id = m.id),
    (SELECT COUNT(*) FROM meeting_jobs j WHERE j.meeting_id = m.id)";

/// A new segment's text, for [`MeetingStore::commit_job`].
pub struct NewText<'a>(pub &'a str);

#[derive(Clone)]
pub struct MeetingStore {
    path: PathBuf,
    key: Arc<Zeroizing<String>>,
}

impl MeetingStore {
    /// Opens (creating if needed) the encrypted database at `path`.
    pub fn open(path: &Path, keys: &MeetingKeys) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let store = Self {
            path: path.to_path_buf(),
            key: Arc::new(keys.sqlcipher_pragma()),
        };
        let mut conn = store.connection()?;
        Migrations::new(MIGRATIONS.to_vec())
            .to_latest(&mut conn)
            .context("migrating the meetings database")?;
        Ok(store)
    }

    #[cfg(test)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connection(&self) -> Result<Connection> {
        let conn = Connection::open(&self.path)
            .with_context(|| format!("opening {}", self.path.display()))?;
        // The key must come first: nothing can be read before it.
        conn.execute_batch(&format!("PRAGMA key = {};", self.key.as_str()))?;
        // A wrong key only shows on the first read.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(()))
            .context("the meetings database can't be read with this key")?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "secure_delete", true)?;
        Ok(conn)
    }

    /* ─────────────────────────── lifecycle ─────────────────────────── */

    pub fn create_meeting(&self, title: &str, started_at: i64, system_audio: bool) -> Result<i64> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO meetings (title, started_at, status, system_audio) VALUES (?1, ?2, ?3, ?4)",
            params![title, started_at, MeetingStatus::Recording.as_db_str(), system_audio],
        )?;
        let id = tx.last_insert_rowid();
        for source in SpeakerSource::BOTH {
            tx.execute(
                "INSERT INTO meeting_speakers (meeting_id, speaker_key, source) VALUES (?1, ?2, ?3)",
                params![id, source.default_speaker_key(), source.as_db_str()],
            )?;
            tx.execute(
                "INSERT INTO meeting_streams (meeting_id, source) VALUES (?1, ?2)",
                params![id, source.as_db_str()],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn set_system_audio(&self, meeting_id: i64, captured: bool) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET system_audio = ?2 WHERE id = ?1",
            params![meeting_id, captured],
        )?;
        Ok(())
    }

    pub fn set_duration(&self, meeting_id: i64, duration_ms: i64) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET duration_ms = MAX(duration_ms, ?2) WHERE id = ?1",
            params![meeting_id, duration_ms],
        )?;
        Ok(())
    }

    /// Capture ended: the rest of the transcript is made from the audio.
    pub fn finish_capture(&self, meeting_id: i64, ended_at: i64, duration_ms: i64) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET ended_at = ?2, duration_ms = MAX(duration_ms, ?3), status = ?4
              WHERE id = ?1",
            params![
                meeting_id,
                ended_at,
                duration_ms,
                MeetingStatus::Processing.as_db_str()
            ],
        )?;
        Ok(())
    }

    pub fn set_status(&self, meeting_id: i64, status: MeetingStatus) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET status = ?2 WHERE id = ?1",
            params![meeting_id, status.as_db_str()],
        )?;
        Ok(())
    }

    /// Marks the meeting complete, unless audio is still waiting to be
    /// transcribed. Returns whether it is complete.
    pub fn complete_if_transcribed(&self, meeting_id: i64) -> Result<bool> {
        let changed = self.connection()?.execute(
            "UPDATE meetings SET status = ?2
              WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM meeting_jobs WHERE meeting_id = ?1)",
            params![meeting_id, MeetingStatus::Complete.as_db_str()],
        )?;
        Ok(changed > 0)
    }

    /// Meetings that were recording or finishing when Kusema stopped: marked
    /// interrupted, with an end time from the audio. Returns their ids. Call
    /// once at startup, before anything else.
    pub fn reconcile_interrupted(&self) -> Result<Vec<i64>> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        let ids = {
            let mut stmt = tx.prepare("SELECT id FROM meetings WHERE status IN (?1, ?2)")?;
            let rows = stmt.query_map(
                params![
                    MeetingStatus::Recording.as_db_str(),
                    MeetingStatus::Processing.as_db_str()
                ],
                |row| row.get::<_, i64>(0),
            )?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        tx.execute(
            "UPDATE meetings
                SET status = ?1,
                    ended_at = COALESCE(ended_at, started_at + duration_ms)
              WHERE status IN (?2, ?3)",
            params![
                MeetingStatus::Interrupted.as_db_str(),
                MeetingStatus::Recording.as_db_str(),
                MeetingStatus::Processing.as_db_str()
            ],
        )?;
        tx.commit()?;
        Ok(ids)
    }

    /* ─────────────────────────── jobs ─────────────────────────── */

    /// Queues a stretch for transcription and moves the stream's chunked
    /// mark to its end, in one transaction.
    pub fn add_job(
        &self,
        meeting_id: i64,
        source: SpeakerSource,
        start_sample: u64,
        end_sample: u64,
    ) -> Result<MeetingJob> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO meeting_jobs (meeting_id, source, start_sample, end_sample)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                meeting_id,
                source.as_db_str(),
                start_sample as i64,
                end_sample as i64
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE meeting_streams SET chunked_until = MAX(chunked_until, ?3)
              WHERE meeting_id = ?1 AND source = ?2",
            params![meeting_id, source.as_db_str(), end_sample as i64],
        )?;
        tx.commit()?;
        Ok(MeetingJob {
            id,
            meeting_id,
            source,
            start_sample,
            end_sample,
        })
    }

    pub fn chunked_until(&self, meeting_id: i64, source: SpeakerSource) -> Result<u64> {
        let value: Option<i64> = self
            .connection()?
            .query_row(
                "SELECT chunked_until FROM meeting_streams WHERE meeting_id = ?1 AND source = ?2",
                params![meeting_id, source.as_db_str()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.unwrap_or(0).max(0) as u64)
    }

    /// Jobs still to do, oldest audio first.
    pub fn pending_jobs(&self, meeting_id: i64) -> Result<Vec<MeetingJob>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT id, source, start_sample, end_sample FROM meeting_jobs
              WHERE meeting_id = ?1 ORDER BY start_sample, source",
        )?;
        let rows = stmt.query_map(params![meeting_id], |row| {
            Ok(MeetingJob {
                id: row.get(0)?,
                meeting_id,
                source: SpeakerSource::from_db_str(&row.get::<_, String>(1)?),
                start_sample: row.get::<_, i64>(2)?.max(0) as u64,
                end_sample: row.get::<_, i64>(3)?.max(0) as u64,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn note_attempt(&self, job_id: i64) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meeting_jobs SET attempts = attempts + 1 WHERE id = ?1",
            params![job_id],
        )?;
        Ok(())
    }

    /// Stores a job's text (none when the stretch had no words) and removes
    /// the job, in one transaction.
    pub fn commit_job(
        &self,
        job: &MeetingJob,
        text: Option<NewText>,
    ) -> Result<Option<MeetingSegment>> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        let segment = match text {
            Some(NewText(text)) if !text.trim().is_empty() => {
                let text = text.trim();
                tx.execute(
                    "INSERT INTO meeting_segments (meeting_id, source, speaker_key, start_ms, end_ms, text)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        job.meeting_id,
                        job.source.as_db_str(),
                        job.source.default_speaker_key(),
                        job.start_ms(),
                        job.end_ms(),
                        text
                    ],
                )?;
                Some(MeetingSegment {
                    id: tx.last_insert_rowid(),
                    meeting_id: job.meeting_id,
                    source: job.source,
                    speaker_key: job.source.default_speaker_key().to_string(),
                    start_ms: job.start_ms(),
                    end_ms: job.end_ms(),
                    text: text.to_string(),
                })
            }
            _ => None,
        };
        tx.execute("DELETE FROM meeting_jobs WHERE id = ?1", params![job.id])?;
        tx.commit()?;
        Ok(segment)
    }

    /* ─────────────────────────── reads ─────────────────────────── */

    pub fn list_meetings(&self, limit: u32, offset: u32) -> Result<PagedMeetings> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {MEETING_COLUMNS} FROM meetings m
              ORDER BY m.started_at DESC, m.id DESC LIMIT ?1 OFFSET ?2"
        ))?;
        let mut meetings = stmt
            .query_map(params![limit + 1, offset], row_to_meeting)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let has_more = meetings.len() > limit as usize;
        meetings.truncate(limit as usize);
        Ok(PagedMeetings { meetings, has_more })
    }

    pub fn get_meeting(&self, meeting_id: i64) -> Result<Option<Meeting>> {
        Ok(self
            .connection()?
            .query_row(
                &format!("SELECT {MEETING_COLUMNS} FROM meetings m WHERE m.id = ?1"),
                params![meeting_id],
                row_to_meeting,
            )
            .optional()?)
    }

    #[cfg(test)]
    pub fn all_meeting_ids(&self) -> Result<Vec<i64>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare("SELECT id FROM meetings ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Segments in time order, a page at a time.
    pub fn segments(&self, meeting_id: i64, limit: u32, offset: u32) -> Result<PagedSegments> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, source, speaker_key, start_ms, end_ms, text
               FROM meeting_segments WHERE meeting_id = ?1
              ORDER BY start_ms, source, id LIMIT ?2 OFFSET ?3",
        )?;
        let mut segments = stmt
            .query_map(params![meeting_id, limit + 1, offset], row_to_segment)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let has_more = segments.len() > limit as usize;
        segments.truncate(limit as usize);
        Ok(PagedSegments { segments, has_more })
    }

    /// Full-text search over every transcript. Each word is matched as a
    /// prefix ("budg" finds "budget").
    pub fn search(&self, query: &str, limit: u32) -> Result<Vec<MeetingSegment>> {
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| {
                t.chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>()
            })
            .filter(|t| !t.is_empty())
            .map(|t| format!("\"{t}\"*"))
            .collect();
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT s.id, s.meeting_id, s.source, s.speaker_key, s.start_ms, s.end_ms, s.text
               FROM meeting_segments_fts f JOIN meeting_segments s ON s.id = f.rowid
              WHERE meeting_segments_fts MATCH ?1
              ORDER BY rank LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![terms.join(" "), limit], row_to_segment)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /* ─────────────────────────── edits ─────────────────────────── */

    pub fn set_notes(&self, meeting_id: i64, notes: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET notes = ?2 WHERE id = ?1",
            params![meeting_id, notes],
        )?;
        Ok(())
    }

    pub fn rename(&self, meeting_id: i64, title: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET title = ?2 WHERE id = ?1",
            params![meeting_id, title],
        )?;
        Ok(())
    }

    pub fn set_audio_kept_until(&self, meeting_id: i64, until: Option<i64>) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET audio_kept_until = ?2 WHERE id = ?1",
            params![meeting_id, until],
        )?;
        Ok(())
    }

    /// Complete meetings whose kept audio is due for deletion at `now`.
    pub fn audio_due(&self, now: i64) -> Result<Vec<i64>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT id FROM meetings
              WHERE status = ?1 AND audio_kept_until IS NOT NULL AND audio_kept_until <= ?2",
        )?;
        let rows = stmt.query_map(params![MeetingStatus::Complete.as_db_str(), now], |row| {
            row.get(0)
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Kept audio's deletion dates, brought forward to at most `max_until`
    /// (an administrator lowered the limit).
    pub fn cap_audio_kept_until(&self, max_until: i64) -> Result<usize> {
        Ok(self.connection()?.execute(
            "UPDATE meetings SET audio_kept_until = ?1
              WHERE audio_kept_until IS NOT NULL AND audio_kept_until > ?1",
            params![max_until],
        )?)
    }

    /// Deletes a meeting and everything in the database about it (the
    /// caller removes its audio after this commits). Returns whether it
    /// existed.
    pub fn delete_meeting(&self, meeting_id: i64) -> Result<bool> {
        let changed = self
            .connection()?
            .execute("DELETE FROM meetings WHERE id = ?1", params![meeting_id])?;
        Ok(changed > 0)
    }

    /// Deletes every meeting except `keep` (the one recording, if any).
    /// Returns the ids deleted.
    pub fn delete_all(&self, keep: Option<i64>) -> Result<Vec<i64>> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        let ids = {
            let mut stmt = tx.prepare("SELECT id FROM meetings WHERE id IS NOT ?1")?;
            let rows = stmt.query_map(params![keep], |row| row.get::<_, i64>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        tx.execute("DELETE FROM meetings WHERE id IS NOT ?1", params![keep])?;
        tx.commit()?;
        if keep.is_none() {
            // Nothing left: give the space back.
            let _ = self.connection()?.execute_batch("VACUUM;");
        }
        Ok(ids)
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .connection()?
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.connection()?.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// The database's size on disk, write-ahead log included.
    pub fn bytes_on_disk(&self) -> u64 {
        ["", "-wal", "-shm"]
            .iter()
            .filter_map(|suffix| {
                let mut p = self.path.clone().into_os_string();
                p.push(suffix);
                std::fs::metadata(PathBuf::from(p)).ok()
            })
            .map(|m| m.len())
            .sum()
    }
}

fn row_to_meeting(row: &rusqlite::Row<'_>) -> rusqlite::Result<Meeting> {
    Ok(Meeting {
        id: row.get(0)?,
        title: row.get(1)?,
        started_at: row.get(2)?,
        ended_at: row.get(3)?,
        duration_ms: row.get(4)?,
        status: MeetingStatus::from_db_str(&row.get::<_, String>(5)?),
        system_audio: row.get(6)?,
        notes: row.get(7)?,
        audio_kept_until: row.get(8)?,
        segment_count: row.get(9)?,
        pending_chunks: row.get(10)?,
    })
}

fn row_to_segment(row: &rusqlite::Row<'_>) -> rusqlite::Result<MeetingSegment> {
    Ok(MeetingSegment {
        id: row.get(0)?,
        meeting_id: row.get(1)?,
        source: SpeakerSource::from_db_str(&row.get::<_, String>(2)?),
        speaker_key: row.get(3)?,
        start_ms: row.get(4)?,
        end_ms: row.get(5)?,
        text: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn temp_store() -> (MeetingStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let keys = MeetingKeys::derive(&[3u8; 32]).unwrap();
        let store = MeetingStore::open(&dir.path().join("meetings.db"), &keys).unwrap();
        (store, dir)
    }

    fn job(store: &MeetingStore, id: i64, source: SpeakerSource, s: u64, e: u64) -> MeetingJob {
        store.add_job(id, source, s * RATE, e * RATE).unwrap()
    }

    #[test]
    fn create_list_and_read_back() {
        let (store, _dir) = temp_store();
        let a = store.create_meeting("First", 1_000, true).unwrap();
        let b = store.create_meeting("Second", 2_000, false).unwrap();
        let page = store.list_meetings(1, 0).unwrap();
        assert!(page.has_more);
        assert_eq!(page.meetings[0].id, b);
        let page = store.list_meetings(1, 1).unwrap();
        assert!(!page.has_more);
        assert_eq!(page.meetings[0].id, a);
        let m = store.get_meeting(a).unwrap().unwrap();
        assert_eq!(m.status, MeetingStatus::Recording);
        assert!(m.system_audio);
    }

    #[test]
    fn jobs_become_segments_atomically_and_in_order() {
        let (store, _dir) = temp_store();
        let id = store.create_meeting("M", 0, true).unwrap();
        let j1 = job(&store, id, SpeakerSource::System, 5, 10);
        let j0 = job(&store, id, SpeakerSource::Mic, 0, 6);
        assert_eq!(
            store.chunked_until(id, SpeakerSource::Mic).unwrap(),
            6 * RATE
        );
        let pending = store.pending_jobs(id).unwrap();
        assert_eq!(pending, vec![j0, j1]);
        assert!(!store.complete_if_transcribed(id).unwrap());

        let seg = store
            .commit_job(&j0, Some(NewText(" hello there ")))
            .unwrap()
            .unwrap();
        assert_eq!(seg.text, "hello there");
        assert_eq!(seg.speaker_key, "me");
        assert!(store
            .commit_job(&j1, Some(NewText("  ")))
            .unwrap()
            .is_none());
        assert!(store.pending_jobs(id).unwrap().is_empty());
        assert!(store.complete_if_transcribed(id).unwrap());

        let page = store.segments(id, 10, 0).unwrap();
        assert_eq!(page.segments.len(), 1);
        assert_eq!(
            (page.segments[0].start_ms, page.segments[0].end_ms),
            (0, 6000)
        );
    }

    #[test]
    fn segment_paging() {
        let (store, _dir) = temp_store();
        let id = store.create_meeting("M", 0, true).unwrap();
        for i in 0..5 {
            let j = job(&store, id, SpeakerSource::Mic, i * 5, i * 5 + 5);
            store
                .commit_job(&j, Some(NewText(&format!("part {i}"))))
                .unwrap();
        }
        let first = store.segments(id, 3, 0).unwrap();
        assert!(first.has_more);
        assert_eq!(first.segments[2].text, "part 2");
        let rest = store.segments(id, 3, 3).unwrap();
        assert!(!rest.has_more);
        assert_eq!(rest.segments.len(), 2);
    }

    #[test]
    fn search_finds_words_by_prefix_and_forgets_deleted_ones() {
        let (store, _dir) = temp_store();
        let id = store.create_meeting("M", 0, true).unwrap();
        let j = job(&store, id, SpeakerSource::System, 0, 5);
        store
            .commit_job(&j, Some(NewText("The quarterly budget is approved")))
            .unwrap();
        assert_eq!(store.search("budg", 10).unwrap().len(), 1);
        assert_eq!(store.search("quarterly approved", 10).unwrap().len(), 1);
        assert!(store
            .search("\"; DROP TABLE meetings; --", 10)
            .unwrap()
            .is_empty());
        store.delete_meeting(id).unwrap();
        assert!(store.search("budget", 10).unwrap().is_empty());
    }

    #[test]
    fn reconcile_marks_unfinished_meetings_interrupted() {
        let (store, _dir) = temp_store();
        let live = store.create_meeting("Live", 1_000, true).unwrap();
        store.set_duration(live, 60_000).unwrap();
        let finishing = store.create_meeting("Finishing", 2_000, true).unwrap();
        store.finish_capture(finishing, 9_000, 7_000).unwrap();
        let done = store.create_meeting("Done", 3_000, true).unwrap();
        store.finish_capture(done, 4_000, 1_000).unwrap();
        store.complete_if_transcribed(done).unwrap();

        let ids = store.reconcile_interrupted().unwrap();
        assert_eq!(ids, vec![live, finishing]);
        let m = store.get_meeting(live).unwrap().unwrap();
        assert_eq!(m.status, MeetingStatus::Interrupted);
        assert_eq!(m.ended_at, Some(61_000));
        assert_eq!(
            store.get_meeting(done).unwrap().unwrap().status,
            MeetingStatus::Complete
        );
    }

    #[test]
    fn delete_one_and_delete_all() {
        let (store, _dir) = temp_store();
        let a = store.create_meeting("A", 0, true).unwrap();
        let b = store.create_meeting("B", 1, true).unwrap();
        let c = store.create_meeting("C", 2, true).unwrap();
        let j = job(&store, a, SpeakerSource::Mic, 0, 5);
        store.commit_job(&j, Some(NewText("words"))).unwrap();
        job(&store, a, SpeakerSource::Mic, 5, 10);
        assert!(store.delete_meeting(a).unwrap());
        assert!(!store.delete_meeting(a).unwrap());
        assert!(store.pending_jobs(a).unwrap().is_empty());
        assert_eq!(store.delete_all(Some(c)).unwrap(), vec![b]);
        assert_eq!(store.all_meeting_ids().unwrap(), vec![c]);
        assert_eq!(store.delete_all(None).unwrap(), vec![c]);
        assert!(store.all_meeting_ids().unwrap().is_empty());
    }

    #[test]
    fn audio_retention_dates() {
        let (store, _dir) = temp_store();
        let id = store.create_meeting("A", 0, true).unwrap();
        store.complete_if_transcribed(id).unwrap();
        store.set_audio_kept_until(id, Some(10_000)).unwrap();
        assert!(store.audio_due(9_999).unwrap().is_empty());
        assert_eq!(store.cap_audio_kept_until(5_000).unwrap(), 1);
        assert_eq!(store.audio_due(5_000).unwrap(), vec![id]);
    }

    /// The whole file is encrypted, search index included: no table names,
    /// no transcript words, no index terms appear in it, and it can't be
    /// opened without the key or with another one.
    #[test]
    fn database_is_unreadable_without_the_key() {
        let (store, dir) = temp_store();
        let id = store
            .create_meeting("Confidential merger call", 0, true)
            .unwrap();
        for i in 0..20 {
            let j = job(&store, id, SpeakerSource::System, i * 5, i * 5 + 5);
            store
                .commit_job(&j, Some(NewText("zebrafinch acquisition pineapple")))
                .unwrap();
        }
        // Fold the write-ahead log into the main file, then read every byte.
        store
            .connection()
            .unwrap()
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
        let mut bytes = Vec::new();
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            bytes.extend(std::fs::read(entry.unwrap().path()).unwrap());
        }
        assert!(bytes.len() > 4096);
        for needle in [
            &b"SQLite format 3"[..],
            b"zebrafinch",
            b"pineapple",
            b"Confidential",
            b"meeting_segments_fts",
            b"CREATE TABLE",
        ] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle),
                "found {:?} in the encrypted file",
                String::from_utf8_lossy(needle)
            );
        }

        // Plain SQLite (no key) can't read it, not even the FTS index.
        let plain = Connection::open(store.path()).unwrap();
        assert!(plain
            .query_row("SELECT count(*) FROM meeting_segments_fts", [], |r| r
                .get::<_, i64>(0))
            .is_err());
        // Nor can another key.
        let other = MeetingKeys::derive(&[4u8; 32]).unwrap();
        assert!(MeetingStore::open(store.path(), &other).is_err());
        // The right key reads it, through the index.
        let keys = MeetingKeys::derive(&[3u8; 32]).unwrap();
        let again = MeetingStore::open(store.path(), &keys).unwrap();
        assert_eq!(again.search("zebrafinch", 100).unwrap().len(), 20);
    }

    #[test]
    fn meta_round_trip() {
        let (store, _dir) = temp_store();
        assert_eq!(store.meta("k").unwrap(), None);
        store.set_meta("k", "1").unwrap();
        store.set_meta("k", "2").unwrap();
        assert_eq!(store.meta("k").unwrap().as_deref(), Some("2"));
    }
}
