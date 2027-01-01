//! Kusema Meetings (beta): private, encrypted recording and transcript of a
//! call, on this computer.
//!
//! - `source`: the two streams (microphone = You, computer audio = Others),
//!   never mixed; `loopback_windows` captures system audio on Windows.
//! - `session`: a live meeting, from Start to a final transcript; recovery.
//! - `store`: the meetings database, encrypted whole with SQLCipher.
//! - `audio_store`: encrypted audio blocks; retention.
//! - `crypto`: the DPAPI-protected secret and the keys derived from it.
//! - `level`: the dual level meter and the headphones tip.
//! - Stage 2: `notes` (map-reduce notes), `templates`, `ask` (questions),
//!   `export` (Markdown, Word, the email link), `ai` (which AI, and the
//!   local-only rules), `accuracy` (the pass with a larger model),
//!   `settings`, and `assist`, which wires them to the app.
//! - `kutuma`: "Send with Kutuma", an unencrypted copy of the notes in an
//!   outbox that empties itself after 24 hours, handed to Kutuma.
//!
//! Audio never leaves this computer. Text leaves only when the user asks
//! for notes, an answer or an email draft, only to the AI the rules in `ai`
//! allow (after confirming, for a cloud AI), and always through the network
//! gate, which records it in the privacy ledger.

pub mod accuracy;
pub mod ai;
pub mod ask;
pub mod assist;
pub mod audio_store;
// The rules the Stage 3 correction pass must pass (decided 2026-12-29),
// built and regression-tested ahead of the pass that will call them.
#[allow(dead_code)]
pub mod correction;
pub mod crypto;
#[cfg(test)]
mod demo_seed;
pub mod export;
pub mod extract;
pub mod facts;
pub mod kutuma;
pub mod level;
#[cfg(test)]
#[path = "local_ai_bench_tests.rs"]
mod local_ai_bench;
#[cfg(windows)]
pub mod loopback_windows;
pub mod notes;
pub mod session;
pub mod settings;
pub mod source;
pub mod store;
pub mod templates;
pub mod types;

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

use crate::audio_toolkit::chunking::ChunkLimits;
use crate::managers::transcription::TranscriptionManager;
use crate::settings::VadBackend;
use crate::web::admin;
use audio_store::AudioVault;
use crypto::MeetingKeys;
use session::{MeetingContext, MeetingEvents, MeetingSession, Transcriber};
use source::{DeviceSource, MeetingAudioSource};
use store::MeetingStore;
pub use types::*;

pub const STATE_EVENT: &str = "meeting-state";
pub const LEVEL_EVENT: &str = "meeting-level";
pub const SEGMENT_EVENT: &str = "meeting-segment";
pub const ENDED_EVENT: &str = "meeting-ended";
pub const FINISHED_EVENT: &str = "meeting-finished";
/// The tray asked for a meeting: the page shows the consent reminder first.
pub const START_REQUESTED_EVENT: &str = "meeting-start-requested";

/// How long quitting waits for a meeting's audio to be saved.
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);
const SWEEP_INTERVAL: Duration = Duration::from_secs(3600);

/// Opened on first use: the key, the database and the audio folder.
struct Open {
    ctx: MeetingContext,
}

pub struct MeetingsManager {
    app: AppHandle,
    dir: PathBuf,
    open: Mutex<Option<Arc<Open>>>,
    active: Mutex<Option<MeetingSession>>,
    state: Arc<Mutex<MeetingState>>,
    /// The user chose "skip the reminder until Kusema restarts".
    consent_skipped: AtomicBool,
    /// Meetings whose transcript is being finished now.
    finishing: Arc<Mutex<Vec<i64>>>,
    /// Notes, questions, the meetings model and the accuracy pass.
    extra: assist::Extra,
}

/* ─────────────────────────── consent ─────────────────────────── */

/// Whether a recording may start. Confirming always allows it. Without
/// confirming, only a reminder skipped earlier in this run allows it, and
/// never when an administrator requires the reminder.
pub fn consent_satisfied(require_reminder: bool, confirmed: bool, skipped_this_run: bool) -> bool {
    confirmed || (skipped_this_run && !require_reminder)
}

/// Days of audio kept: the user's choice, capped by the administrator's.
pub fn effective_retention_days(setting: u32, policy_max: Option<u32>) -> u32 {
    policy_max.map_or(setting, |max| setting.min(max))
}

/// What the Meetings page needs to draw itself.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct MeetingsInfo {
    /// False when an administrator turned Meetings off.
    pub available: bool,
    /// This platform can capture the other side of the call.
    pub system_audio_supported: bool,
    /// The consent reminder must be shown before Start.
    pub consent_needed: bool,
    /// It may be skipped until Kusema restarts.
    pub consent_skippable: bool,
    pub retention_days: u32,
    pub max_retention_days: Option<u32>,
    pub state: MeetingState,
    /// Meetings whose transcript is being finished now.
    pub finishing: Vec<i64>,
}

impl MeetingsManager {
    pub fn new(app: &AppHandle) -> Result<Self> {
        let dir = crate::portable::app_data_dir(app)?.join("meetings");
        Ok(Self {
            app: app.clone(),
            dir,
            open: Mutex::new(None),
            active: Mutex::new(None),
            state: Arc::new(Mutex::new(MeetingState::default())),
            consent_skipped: AtomicBool::new(false),
            finishing: Arc::new(Mutex::new(Vec::new())),
            extra: assist::Extra::default(),
        })
    }

    fn ensure_allowed() -> Result<(), String> {
        if admin::policy().disable_meetings {
            return Err("Meetings are turned off by your administrator.".into());
        }
        Ok(())
    }

    /// The key, database and audio folder, opened (and created) on first use.
    fn opened(&self) -> Result<Arc<Open>> {
        let mut open = self.open.lock().unwrap();
        if let Some(open) = open.as_ref() {
            return Ok(Arc::clone(open));
        }
        let keys = Arc::new(MeetingKeys::load_or_create(&self.dir.join("key.bin"))?);
        let store = MeetingStore::open(&self.dir.join("meetings.db"), &keys)?;
        let vault = AudioVault::new(self.dir.join("audio"), Arc::clone(&keys));
        let app = self.app.clone();
        let events: Arc<dyn MeetingEvents> = Arc::new(AppEvents {
            app: self.app.clone(),
            state: Arc::clone(&self.state),
        });
        let ctx = MeetingContext {
            store,
            vault,
            transcriber: Arc::new(AppTranscriber(self.app.clone(), Mutex::new(0))),
            events,
            make_scorer: Arc::new(move || {
                crate::managers::audio::create_detector(VadBackend::Silero, &app)
            }),
            retention_days: {
                let app = self.app.clone();
                Arc::new(move || {
                    effective_retention_days(
                        crate::settings::get_settings(&app).meeting_audio_retention_days,
                        admin::policy().max_audio_retention_days,
                    )
                })
            },
            chunk_limits: ChunkLimits::MEETING,
            now_ms: Arc::new(|| chrono::Utc::now().timestamp_millis()),
            accuracy_pass: {
                let app = self.app.clone();
                Arc::new(move || {
                    app.try_state::<Arc<MeetingsManager>>()
                        .is_some_and(|m| m.accuracy_wanted())
                })
            },
        };
        let opened = Arc::new(Open { ctx });
        *open = Some(Arc::clone(&opened));
        Ok(opened)
    }

    /// At startup, off the main thread: meetings left recording by a crash
    /// are marked interrupted, and audio past its date is deleted. Does
    /// nothing (and creates no key) until Meetings has been used.
    pub fn startup(self: &Arc<Self>) {
        if !self.dir.join("meetings.db").exists() {
            return;
        }
        let this = Arc::clone(self);
        std::thread::spawn(move || {
            match this.opened() {
                Ok(open) => match open.ctx.store.reconcile_interrupted() {
                    Ok(ids) if !ids.is_empty() => {
                        log::warn!(
                            "{} meeting(s) were interrupted; their audio is kept",
                            ids.len()
                        )
                    }
                    Ok(_) => {}
                    Err(e) => log::error!("Checking for interrupted meetings: {e:#}"),
                },
                Err(e) => {
                    log::error!("Opening meetings: {e:#}");
                    return;
                }
            }
            this.resume_passes();
            loop {
                this.sweep_audio();
                std::thread::sleep(SWEEP_INTERVAL);
            }
        });
    }

    /// Deletes audio that is past its date (or that an administrator's
    /// lower limit now makes due), and audio of complete meetings that
    /// should not have kept any.
    pub fn sweep_audio(&self) {
        let Ok(open) = self.opened() else { return };
        if let Err(e) = sweep(&open.ctx) {
            log::warn!("Meeting audio sweep: {e:#}");
        }
    }

    pub fn info(&self) -> MeetingsInfo {
        let policy = admin::policy();
        let skippable = !policy.require_consent_reminder;
        MeetingsInfo {
            available: !policy.disable_meetings,
            system_audio_supported: cfg!(windows),
            consent_needed: !(skippable && self.consent_skipped.load(Ordering::Acquire)),
            consent_skippable: skippable,
            retention_days: effective_retention_days(
                crate::settings::get_settings(&self.app).meeting_audio_retention_days,
                policy.max_audio_retention_days,
            ),
            max_retention_days: policy.max_audio_retention_days,
            state: self.state.lock().unwrap().clone(),
            finishing: self.finishing.lock().unwrap().clone(),
        }
    }

    pub fn is_recording(&self) -> bool {
        self.active.lock().unwrap().is_some()
    }

    /// Picks the audio source. Isolated test runs (debug builds) may only
    /// use injected audio: never the real microphone or system audio.
    fn audio_source(&self) -> Result<Box<dyn MeetingAudioSource>, String> {
        #[cfg(debug_assertions)]
        {
            if let Some(script) = source::InjectedScript::from_env() {
                let script = script.map_err(|e| format!("Injected meeting audio: {e:#}"))?;
                log::info!("Meeting audio: injected test sources");
                return Ok(Box::new(source::InjectedSource::new(script)));
            }
            if crate::portable::is_debug_isolated() {
                return Err(
                    "Isolated test runs record meetings only from injected audio \
                            (KUSEMA_DEBUG_MEETING_SOURCES)."
                        .into(),
                );
            }
        }
        Ok(Box::new(DeviceSource::new(self.app.clone())))
    }

    pub fn start(
        &self,
        title: &str,
        consent_confirmed: bool,
        skip_reminder_this_run: bool,
    ) -> Result<i64, String> {
        Self::ensure_allowed()?;
        let policy = admin::policy();
        if !consent_satisfied(
            policy.require_consent_reminder,
            consent_confirmed,
            self.consent_skipped.load(Ordering::Acquire),
        ) {
            return Err("Confirm that everyone has agreed to be recorded first.".into());
        }
        if consent_confirmed && skip_reminder_this_run && !policy.require_consent_reminder {
            self.consent_skipped.store(true, Ordering::Release);
        }
        let mut active = self.active.lock().unwrap();
        if active.is_some() {
            return Err("A meeting is already recording.".into());
        }
        let source = self.audio_source()?;
        let open = self.opened().map_err(|e| format!("{e:#}"))?;
        let title = if title.trim().is_empty() {
            "Meeting"
        } else {
            title.trim()
        };
        let session =
            MeetingSession::start(open.ctx.clone(), source, title).map_err(|e| format!("{e:#}"))?;
        let id = session.meeting_id;
        *active = Some(session);
        drop(active);
        crate::glow::set_meeting(&self.app, true);
        crate::tray::update_tray_menu(&self.app);
        Ok(id)
    }

    pub fn stop(&self) -> Result<(), String> {
        match self.active.lock().unwrap().as_ref() {
            Some(session) => {
                session.stop();
                Ok(())
            }
            None => Err("No meeting is recording.".into()),
        }
    }

    /// Capture ended (Stop, a microphone failure): the session is no longer
    /// active, though its transcript may still be finishing.
    fn on_ended(&self, meeting_id: i64) {
        let mut active = self.active.lock().unwrap();
        if active.as_ref().is_some_and(|s| s.meeting_id == meeting_id) {
            // The ingest thread finishes the transcript on its own.
            *active = None;
        }
        drop(active);
        crate::glow::set_meeting(&self.app, false);
        crate::tray::update_tray_menu(&self.app);
    }

    /// Quitting: stop and save the audio. What isn't transcribed yet is
    /// finished next time, through "Finish transcript".
    pub fn stop_before_exit(&self) {
        let active = self.active.lock().unwrap().take();
        if let Some(session) = active {
            if !session.stop_before_exit(EXIT_TIMEOUT) {
                log::warn!(
                    "Meeting {}: audio not fully saved before exit",
                    session.meeting_id
                );
            }
        }
    }

    fn ctx(&self) -> Result<MeetingContext, String> {
        Self::ensure_allowed()?;
        Ok(self.opened().map_err(|e| format!("{e:#}"))?.ctx.clone())
    }

    fn active_id(&self) -> Option<i64> {
        self.active.lock().unwrap().as_ref().map(|s| s.meeting_id)
    }

    pub fn delete(&self, meeting_id: i64) -> Result<(), String> {
        if self.active_id() == Some(meeting_id) {
            return Err("Stop the meeting before deleting it.".into());
        }
        if self.finishing.lock().unwrap().contains(&meeting_id) {
            return Err("Wait for the transcript to finish first.".into());
        }
        let jobs = self.jobs();
        if jobs.notes.contains(&meeting_id) || jobs.accuracy.contains(&meeting_id) {
            return Err("Wait for the notes or the accuracy pass to finish first.".into());
        }
        let ctx = self.ctx()?;
        // The database first: if the files can't go, the meeting is still
        // gone from the list, and the sweep removes orphaned audio later.
        ctx.store
            .delete_meeting(meeting_id)
            .map_err(|e| format!("{e:#}"))?;
        ctx.vault
            .delete_meeting(meeting_id)
            .map_err(|e| format!("{e:#}"))?;
        Ok(())
    }

    /// Every meeting but one recording now.
    pub fn delete_all(&self) -> Result<u32, String> {
        let ctx = self.ctx()?;
        let keep = self.active_id();
        let ids = ctx.store.delete_all(keep).map_err(|e| format!("{e:#}"))?;
        let mut first_error = None;
        for id in ctx.vault.meeting_ids_on_disk() {
            if Some(id) != keep {
                if let Err(e) = ctx.vault.delete_meeting(id) {
                    first_error.get_or_insert(format!("{e:#}"));
                }
            }
        }
        match first_error {
            Some(e) => Err(e),
            None => Ok(ids.len() as u32),
        }
    }

    /// Finishes an interrupted meeting's transcript, in the background.
    pub fn finish(&self, meeting_id: i64) -> Result<(), String> {
        let ctx = self.ctx()?;
        if self.active_id() == Some(meeting_id) {
            return Err("That meeting is recording.".into());
        }
        {
            let mut finishing = self.finishing.lock().unwrap();
            if finishing.contains(&meeting_id) {
                return Ok(());
            }
            finishing.push(meeting_id);
        }
        let finishing = Arc::clone(&self.finishing);
        std::thread::spawn(move || {
            if let Err(e) = session::finish_interrupted(&ctx, meeting_id) {
                log::error!("Finishing meeting {meeting_id}: {e:#}");
                ctx.events.finished(meeting_id, false);
            }
            finishing.lock().unwrap().retain(|&id| id != meeting_id);
        });
        Ok(())
    }

    pub fn storage(&self) -> MeetingStorage {
        match self.open.lock().unwrap().as_ref() {
            Some(open) => MeetingStorage {
                database_bytes: open.ctx.store.bytes_on_disk() as f64,
                audio_bytes: open.ctx.vault.bytes_on_disk() as f64,
            },
            // Not opened yet: count the files without creating a key.
            None => MeetingStorage {
                database_bytes: ["meetings.db", "meetings.db-wal"]
                    .iter()
                    .filter_map(|f| std::fs::metadata(self.dir.join(f)).ok())
                    .map(|m| m.len() as f64)
                    .sum(),
                audio_bytes: 0.0,
            },
        }
    }
}

fn sweep(ctx: &MeetingContext) -> Result<()> {
    let now = (ctx.now_ms)();
    let max_days = (ctx.retention_days)();
    ctx.store
        .cap_audio_kept_until(now + max_days as i64 * 24 * 3600 * 1000)?;
    for id in ctx.store.audio_due(now)? {
        ctx.vault.delete_meeting(id)?;
        ctx.store.set_audio_kept_until(id, None)?;
        log::info!("Meeting {id}: kept audio deleted (its time was up)");
    }
    // Complete meetings that kept no audio, and folders of deleted meetings.
    let known: std::collections::HashMap<i64, Option<Meeting>> = ctx
        .vault
        .meeting_ids_on_disk()
        .into_iter()
        .map(|id| (id, ctx.store.get_meeting(id).ok().flatten()))
        .collect();
    for (id, meeting) in known {
        let orphan = match meeting {
            None => true,
            // Audio waiting for the accuracy pass isn't orphaned.
            Some(m) => {
                m.status == MeetingStatus::Complete
                    && m.audio_kept_until.is_none()
                    && m.accuracy != AccuracyStatus::Pending
            }
        };
        if orphan {
            ctx.vault.delete_meeting(id)?;
        }
    }
    Ok(())
}

/* ─────────────────────────── adapters ─────────────────────────── */

/// The transcription manager. Holds are counted: a meeting still finishing
/// its transcript and a new one recording each hold the model.
struct AppTranscriber(AppHandle, Mutex<usize>);

impl Transcriber for AppTranscriber {
    fn warm_up(&self) {
        if let Some(tm) = self.0.try_state::<Arc<TranscriptionManager>>() {
            tm.initiate_model_load();
        }
    }

    fn hold(&self, held: bool) {
        let mut holds = self.1.lock().unwrap();
        *holds = if held {
            *holds + 1
        } else {
            holds.saturating_sub(1)
        };
        if let Some(tm) = self.0.try_state::<Arc<TranscriptionManager>>() {
            tm.hold_model_for_meeting(*holds > 0);
            if *holds == 0 {
                tm.maybe_unload_immediately("meeting");
            }
        }
        if *holds == 0 {
            if let Some(m) = self.0.try_state::<Arc<MeetingsManager>>() {
                m.release_live_engine();
            }
        }
    }

    fn speech(&self, audio: Vec<f32>) -> Result<Option<session::Speech>> {
        // The detector a recording uses (pre-roll, hangover), so meeting
        // speech is cut as dictation's is.
        let mut vad =
            crate::managers::audio::create_smoothed_detector(VadBackend::Silero, &self.0)?;
        session::speech_in(&mut vad, &audio)
    }

    fn transcribe(&self, audio: Vec<f32>) -> Result<String> {
        // A meetings model of their own, on their own worker.
        if let Some(m) = self.0.try_state::<Arc<MeetingsManager>>() {
            if let Some(result) = m.transcribe_live(audio.clone()) {
                return result;
            }
        }
        let tm = self
            .0
            .try_state::<Arc<TranscriptionManager>>()
            .ok_or_else(|| anyhow!("transcription isn't ready"))?;
        if !tm.is_model_loaded() {
            tm.initiate_model_load();
        }
        tm.transcribe_private(audio)
    }
}

struct AppEvents {
    app: AppHandle,
    state: Arc<Mutex<MeetingState>>,
}

impl MeetingEvents for AppEvents {
    fn state(&self, state: &MeetingState) {
        {
            let mut current = self.state.lock().unwrap();
            // A meeting still finishing doesn't replace a newer one recording.
            if current.status == Some(MeetingStatus::Recording)
                && current.meeting_id.is_some()
                && current.meeting_id != state.meeting_id
            {
                return;
            }
            *current = state.clone();
        }
        let _ = self.app.emit(STATE_EVENT, state);
    }

    fn levels(&self, levels: MeetingLevels) {
        let _ = self.app.emit(LEVEL_EVENT, levels);
    }

    fn segment(&self, segment: &MeetingSegment) {
        let _ = self.app.emit(SEGMENT_EVENT, segment);
    }

    fn ended(&self, meeting_id: i64, reason: MeetingEndReason) {
        if let Some(manager) = self.app.try_state::<Arc<MeetingsManager>>() {
            manager.on_ended(meeting_id);
        }
        let _ = self.app.emit(
            ENDED_EVENT,
            serde_json::json!({ "meeting_id": meeting_id, "reason": reason }),
        );
    }

    fn finished(&self, meeting_id: i64, complete: bool) {
        {
            let mut state = self.state.lock().unwrap();
            if state.meeting_id == Some(meeting_id)
                && state.status != Some(MeetingStatus::Recording)
            {
                *state = MeetingState::default();
            }
        }
        let _ = self.app.emit(
            FINISHED_EVENT,
            serde_json::json!({ "meeting_id": meeting_id, "complete": complete }),
        );
        // Its accuracy pass, if one waits.
        if let Some(m) = self.app.try_state::<Arc<MeetingsManager>>() {
            let m: Arc<MeetingsManager> = Arc::clone(&m);
            m.on_finished(meeting_id, complete);
        }
    }
}

/// The tray's Start/Stop: Stop at once; Start opens the Meetings page, which
/// shows the consent reminder before anything records.
pub fn toggle_from_tray(app: &AppHandle) {
    let Some(manager) = app.try_state::<Arc<MeetingsManager>>() else {
        return;
    };
    if manager.is_recording() {
        if let Err(e) = manager.stop() {
            log::warn!("{e}");
        }
    } else if !admin::policy().disable_meetings {
        crate::show_main_window(app);
        let _ = app.emit(START_REQUESTED_EVENT, ());
    }
}

/* ─────────────────────────── commands ─────────────────────────── */

type Cmd<T> = Result<T, String>;

fn manager(app: &AppHandle) -> Cmd<tauri::State<'_, Arc<MeetingsManager>>> {
    app.try_state::<Arc<MeetingsManager>>()
        .ok_or_else(|| "Meetings aren't ready yet.".to_string())
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
#[specta::specta]
pub fn get_meetings_info(app: AppHandle) -> Cmd<MeetingsInfo> {
    Ok(manager(&app)?.info())
}

#[tauri::command]
#[specta::specta]
pub fn start_meeting(
    app: AppHandle,
    title: String,
    consent_confirmed: bool,
    skip_reminder_this_run: bool,
) -> Cmd<i64> {
    manager(&app)?.start(&title, consent_confirmed, skip_reminder_this_run)
}

#[tauri::command]
#[specta::specta]
pub fn stop_meeting(app: AppHandle) -> Cmd<()> {
    manager(&app)?.stop()
}

#[tauri::command]
#[specta::specta]
pub fn list_meetings(
    app: AppHandle,
    limit: u32,
    offset: u32,
    tag: Option<String>,
) -> Cmd<PagedMeetings> {
    manager(&app)?
        .ctx()?
        .store
        .list_meetings_tagged(limit.min(200), offset, tag.as_deref())
        .map_err(err)
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting(app: AppHandle, meeting_id: i64) -> Cmd<Option<Meeting>> {
    manager(&app)?
        .ctx()?
        .store
        .get_meeting(meeting_id)
        .map_err(err)
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_segments(
    app: AppHandle,
    meeting_id: i64,
    limit: u32,
    offset: u32,
) -> Cmd<PagedSegments> {
    manager(&app)?
        .ctx()?
        .store
        .segments(meeting_id, limit.min(500), offset)
        .map_err(err)
}

#[tauri::command]
#[specta::specta]
pub fn search_meetings(app: AppHandle, query: String) -> Cmd<Vec<MeetingSegment>> {
    manager(&app)?.ctx()?.store.search(&query, 100).map_err(err)
}

#[tauri::command]
#[specta::specta]
pub fn set_meeting_notes(app: AppHandle, meeting_id: i64, notes: String) -> Cmd<()> {
    manager(&app)?
        .ctx()?
        .store
        .set_notes(meeting_id, &notes)
        .map_err(err)
}

#[tauri::command]
#[specta::specta]
pub fn rename_meeting(app: AppHandle, meeting_id: i64, title: String) -> Cmd<()> {
    let title = title.trim();
    if title.is_empty() {
        return Err("A meeting needs a title.".into());
    }
    manager(&app)?
        .ctx()?
        .store
        .rename(meeting_id, title)
        .map_err(err)
}

#[tauri::command]
#[specta::specta]
pub fn delete_meeting(app: AppHandle, meeting_id: i64) -> Cmd<()> {
    manager(&app)?.delete(meeting_id)
}

#[tauri::command]
#[specta::specta]
pub fn delete_all_meetings(app: AppHandle) -> Cmd<u32> {
    manager(&app)?.delete_all()
}

#[tauri::command]
#[specta::specta]
pub fn finish_meeting_transcript(app: AppHandle, meeting_id: i64) -> Cmd<()> {
    manager(&app)?.finish(meeting_id)
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_storage(app: AppHandle) -> Cmd<MeetingStorage> {
    Ok(manager(&app)?.storage())
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_audio_retention_setting(app: AppHandle, days: u32) -> Cmd<()> {
    let days = effective_retention_days(days.min(365), admin::policy().max_audio_retention_days);
    let mut s = crate::settings::get_settings(&app);
    s.meeting_audio_retention_days = days;
    crate::settings::write_settings(&app, s);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "meeting_audio_retention_days", "value": days }),
    );
    // A shorter time applies to audio already kept.
    if let Ok(m) = manager(&app) {
        m.sweep_audio();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_gating() {
        // Confirming always allows a recording.
        assert!(consent_satisfied(false, true, false));
        assert!(consent_satisfied(true, true, false));
        // Without confirming: never on the first recording.
        assert!(!consent_satisfied(false, false, false));
        // A reminder skipped earlier in this run allows it...
        assert!(consent_satisfied(false, false, true));
        // ...unless the administrator requires the reminder every time.
        assert!(!consent_satisfied(true, false, true));
    }

    #[test]
    fn retention_is_capped_by_policy() {
        assert_eq!(effective_retention_days(0, None), 0);
        assert_eq!(effective_retention_days(30, None), 30);
        assert_eq!(effective_retention_days(30, Some(7)), 7);
        assert_eq!(effective_retention_days(3, Some(7)), 3);
        assert_eq!(effective_retention_days(30, Some(0)), 0);
    }

    #[test]
    fn policies_parse_from_the_debug_override() {
        let p: admin::AdminPolicy = serde_json::from_str(
            r#"{"disable_meetings": true, "max_audio_retention_days": 14, "require_consent_reminder": true}"#,
        )
        .unwrap();
        assert!(p.disable_meetings);
        assert_eq!(p.max_audio_retention_days, Some(14));
        assert!(p.require_consent_reminder);
        let none: admin::AdminPolicy = serde_json::from_str("{}").unwrap();
        assert!(!none.disable_meetings);
        assert_eq!(none.max_audio_retention_days, None);
        assert!(!none.require_consent_reminder);
    }

    #[test]
    fn a_disabled_policy_refuses_meetings() {
        admin::set_test_policy(admin::AdminPolicy {
            disable_meetings: true,
            ..Default::default()
        });
        assert!(MeetingsManager::ensure_allowed().is_err());
        admin::set_test_policy(admin::AdminPolicy::default());
        assert!(MeetingsManager::ensure_allowed().is_ok());
    }
}
