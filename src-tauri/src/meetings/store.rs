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

use super::ask::MeetingQuestion;
use super::crypto::MeetingKeys;
use super::templates::CustomTemplate;
use super::types::*;

/// The speaker columns are here from the first version: diarization (a later
/// stage) relabels "Others" into people without a migration of old rows.
static MIGRATIONS: &[M] = &[
    M::up(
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
    ),
    // Stage 2: notes, templates, questions, tags, the accuracy pass. Titles
    // of meetings from before stay as they are (not replaced by notes).
    M::up(
        "ALTER TABLE meetings ADD COLUMN ai_notes TEXT NOT NULL DEFAULT '';
    ALTER TABLE meetings ADD COLUMN ai_notes_template TEXT NOT NULL DEFAULT '';
    ALTER TABLE meetings ADD COLUMN ai_notes_at INTEGER;
    ALTER TABLE meetings ADD COLUMN template_id TEXT NOT NULL DEFAULT '';
    ALTER TABLE meetings ADD COLUMN title_auto INTEGER NOT NULL DEFAULT 1;
    ALTER TABLE meetings ADD COLUMN local_ai_only INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE meetings ADD COLUMN matter TEXT NOT NULL DEFAULT '';
    ALTER TABLE meetings ADD COLUMN accuracy TEXT NOT NULL DEFAULT 'none';
    UPDATE meetings SET title_auto = 0;

    CREATE TABLE meeting_tags (
        meeting_id INTEGER NOT NULL,
        tag TEXT NOT NULL,
        PRIMARY KEY (meeting_id, tag),
        FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE
    );
    CREATE INDEX idx_meeting_tags_tag ON meeting_tags (tag);

    -- Custom note templates: meeting content, so in this encrypted file.
    CREATE TABLE note_templates (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        sections TEXT NOT NULL DEFAULT '[]',
        instructions TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL
    );

    CREATE TABLE meeting_questions (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        meeting_id INTEGER NOT NULL,
        question TEXT NOT NULL,
        answer TEXT NOT NULL,
        asked_at INTEGER NOT NULL,
        complete INTEGER NOT NULL DEFAULT 1,
        FOREIGN KEY (meeting_id) REFERENCES meetings(id) ON DELETE CASCADE
    );
    CREATE INDEX idx_meeting_questions ON meeting_questions (meeting_id, asked_at);",
    ),
];

const MEETING_COLUMNS: &str = "m.id, m.title, m.started_at, m.ended_at, m.duration_ms, m.status,
    m.system_audio, m.notes, m.audio_kept_until,
    (SELECT COUNT(*) FROM meeting_segments s WHERE s.meeting_id = m.id),
    (SELECT COUNT(*) FROM meeting_jobs j WHERE j.meeting_id = m.id),
    m.ai_notes, m.ai_notes_template, m.ai_notes_at, m.template_id, m.title_auto,
    m.local_ai_only, m.matter, m.accuracy,
    (SELECT group_concat(t.tag, char(31)) FROM
        (SELECT tag FROM meeting_tags WHERE meeting_id = m.id ORDER BY tag) t)";

/// Longest tag, and most tags on one meeting.
const MAX_TAG_CHARS: usize = 40;
const MAX_TAGS: usize = 20;

/// Tags as stored: trimmed, without separators, case kept, duplicates
/// (ignoring case) dropped.
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag: String = tag
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim()
            .trim_start_matches('#')
            .trim()
            .chars()
            .take(MAX_TAG_CHARS)
            .collect();
        if !tag.is_empty() && !out.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
            out.push(tag);
        }
        if out.len() == MAX_TAGS {
            break;
        }
    }
    out
}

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

    #[cfg(test)]
    pub fn list_meetings(&self, limit: u32, offset: u32) -> Result<PagedMeetings> {
        self.list_meetings_tagged(limit, offset, None)
    }

    /// Meetings newest first; with `tag`, only those carrying it (any case).
    pub fn list_meetings_tagged(
        &self,
        limit: u32,
        offset: u32,
        tag: Option<&str>,
    ) -> Result<PagedMeetings> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {MEETING_COLUMNS} FROM meetings m
              WHERE ?3 IS NULL OR EXISTS (SELECT 1 FROM meeting_tags t
                    WHERE t.meeting_id = m.id AND t.tag = ?3 COLLATE NOCASE)
              ORDER BY m.started_at DESC, m.id DESC LIMIT ?1 OFFSET ?2"
        ))?;
        let tag = tag.map(str::trim).filter(|t| !t.is_empty());
        let mut meetings = stmt
            .query_map(params![limit + 1, offset, tag], row_to_meeting)?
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
            "UPDATE meetings SET title = ?2, title_auto = 0 WHERE id = ?1",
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

    /* ─────────────────────────── stage 2 ─────────────────────────── */

    /// Every segment of a meeting, in time order (notes and questions).
    pub fn all_segments(&self, meeting_id: i64) -> Result<Vec<MeetingSegment>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, source, speaker_key, start_ms, end_ms, text
               FROM meeting_segments WHERE meeting_id = ?1
              ORDER BY start_ms, source, id",
        )?;
        let rows = stmt.query_map(params![meeting_id], row_to_segment)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Segment ids of one meeting matching an FTS5 expression, best first.
    pub fn search_in_meeting(&self, meeting_id: i64, fts: &str, limit: u32) -> Result<Vec<i64>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT s.id FROM meeting_segments_fts f JOIN meeting_segments s ON s.id = f.rowid
              WHERE meeting_segments_fts MATCH ?1 AND s.meeting_id = ?2
              ORDER BY rank LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![fts, meeting_id, limit], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Replaces a meeting's whole transcript in one transaction (the
    /// accuracy pass): the old text stays until the new is all in.
    pub fn replace_segments(&self, meeting_id: i64, segments: &[NewSegment]) -> Result<()> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM meeting_segments WHERE meeting_id = ?1",
            params![meeting_id],
        )?;
        for seg in segments.iter().filter(|s| !s.text.trim().is_empty()) {
            tx.execute(
                "INSERT INTO meeting_segments (meeting_id, source, speaker_key, start_ms, end_ms, text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    meeting_id,
                    seg.source.as_db_str(),
                    seg.source.default_speaker_key(),
                    seg.start_ms,
                    seg.end_ms,
                    seg.text.trim()
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn speakers(&self, meeting_id: i64) -> Result<Vec<MeetingSpeaker>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT speaker_key, source, display_name FROM meeting_speakers
              WHERE meeting_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![meeting_id], |row| {
            Ok(MeetingSpeaker {
                speaker_key: row.get(0)?,
                source: SpeakerSource::from_db_str(&row.get::<_, String>(1)?),
                display_name: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// (speaker key, name), for labelling transcripts.
    pub fn speaker_names(&self, meeting_id: i64) -> Result<Vec<(String, String)>> {
        Ok(self
            .speakers(meeting_id)?
            .into_iter()
            .map(|s| (s.speaker_key, s.display_name))
            .collect())
    }

    pub fn rename_speaker(&self, meeting_id: i64, speaker_key: &str, name: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meeting_speakers SET display_name = ?3 WHERE meeting_id = ?1 AND speaker_key = ?2",
            params![meeting_id, speaker_key, name.trim()],
        )?;
        Ok(())
    }

    /// Stores generated notes; with `title`, also the title, unless the
    /// user has given the meeting one.
    pub fn set_ai_notes(
        &self,
        meeting_id: i64,
        notes: &str,
        template_id: &str,
        at: i64,
        title: Option<&str>,
    ) -> Result<()> {
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE meetings SET ai_notes = ?2, ai_notes_template = ?3, ai_notes_at = ?4 WHERE id = ?1",
            params![meeting_id, notes, template_id, at],
        )?;
        if let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) {
            tx.execute(
                "UPDATE meetings SET title = ?2 WHERE id = ?1 AND title_auto = 1",
                params![meeting_id, title],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The user's edits to the generated notes.
    pub fn edit_ai_notes(&self, meeting_id: i64, notes: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET ai_notes = ?2 WHERE id = ?1",
            params![meeting_id, notes],
        )?;
        Ok(())
    }

    pub fn set_template(&self, meeting_id: i64, template_id: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET template_id = ?2 WHERE id = ?1",
            params![meeting_id, template_id],
        )?;
        Ok(())
    }

    pub fn set_local_ai_only(&self, meeting_id: i64, on: bool) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET local_ai_only = ?2 WHERE id = ?1",
            params![meeting_id, on],
        )?;
        Ok(())
    }

    pub fn set_matter(&self, meeting_id: i64, matter: &str) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET matter = ?2 WHERE id = ?1",
            params![meeting_id, matter.trim()],
        )?;
        Ok(())
    }

    pub fn set_accuracy(&self, meeting_id: i64, status: AccuracyStatus) -> Result<()> {
        self.connection()?.execute(
            "UPDATE meetings SET accuracy = ?2 WHERE id = ?1",
            params![meeting_id, status.as_db_str()],
        )?;
        Ok(())
    }

    /// Complete meetings whose accuracy pass hasn't run yet (it resumes at
    /// startup).
    pub fn accuracy_pending(&self) -> Result<Vec<i64>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT id FROM meetings WHERE accuracy = 'pending' AND status = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map(params![MeetingStatus::Complete.as_db_str()], |row| {
            row.get(0)
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Replaces a meeting's tags; returns them as stored.
    pub fn set_tags(&self, meeting_id: i64, tags: &[String]) -> Result<Vec<String>> {
        let tags = clean_tags(tags);
        let mut conn = self.connection()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM meeting_tags WHERE meeting_id = ?1",
            params![meeting_id],
        )?;
        for tag in &tags {
            tx.execute(
                "INSERT INTO meeting_tags (meeting_id, tag) VALUES (?1, ?2)",
                params![meeting_id, tag],
            )?;
        }
        tx.commit()?;
        Ok(tags)
    }

    /// Every tag in use, for the filter.
    pub fn all_tags(&self) -> Result<Vec<String>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT tag FROM meeting_tags GROUP BY tag COLLATE NOCASE ORDER BY tag COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn templates(&self) -> Result<Vec<CustomTemplate>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, sections, instructions FROM note_templates ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = stmt.query_map([], row_to_template)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn template(&self, id: i64) -> Result<Option<CustomTemplate>> {
        Ok(self
            .connection()?
            .query_row(
                "SELECT id, name, sections, instructions FROM note_templates WHERE id = ?1",
                params![id],
                row_to_template,
            )
            .optional()?)
    }

    /// Saves a template (new when its id is 0); returns its id.
    pub fn save_template(&self, template: &CustomTemplate, now: i64) -> Result<i64> {
        let conn = self.connection()?;
        let sections = serde_json::to_string(&template.sections)?;
        if template.id > 0 {
            let changed = conn.execute(
                "UPDATE note_templates SET name = ?2, sections = ?3, instructions = ?4 WHERE id = ?1",
                params![template.id, template.name, sections, template.instructions],
            )?;
            if changed > 0 {
                return Ok(template.id);
            }
        }
        conn.execute(
            "INSERT INTO note_templates (name, sections, instructions, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![template.name, sections, template.instructions, now],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_template(&self, id: i64) -> Result<()> {
        self.connection()?
            .execute("DELETE FROM note_templates WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_question(
        &self,
        meeting_id: i64,
        question: &str,
        answer: &str,
        asked_at: i64,
        complete: bool,
    ) -> Result<MeetingQuestion> {
        let conn = self.connection()?;
        conn.execute(
            "INSERT INTO meeting_questions (meeting_id, question, answer, asked_at, complete)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![meeting_id, question, answer, asked_at, complete],
        )?;
        Ok(MeetingQuestion {
            id: conn.last_insert_rowid(),
            meeting_id,
            question: question.to_string(),
            answer: answer.to_string(),
            asked_at,
            complete,
        })
    }

    /// A meeting's questions, oldest first.
    pub fn questions(&self, meeting_id: i64) -> Result<Vec<MeetingQuestion>> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare(
            "SELECT id, meeting_id, question, answer, asked_at, complete FROM meeting_questions
              WHERE meeting_id = ?1 ORDER BY asked_at, id",
        )?;
        let rows = stmt.query_map(params![meeting_id], |row| {
            Ok(MeetingQuestion {
                id: row.get(0)?,
                meeting_id: row.get(1)?,
                question: row.get(2)?,
                answer: row.get(3)?,
                asked_at: row.get(4)?,
                complete: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn clear_questions(&self, meeting_id: i64) -> Result<()> {
        self.connection()?.execute(
            "DELETE FROM meeting_questions WHERE meeting_id = ?1",
            params![meeting_id],
        )?;
        Ok(())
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
        ai_notes: row.get(11)?,
        ai_notes_template: row.get(12)?,
        ai_notes_at: row.get(13)?,
        template_id: row.get(14)?,
        title_auto: row.get(15)?,
        local_ai_only: row.get(16)?,
        matter: row.get(17)?,
        accuracy: AccuracyStatus::from_db_str(&row.get::<_, String>(18)?),
        tags: row
            .get::<_, Option<String>>(19)?
            .map(|t| t.split('\u{1f}').map(str::to_string).collect())
            .unwrap_or_default(),
    })
}

fn row_to_template(row: &rusqlite::Row<'_>) -> rusqlite::Result<CustomTemplate> {
    Ok(CustomTemplate {
        id: row.get(0)?,
        name: row.get(1)?,
        sections: serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or_default(),
        instructions: row.get(3)?,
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

    #[test]
    fn tags_filter_the_list() {
        let (store, _dir) = temp_store();
        let a = store.create_meeting("Intake", 1_000, true).unwrap();
        let b = store.create_meeting("Lecture", 2_000, true).unwrap();
        let stored = store
            .set_tags(
                a,
                &[
                    "  #Smith matter ".into(),
                    "smith MATTER".into(),
                    "Urgent".into(),
                    " ".into(),
                ],
            )
            .unwrap();
        assert_eq!(stored, vec!["Smith matter", "Urgent"]);
        store.set_tags(b, &["Biology".into()]).unwrap();
        assert_eq!(
            store.all_tags().unwrap(),
            vec!["Biology", "Smith matter", "Urgent"]
        );
        let m = store.get_meeting(a).unwrap().unwrap();
        assert_eq!(m.tags, vec!["Smith matter", "Urgent"]);
        let only = store.list_meetings_tagged(20, 0, Some("urgent")).unwrap();
        assert_eq!(
            only.meetings.iter().map(|m| m.id).collect::<Vec<_>>(),
            vec![a]
        );
        assert_eq!(
            store
                .list_meetings_tagged(20, 0, None)
                .unwrap()
                .meetings
                .len(),
            2
        );
        assert_eq!(
            store
                .list_meetings_tagged(20, 0, Some(" "))
                .unwrap()
                .meetings
                .len(),
            2
        );
        store.set_tags(a, &[]).unwrap();
        assert!(store.get_meeting(a).unwrap().unwrap().tags.is_empty());
        store.delete_meeting(b).unwrap();
        assert!(store.all_tags().unwrap().is_empty());
    }

    #[test]
    fn custom_templates_round_trip_encrypted() {
        let (store, _dir) = temp_store();
        let t = CustomTemplate {
            id: 0,
            name: "Board minutes".into(),
            sections: vec!["Motions".into(), "Votes".into()],
            instructions: "Record who moved and seconded each motion.".into(),
        };
        let id = store.save_template(&t, 5).unwrap();
        assert!(id > 0);
        let back = store.template(id).unwrap().unwrap();
        assert_eq!(back, CustomTemplate { id, ..t.clone() });
        let edited = CustomTemplate {
            id,
            name: "Board".into(),
            ..t.clone()
        };
        assert_eq!(store.save_template(&edited, 6).unwrap(), id);
        assert_eq!(store.templates().unwrap(), vec![edited]);
        store.delete_template(id).unwrap();
        assert!(store.templates().unwrap().is_empty());
        // Nothing of it is readable in the file.
        let bytes = std::fs::read(store.path()).unwrap();
        let hay = String::from_utf8_lossy(&bytes);
        assert!(!hay.contains("seconded"));
    }

    #[test]
    fn notes_titles_and_questions() {
        let (store, _dir) = temp_store();
        let id = store
            .create_meeting("Meeting 27 Dec, 10:00", 0, true)
            .unwrap();
        assert!(store.get_meeting(id).unwrap().unwrap().title_auto);
        store
            .set_ai_notes(
                id,
                "## Summary\nBudget agreed.",
                "general",
                9,
                Some("Budget agreed"),
            )
            .unwrap();
        let m = store.get_meeting(id).unwrap().unwrap();
        assert_eq!(m.title, "Budget agreed");
        assert_eq!(m.ai_notes_template, "general");
        assert_eq!(m.ai_notes_at, Some(9));
        // Once the user names it, notes no longer rename it.
        store.rename(id, "Q3 budget").unwrap();
        store
            .set_ai_notes(id, "## Summary\nOther.", "general", 10, Some("Other"))
            .unwrap();
        let m = store.get_meeting(id).unwrap().unwrap();
        assert_eq!(m.title, "Q3 budget");
        assert!(!m.title_auto);
        store.edit_ai_notes(id, "edited").unwrap();
        store.set_template(id, "soap").unwrap();
        store.set_local_ai_only(id, true).unwrap();
        store.set_matter(id, " Smith / 14 ").unwrap();
        let m = store.get_meeting(id).unwrap().unwrap();
        assert_eq!(m.ai_notes, "edited");
        assert_eq!(m.template_id, "soap");
        assert!(m.local_ai_only);
        assert_eq!(m.matter, "Smith / 14");

        let q = store
            .add_question(id, "When?", "Friday [01:02].", 20, true)
            .unwrap();
        store
            .add_question(id, "Who?", "You [00:10].", 21, false)
            .unwrap();
        let qs = store.questions(id).unwrap();
        assert_eq!(qs.len(), 2);
        assert_eq!(qs[0], q);
        assert!(!qs[1].complete);
        store.clear_questions(id).unwrap();
        assert!(store.questions(id).unwrap().is_empty());

        store.rename_speaker(id, "them", " Dr. Lee ").unwrap();
        assert!(store
            .speaker_names(id)
            .unwrap()
            .contains(&("them".to_string(), "Dr. Lee".to_string())));
    }

    #[test]
    fn the_transcript_is_replaced_whole() {
        let (store, _dir) = temp_store();
        let id = store.create_meeting("M", 0, true).unwrap();
        let j = job(&store, id, SpeakerSource::Mic, 0, 5);
        store
            .commit_job(&j, Some(NewText("live words budgit")))
            .unwrap();
        store
            .replace_segments(
                id,
                &[
                    NewSegment {
                        source: SpeakerSource::Mic,
                        start_ms: 0,
                        end_ms: 2_000,
                        text: "accurate words budget".into(),
                    },
                    NewSegment {
                        source: SpeakerSource::System,
                        start_ms: 2_000,
                        end_ms: 4_000,
                        text: "  ".into(),
                    },
                ],
            )
            .unwrap();
        let segs = store.all_segments(id).unwrap();
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].text, "accurate words budget");
        // The search index follows.
        assert!(store.search("budgit", 10).unwrap().is_empty());
        let hits = store.search_in_meeting(id, "\"budget\"*", 10).unwrap();
        assert_eq!(hits, vec![segs[0].id]);
        store.set_accuracy(id, AccuracyStatus::Pending).unwrap();
        store.set_status(id, MeetingStatus::Complete).unwrap();
        assert_eq!(store.accuracy_pending().unwrap(), vec![id]);
        store.set_accuracy(id, AccuracyStatus::Done).unwrap();
        assert!(store.accuracy_pending().unwrap().is_empty());
    }

    #[test]
    fn a_stage_1_database_migrates_and_keeps_its_titles() {
        let dir = tempfile::tempdir().unwrap();
        let keys = MeetingKeys::derive(&[3u8; 32]).unwrap();
        let path = dir.path().join("meetings.db");
        {
            // The database as beta.1 left it.
            let store = MeetingStore {
                path: path.clone(),
                key: Arc::new(keys.sqlcipher_pragma()),
            };
            let mut conn = store.connection().unwrap();
            Migrations::new(MIGRATIONS[..1].to_vec())
                .to_latest(&mut conn)
                .unwrap();
            conn.execute(
                "INSERT INTO meetings (title, started_at, status) VALUES ('Renamed by me', 0, 'complete')",
                [],
            )
            .unwrap();
        }
        let store = MeetingStore::open(&path, &keys).unwrap();
        let m = &store.list_meetings(10, 0).unwrap().meetings[0];
        assert_eq!(m.title, "Renamed by me");
        assert!(!m.title_auto);
        assert_eq!(m.accuracy, AccuracyStatus::None);
        assert!(m.ai_notes.is_empty() && m.tags.is_empty());
    }
}
