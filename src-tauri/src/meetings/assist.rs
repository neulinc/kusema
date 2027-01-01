//! Kusema Meetings, Stage 2: notes, templates, questions, export, tags, the
//! meetings' own speech model and the accuracy pass, as the app runs them.
//! The logic lives in `notes`, `ask`, `templates`, `export`, `ai` and
//! `accuracy`; this wires it to the manager, the settings and the UI.

use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

use super::accuracy::{self, AccuracyProgress};
use super::ai::{self, AiPlan, LocalReason};
use super::ask::{self, MeetingQuestion};
use super::export::{self, ExportContent, ExportLabels, MeetingExportFormat};
use super::notes::{self, NotesBudget, NotesInput, NotesProgress};
use super::session::{self, Speech, Transcriber};
use super::settings::{accuracy_pass_on, Hardware, MeetingSettings};
use super::templates::{BillableHeader, BuiltInTemplate, CustomTemplate, Template, CUSTOM_PREFIX};
use super::{manager, Cmd, MeetingsManager};
use crate::engine_supervisor::EngineSupervisor;
use crate::llm_client::{ChatRole, ChatTurn};
use crate::managers::model::ModelManager;
use crate::managers::transcription::TranscriptionManager;
use crate::network::Purpose;
use crate::settings::{self, VadBackend};
use crate::web::admin;

/// A meeting, its segments and its speaker names, for export.
type ExportParts = (
    super::Meeting,
    Vec<super::MeetingSegment>,
    Vec<(String, String)>,
);

pub const NOTES_EVENT: &str = "meeting-notes";
pub const ACCURACY_EVENT: &str = "meeting-accuracy";

/// Characters of transcript per question for a cloud AI.
const CLOUD_QUESTION_CHARS: usize = 48_000;
const MAX_QUESTION_CHARS: usize = 2_000;

/// Stage 2's part of the manager.
#[derive(Default)]
pub struct Extra {
    notes_running: Mutex<HashSet<i64>>,
    passes_running: Mutex<HashSet<i64>>,
    /// Workers of the meetings' own: one for a meetings model chosen apart
    /// from dictation's, one for the accuracy pass. Started on first use.
    live_engine: OnceCell<EngineSupervisor>,
    live_model: Mutex<Option<String>>,
    pass_engine: OnceCell<EngineSupervisor>,
    pass_model: Mutex<Option<String>>,
    hardware: Mutex<Option<Hardware>>,
}

fn new_engine() -> EngineSupervisor {
    EngineSupervisor::new(!crate::utils::is_windows_x64_emulated_on_arm64())
}

/// A notes job's progress, end or failure.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct NotesEvent {
    pub meeting_id: i64,
    pub progress: Option<NotesProgress>,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct AccuracyEvent {
    pub meeting_id: i64,
    pub progress: AccuracyProgress,
}

/// What an AI request is for, to plan it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AiTask {
    Notes,
    Question,
    Email,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct EmailDraft {
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct NoteTemplates {
    pub built_in: Vec<BuiltInTemplate>,
    pub custom: Vec<CustomTemplate>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    pub downloaded: bool,
    pub size_mb: u32,
}

/// What the meetings settings need to draw themselves.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct MeetingOptions {
    pub settings: MeetingSettings,
    pub hardware: Hardware,
    /// The accuracy pass's automatic choice on this computer.
    pub accuracy_default: bool,
    pub accuracy_model: Option<ModelChoice>,
    /// Downloaded speech models, for the meetings model.
    pub models: Vec<ModelChoice>,
    pub dictation_model: String,
    /// The administrator allows only local AI for meetings.
    pub local_ai_only_policy: bool,
    pub templates: NoteTemplates,
}

/// Which jobs are running, for a page opened mid-way.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct MeetingJobs {
    pub notes: Vec<i64>,
    pub accuracy: Vec<i64>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The meeting's date as this computer shows it, for the billable header.
fn local_date(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// The model live meetings transcribe with.
fn live_model_id(s: &settings::AppSettings) -> String {
    s.meetings
        .model
        .clone()
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| s.selected_model.clone())
}

/// Whether the accuracy pass must ask before it can run: its model isn't
/// downloaded and the user hasn't allowed the download.
fn needs_download_approval(is_downloaded: bool, meetings: &MeetingSettings) -> bool {
    !is_downloaded && !meetings.accuracy_download_approved
}

impl MeetingsManager {
    fn model_manager(&self) -> Option<Arc<ModelManager>> {
        self.app
            .try_state::<Arc<ModelManager>>()
            .map(|m| Arc::clone(&m))
    }

    /// This computer, for the accuracy pass's default. Remembered once a
    /// GPU has been listed (the list is empty until a worker has run).
    pub(super) fn hardware(&self) -> Hardware {
        let mut cached = self.extra.hardware.lock().unwrap();
        if let Some(h) = *cached {
            return h;
        }
        let gpus = self
            .app
            .try_state::<Arc<TranscriptionManager>>()
            .map(|tm| tm.gpu_memory_mb())
            .unwrap_or_default();
        let listed = !gpus.is_empty();
        let h = Hardware::detect(gpus);
        if listed {
            *cached = Some(h);
        }
        h
    }

    /// Whether a meeting that just completed gets the accuracy pass: on,
    /// a different model from the live one, and downloadable if missing.
    pub(super) fn accuracy_wanted(&self) -> bool {
        let s = settings::get_settings(&self.app);
        if !accuracy_pass_on(&s.meetings, &self.hardware()) {
            return false;
        }
        let model = &s.meetings.accuracy_model;
        if *model == live_model_id(&s) {
            return false;
        }
        let Some(info) = self.model_manager().and_then(|mm| mm.get_model_info(model)) else {
            return false;
        };
        info.is_downloaded
            || !crate::network::would_block(Purpose::ModelDownload, "https://huggingface.co/")
    }

    /// Transcribes on the meetings' own worker, when meetings use a model
    /// of their own (None: use dictation's, through its manager).
    pub(super) fn transcribe_live(&self, audio: Vec<f32>) -> Option<anyhow::Result<String>> {
        let s = settings::get_settings(&self.app);
        let model = s.meetings.model.clone().filter(|m| !m.is_empty())?;
        if model == s.selected_model {
            return None;
        }
        let downloaded = self
            .model_manager()
            .and_then(|mm| mm.get_model_info(&model))
            .is_some_and(|i| i.is_downloaded);
        if !downloaded {
            log::warn!("Meetings model '{model}' isn't downloaded; using the dictation model");
            return None;
        }
        let tm = self.app.try_state::<Arc<TranscriptionManager>>()?;
        let engine = self.extra.live_engine.get_or_init(new_engine);
        Some(tm.transcribe_private_on(engine, &self.extra.live_model, &model, audio))
    }

    /// No meeting holds the model any more: the meetings' own worker exits.
    pub(super) fn release_live_engine(&self) {
        if let Some(engine) = self.extra.live_engine.get() {
            if self.extra.live_model.lock().unwrap().take().is_some() {
                let _ = engine.unload();
            }
        }
    }

    /* ─────────────────────────── accuracy pass ─────────────────────────── */

    fn emit_accuracy(&self, meeting_id: i64, progress: AccuracyProgress) {
        let _ = self.app.emit(
            ACCURACY_EVENT,
            AccuracyEvent {
                meeting_id,
                progress,
            },
        );
    }

    /// Runs (in the background) the pass of a meeting marked pending.
    pub fn start_pass(self: &Arc<Self>, meeting_id: i64) {
        if !self.extra.passes_running.lock().unwrap().insert(meeting_id) {
            return;
        }
        let this = Arc::clone(self);
        std::thread::spawn(move || {
            let result = this.run_pass(meeting_id);
            if let Err(e) = &result {
                log::warn!("Meeting {meeting_id}: accuracy pass: {e}");
            }
            this.extra
                .passes_running
                .lock()
                .unwrap()
                .remove(&meeting_id);
            let _ = this.app.emit(
                super::FINISHED_EVENT,
                serde_json::json!({ "meeting_id": meeting_id, "complete": true }),
            );
        });
    }

    fn run_pass(self: &Arc<Self>, meeting_id: i64) -> Result<(), String> {
        let ctx = self.ctx()?;
        let s = settings::get_settings(&self.app);
        let model = s.meetings.accuracy_model.clone();
        let fail = |this: &Self, error: String| {
            let _ = ctx
                .store
                .set_accuracy(meeting_id, super::AccuracyStatus::Failed);
            let _ = accuracy::keep_after_failure(&ctx, meeting_id);
            this.emit_accuracy(
                meeting_id,
                AccuracyProgress::Failed {
                    error: error.clone(),
                },
            );
            Err(error)
        };
        let Some(mm) = self.model_manager() else {
            return fail(self, "Speech models aren't ready.".into());
        };
        let Some(info) = mm.get_model_info(&model) else {
            return fail(self, format!("The model {model} isn't available."));
        };
        if needs_download_approval(info.is_downloaded, &s.meetings) {
            // Never downloaded without asking: the meeting waits for the
            // user's answer, with its audio kept for a day.
            log::info!("Meeting {meeting_id}: accuracy pass waits for the download to be allowed");
            ctx.store
                .set_accuracy(meeting_id, super::AccuracyStatus::NeedsDownload)
                .map_err(|e| format!("{e:#}"))?;
            accuracy::keep_after_failure(&ctx, meeting_id).map_err(|e| format!("{e:#}"))?;
            self.emit_accuracy(
                meeting_id,
                AccuracyProgress::NeedsDownload {
                    size_mb: info.size_mb,
                },
            );
            return Ok(());
        }
        if !info.is_downloaded {
            log::info!("Meeting {meeting_id}: downloading {model} for the accuracy pass");
            self.emit_accuracy(meeting_id, AccuracyProgress::Downloading { percent: 0 });
            let download = tauri::async_runtime::block_on(mm.download_model(&model));
            if let Err(e) = download {
                return fail(
                    self,
                    format!("Downloading the higher-accuracy model failed: {e:#}"),
                );
            }
        }
        let transcriber = PassTranscriber {
            app: self.app.clone(),
            model,
        };
        let this = Arc::clone(self);
        let result = accuracy::run_pass(&ctx, meeting_id, &transcriber, &mut |p| {
            this.emit_accuracy(meeting_id, p)
        })
        .map_err(|e| format!("{e:#}"));
        // The larger model leaves memory once no pass needs it.
        if self.extra.passes_running.lock().unwrap().len() <= 1 {
            if let Some(engine) = self.extra.pass_engine.get() {
                *self.extra.pass_model.lock().unwrap() = None;
                let _ = engine.unload();
            }
        }
        result
    }

    /// At startup: passes that didn't finish run again (their audio was
    /// kept for them).
    pub(super) fn resume_passes(self: &Arc<Self>) {
        let Ok(ctx) = self.ctx() else { return };
        match ctx.store.accuracy_pending() {
            Ok(ids) => {
                for id in ids {
                    if self.accuracy_wanted() {
                        self.start_pass(id);
                    } else {
                        // Turned off since: the live transcript stands.
                        let _ = ctx.store.set_accuracy(id, super::AccuracyStatus::None);
                        let _ = session::apply_retention(&ctx, id);
                    }
                }
            }
            Err(e) => log::warn!("Checking for accuracy passes: {e:#}"),
        }
    }

    /// A meeting's transcript is final: its pass, if it has one waiting.
    pub(super) fn on_finished(self: &Arc<Self>, meeting_id: i64, complete: bool) {
        if !complete {
            return;
        }
        let Ok(ctx) = self.ctx() else { return };
        if let Ok(Some(m)) = ctx.store.get_meeting(meeting_id) {
            if m.accuracy == super::AccuracyStatus::Pending {
                self.start_pass(meeting_id);
            }
        }
    }

    /// The answer to "Download the accuracy model?". Download: remembered,
    /// and the pass runs. Not now: the live transcript stands (asked again
    /// after the next meeting).
    fn answer_download(self: &Arc<Self>, meeting_id: i64, download: bool) -> Result<(), String> {
        if download {
            let mut s = settings::get_settings(&self.app);
            s.meetings.accuracy_download_approved = true;
            settings::write_settings(&self.app, s);
            return self.retry_pass(meeting_id);
        }
        let (ctx, m) = self.meeting(meeting_id)?;
        if m.accuracy != super::AccuracyStatus::NeedsDownload {
            return Ok(());
        }
        ctx.store
            .set_accuracy(meeting_id, super::AccuracyStatus::None)
            .map_err(|e| format!("{e:#}"))?;
        session::apply_retention(&ctx, meeting_id).map_err(|e| format!("{e:#}"))?;
        self.emit_accuracy(meeting_id, AccuracyProgress::Done);
        Ok(())
    }

    fn retry_pass(self: &Arc<Self>, meeting_id: i64) -> Result<(), String> {
        let ctx = self.ctx()?;
        let m = ctx
            .store
            .get_meeting(meeting_id)
            .map_err(|e| format!("{e:#}"))?
            .ok_or("No such meeting.")?;
        if m.status != super::MeetingStatus::Complete {
            return Err("The transcript isn't final yet.".into());
        }
        if ctx
            .vault
            .stream_len(meeting_id, super::SpeakerSource::Mic)
            .unwrap_or(0)
            == 0
            && ctx
                .vault
                .stream_len(meeting_id, super::SpeakerSource::System)
                .unwrap_or(0)
                == 0
        {
            return Err("This meeting's audio is no longer kept.".into());
        }
        ctx.store
            .set_accuracy(meeting_id, super::AccuracyStatus::Pending)
            .map_err(|e| format!("{e:#}"))?;
        self.start_pass(meeting_id);
        Ok(())
    }

    /* ─────────────────────────── AI ─────────────────────────── */

    fn meeting(&self, meeting_id: i64) -> Result<(super::MeetingContext, super::Meeting), String> {
        let ctx = self.ctx()?;
        let m = ctx
            .store
            .get_meeting(meeting_id)
            .map_err(|e| format!("{e:#}"))?
            .ok_or("No such meeting.")?;
        Ok((ctx, m))
    }

    fn local_reason_for(&self, meeting: &super::Meeting) -> Option<LocalReason> {
        let s = settings::get_settings(&self.app);
        ai::local_reason(
            admin::policy().meetings_local_ai_only,
            s.privileged_mode,
            meeting.local_ai_only,
        )
    }

    fn ready_for_ai(meeting: &super::Meeting) -> Result<(), String> {
        match meeting.status {
            super::MeetingStatus::Recording | super::MeetingStatus::Processing => {
                Err("Wait for the transcript to finish first.".into())
            }
            _ if meeting.segment_count == 0 => Err("This meeting has no transcript yet.".into()),
            _ => Ok(()),
        }
    }

    fn template_for(&self, ctx: &super::MeetingContext, id: &str) -> Template {
        Template::resolve(id, |tid| ctx.store.template(tid).ok().flatten())
    }

    fn ai_plan(&self, meeting_id: i64, task: AiTask) -> Result<AiPlan, String> {
        let (ctx, m) = self.meeting(meeting_id)?;
        let s = settings::get_settings(&self.app);
        let transcript: usize = ctx
            .store
            .all_segments(meeting_id)
            .map_err(|e| format!("{e:#}"))?
            .iter()
            .map(|seg| seg.text.chars().count() + 10)
            .sum();
        let chars = match task {
            AiTask::Notes => transcript + m.notes.chars().count(),
            AiTask::Question => {
                transcript.min(CLOUD_QUESTION_CHARS) + m.ai_notes.chars().count().min(4_000)
            }
            AiTask::Email => {
                if m.ai_notes.trim().is_empty() {
                    m.notes.chars().count()
                } else {
                    m.ai_notes.chars().count()
                }
            }
        };
        Ok(ai::plan(&s, self.local_reason_for(&m), &m.title, chars))
    }

    fn emit_notes(&self, event: NotesEvent) {
        let _ = self.app.emit(NOTES_EVENT, event);
    }

    /// Writes a meeting's notes in the background (progress as events).
    fn generate_notes(
        self: &Arc<Self>,
        meeting_id: i64,
        template_id: Option<String>,
        confirmed_cloud: bool,
    ) -> Result<(), String> {
        let (ctx, m) = self.meeting(meeting_id)?;
        Self::ready_for_ai(&m)?;
        let s = settings::get_settings(&self.app);
        let (target, local) =
            ai::target_for_request(&s, self.local_reason_for(&m), confirmed_cloud)?;
        let template_id = template_id
            .filter(|t| !t.is_empty())
            .or_else(|| Some(m.template_id.clone()).filter(|t| !t.is_empty()))
            .unwrap_or_else(|| s.meetings.default_template.clone());
        if template_id != m.template_id {
            ctx.store
                .set_template(meeting_id, &template_id)
                .map_err(|e| format!("{e:#}"))?;
        }
        if !self.extra.notes_running.lock().unwrap().insert(meeting_id) {
            return Err("Notes for this meeting are being written.".into());
        }
        let this = Arc::clone(self);
        let style = super::extract::style_for(&target.provider.id, &target.model, local);
        let built_in = target.provider.id == crate::local_ai::PROVIDER_ID;
        let increment = s.meetings.billing_increment_minutes;
        std::thread::spawn(move || {
            let result = (|| -> Result<notes::GeneratedNotes, String> {
                let segments = ctx
                    .store
                    .all_segments(meeting_id)
                    .map_err(|e| format!("{e:#}"))?;
                let names = ctx
                    .store
                    .speaker_names(meeting_id)
                    .map_err(|e| format!("{e:#}"))?;
                let template = this.template_for(&ctx, &template_id);
                let billable = template.is_billable().then(|| BillableHeader {
                    date: local_date(m.started_at),
                    matter: m.matter.clone(),
                    duration_ms: m.duration_ms,
                    increment_minutes: increment,
                });
                let input = NotesInput {
                    segments: &segments,
                    speaker_names: &names,
                    my_notes: &m.notes,
                    template: &template,
                    billable,
                };
                log::info!(
                    "Meeting {meeting_id}: writing notes ({}, {} AI, template {})",
                    target.provider.label,
                    if local { "local" } else { "cloud" },
                    template.id()
                );
                // The built-in model is started with a context sized to fit
                // the whole meeting in one pass when memory allows.
                let context = if built_in {
                    let chars: usize = segments.iter().map(|s| s.text.len() + 24).sum();
                    crate::local_ai::context_for_notes(&target.model, chars)
                } else {
                    s.meetings.local_context_tokens
                };
                let budget = NotesBudget::for_target(local, context);
                notes::generate_in(
                    style,
                    &input,
                    budget,
                    &mut |prompt| {
                        ai::complete(&target, Purpose::MeetingNotes, ai::NOTES_SYSTEM, prompt)
                    },
                    &mut |progress| {
                        this.emit_notes(NotesEvent {
                            meeting_id,
                            progress: Some(progress),
                            done: false,
                            error: None,
                        })
                    },
                )
            })();
            let event = match result.and_then(|g| {
                ctx.store
                    .set_ai_notes(
                        meeting_id,
                        &g.notes,
                        &g.template_id,
                        now_ms(),
                        g.title.as_deref(),
                    )
                    .map_err(|e| format!("{e:#}"))
            }) {
                Ok(()) => NotesEvent {
                    meeting_id,
                    progress: None,
                    done: true,
                    error: None,
                },
                Err(error) => {
                    log::warn!("Meeting {meeting_id}: notes failed: {error}");
                    NotesEvent {
                        meeting_id,
                        progress: None,
                        done: true,
                        error: Some(error),
                    }
                }
            };
            this.extra.notes_running.lock().unwrap().remove(&meeting_id);
            this.emit_notes(event);
        });
        Ok(())
    }

    /// Answers a question about one meeting (blocking).
    fn ask(
        &self,
        meeting_id: i64,
        question: &str,
        confirmed_cloud: bool,
    ) -> Result<MeetingQuestion, String> {
        let question = question.trim();
        if question.is_empty() {
            return Err("Type or say a question first.".into());
        }
        if question.chars().count() > MAX_QUESTION_CHARS {
            return Err("That question is too long.".into());
        }
        let (ctx, m) = self.meeting(meeting_id)?;
        Self::ready_for_ai(&m)?;
        let s = settings::get_settings(&self.app);
        let (target, local) =
            ai::target_for_request(&s, self.local_reason_for(&m), confirmed_cloud)?;
        let err = |e: anyhow::Error| format!("{e:#}");
        let segments = ctx.store.all_segments(meeting_id).map_err(err)?;
        let names = ctx.store.speaker_names(meeting_id).map_err(err)?;
        let budget = if local {
            let context = if target.provider.id == crate::local_ai::PROVIDER_ID {
                let chars: usize = segments.iter().map(|s| s.text.len() + 24).sum();
                crate::local_ai::context_for_notes(&target.model, chars)
            } else {
                s.meetings.local_context_tokens
            };
            // The answer, rules and a few turns of history beside it.
            ((context as usize).saturating_sub(2_500)).max(1_000) * 2
        } else {
            CLOUD_QUESTION_CHARS
        };
        let hits = match ask::fts_query(question) {
            Some(fts) => ctx
                .store
                .search_in_meeting(meeting_id, &fts, ask::MAX_HITS)
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let context = ask::context_for_question(&segments, &names, &hits, budget);
        let mut system = ask::build_system_prompt(context.complete, &m.title);
        if !context.complete {
            ask::append_notes_overview(&mut system, &m.ai_notes);
        }
        let system = ask::system_with_transcript(&system, &context);
        let history = ctx.store.questions(meeting_id).map_err(err)?;
        let mut turns: Vec<ChatTurn> = Vec::new();
        for q in history.iter().rev().take(ask::HISTORY_TURNS).rev() {
            turns.push(ChatTurn::new(ChatRole::User, q.question.clone()));
            turns.push(ChatTurn::new(ChatRole::Assistant, q.answer.clone()));
        }
        turns.push(ChatTurn::new(ChatRole::User, question.to_string()));
        let reply = ai::complete_turns(&target, Purpose::MeetingQuestion, &system, &turns)?;
        let answer = notes::sanitize_notes(&reply);
        if answer.is_empty() || notes::looks_like_echoed_prompt(&answer) {
            return Err(
                "The AI didn't give a usable answer. Try another model for meetings.".into(),
            );
        }
        ctx.store
            .add_question(meeting_id, question, &answer, now_ms(), context.complete)
            .map_err(err)
    }

    fn draft_email(&self, meeting_id: i64, confirmed_cloud: bool) -> Result<EmailDraft, String> {
        let (_ctx, m) = self.meeting(meeting_id)?;
        let source = if m.ai_notes.trim().is_empty() {
            m.notes.trim()
        } else {
            m.ai_notes.trim()
        };
        if source.is_empty() {
            return Err("Write notes for this meeting first.".into());
        }
        let s = settings::get_settings(&self.app);
        let (target, _) = ai::target_for_request(&s, self.local_reason_for(&m), confirmed_cloud)?;
        let reply = ai::complete(
            &target,
            Purpose::MeetingNotes,
            ai::NOTES_SYSTEM,
            export::build_email_prompt(&m.title, source),
        )?;
        if notes::looks_like_echoed_prompt(&reply) {
            return Err(
                "The AI didn't give a usable draft. Try another model for meetings.".into(),
            );
        }
        let (subject, body) = export::split_email(&reply, &m.title);
        Ok(EmailDraft { subject, body })
    }

    pub(super) fn export_content(&self, meeting_id: i64) -> Result<ExportParts, String> {
        let (ctx, m) = self.meeting(meeting_id)?;
        let segments = ctx
            .store
            .all_segments(meeting_id)
            .map_err(|e| format!("{e:#}"))?;
        let names = ctx
            .store
            .speaker_names(meeting_id)
            .map_err(|e| format!("{e:#}"))?;
        Ok((m, segments, names))
    }

    fn options(&self) -> Result<MeetingOptions, String> {
        let s = settings::get_settings(&self.app);
        let hardware = self.hardware();
        let mm = self.model_manager();
        let choice = |info: crate::managers::model::ModelInfo| ModelChoice {
            id: info.id,
            name: info.name,
            downloaded: info.is_downloaded,
            size_mb: info.size_mb as u32,
        };
        let models = mm
            .as_ref()
            .map(|mm| {
                let mut models: Vec<ModelChoice> = mm
                    .get_available_models()
                    .into_iter()
                    .filter(|i| i.is_downloaded)
                    .map(choice)
                    .collect();
                models.sort_by(|a, b| a.name.cmp(&b.name));
                models
            })
            .unwrap_or_default();
        let accuracy_model = mm
            .as_ref()
            .and_then(|mm| mm.get_model_info(&s.meetings.accuracy_model))
            .map(choice);
        let templates = self.templates()?;
        Ok(MeetingOptions {
            accuracy_default: hardware.handles_accuracy_pass(),
            hardware,
            accuracy_model,
            models,
            dictation_model: s.selected_model.clone(),
            local_ai_only_policy: admin::policy().meetings_local_ai_only,
            settings: s.meetings,
            templates,
        })
    }

    fn templates(&self) -> Result<NoteTemplates, String> {
        // Custom templates live in the encrypted database: none before
        // Meetings has been used (opening it would create the key).
        let custom = if self.dir.join("meetings.db").exists() {
            self.ctx()?
                .store
                .templates()
                .map_err(|e| format!("{e:#}"))?
        } else {
            Vec::new()
        };
        Ok(NoteTemplates {
            built_in: BuiltInTemplate::ALL.to_vec(),
            custom,
        })
    }

    fn template_exists(&self, id: &str) -> bool {
        if let Some(rest) = id.strip_prefix(CUSTOM_PREFIX) {
            let Ok(n) = rest.parse::<i64>() else {
                return false;
            };
            return self
                .ctx()
                .ok()
                .and_then(|ctx| ctx.store.template(n).ok().flatten())
                .is_some();
        }
        BuiltInTemplate::from_id(id).is_some()
    }

    pub(super) fn jobs(&self) -> MeetingJobs {
        MeetingJobs {
            notes: self
                .extra
                .notes_running
                .lock()
                .unwrap()
                .iter()
                .copied()
                .collect(),
            accuracy: self
                .extra
                .passes_running
                .lock()
                .unwrap()
                .iter()
                .copied()
                .collect(),
        }
    }
}

/// The accuracy pass's transcriber: the larger model on the meetings' own
/// worker, silence cut out as live meetings do.
struct PassTranscriber {
    app: AppHandle,
    model: String,
}

impl Transcriber for PassTranscriber {
    fn speech(&self, audio: Vec<f32>) -> anyhow::Result<Option<Speech>> {
        let mut vad =
            crate::managers::audio::create_smoothed_detector(VadBackend::Silero, &self.app)?;
        session::speech_in(&mut vad, &audio)
    }

    fn transcribe(&self, audio: Vec<f32>) -> anyhow::Result<String> {
        let manager = self
            .app
            .try_state::<Arc<MeetingsManager>>()
            .ok_or_else(|| anyhow::anyhow!("Meetings aren't ready"))?;
        let tm = self
            .app
            .try_state::<Arc<TranscriptionManager>>()
            .ok_or_else(|| anyhow::anyhow!("transcription isn't ready"))?;
        let engine = manager.extra.pass_engine.get_or_init(new_engine);
        tm.transcribe_private_on(engine, &manager.extra.pass_model, &self.model, audio)
    }
}

/* ─────────────────────────── commands ─────────────────────────── */

fn store_err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_ai_plan(app: AppHandle, meeting_id: i64, task: AiTask) -> Cmd<AiPlan> {
    manager(&app)?.ai_plan(meeting_id, task)
}

/// Starts writing notes; progress and the result come as `meeting-notes`
/// events. A cloud AI needs `confirmed_cloud`.
#[tauri::command]
#[specta::specta]
pub fn generate_meeting_notes(
    app: AppHandle,
    meeting_id: i64,
    template_id: Option<String>,
    confirmed_cloud: bool,
) -> Cmd<()> {
    let m = manager(&app)?;
    let m: Arc<MeetingsManager> = Arc::clone(&m);
    m.generate_notes(meeting_id, template_id, confirmed_cloud)
}

#[tauri::command]
#[specta::specta]
pub async fn ask_about_meeting(
    app: AppHandle,
    meeting_id: i64,
    question: String,
    confirmed_cloud: bool,
) -> Cmd<MeetingQuestion> {
    let m: Arc<MeetingsManager> = Arc::clone(&*manager(&app)?);
    tauri::async_runtime::spawn_blocking(move || m.ask(meeting_id, &question, confirmed_cloud))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
#[specta::specta]
pub fn list_meeting_questions(app: AppHandle, meeting_id: i64) -> Cmd<Vec<MeetingQuestion>> {
    manager(&app)?
        .ctx()?
        .store
        .questions(meeting_id)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn clear_meeting_questions(app: AppHandle, meeting_id: i64) -> Cmd<()> {
    manager(&app)?
        .ctx()?
        .store
        .clear_questions(meeting_id)
        .map_err(store_err)
}

/// The recording binding for a question asked by voice.
const VOICE_QUESTION: &str = "meeting_question";

/// Starts recording a spoken question from the microphone. Refused while
/// anything else is recording (dictation, a question already being asked).
#[tauri::command]
#[specta::specta]
pub fn start_meeting_voice_question(app: AppHandle) -> Cmd<()> {
    let rm = app
        .try_state::<Arc<crate::managers::audio::AudioRecordingManager>>()
        .ok_or_else(|| "The microphone isn't ready yet.".to_string())?;
    rm.try_start_recording(
        VOICE_QUESTION,
        crate::audio_toolkit::audio::VadPolicy::Offline,
    )
    .map(|_| ())
    .map_err(|e| format!("{e:#}"))
}

/// Stops the spoken question and returns its text, transcribed on this
/// computer. `cancel`: discard it instead.
#[tauri::command]
#[specta::specta]
pub async fn stop_meeting_voice_question(app: AppHandle, cancel: bool) -> Cmd<String> {
    let rm = Arc::clone(
        &*app
            .try_state::<Arc<crate::managers::audio::AudioRecordingManager>>()
            .ok_or_else(|| "The microphone isn't ready yet.".to_string())?,
    );
    if cancel {
        rm.cancel_recording();
        return Ok(String::new());
    }
    let tm = Arc::clone(
        &*app
            .try_state::<Arc<TranscriptionManager>>()
            .ok_or_else(|| "Transcription isn't ready yet.".to_string())?,
    );
    tauri::async_runtime::spawn_blocking(move || {
        let generation = rm.cancel_generation();
        let Some(audio) = rm.stop_recording(VOICE_QUESTION, generation) else {
            return Ok(String::new());
        };
        if audio.is_empty() {
            return Ok(String::new());
        }
        // A question about a private meeting: never logged, and translated
        // only as meetings are.
        tm.transcribe_private(audio)
            .map(|t| t.trim().to_string())
            .map_err(|e| format!("{e:#}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
#[specta::specta]
pub async fn draft_meeting_email(
    app: AppHandle,
    meeting_id: i64,
    confirmed_cloud: bool,
) -> Cmd<EmailDraft> {
    let m: Arc<MeetingsManager> = Arc::clone(&*manager(&app)?);
    tauri::async_runtime::spawn_blocking(move || m.draft_email(meeting_id, confirmed_cloud))
        .await
        .map_err(|e| e.to_string())?
}

/// Opens the user's email program with a draft (never sends). Returns
/// whether the body had to be shortened to fit the link.
#[tauri::command]
#[specta::specta]
pub fn open_meeting_email(app: AppHandle, subject: String, body: String) -> Cmd<bool> {
    use tauri_plugin_opener::OpenerExt;
    let (link, shortened) = export::mailto(&subject, &body);
    app.opener()
        .open_url(link, None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(shortened)
}

#[tauri::command]
#[specta::specta]
pub fn export_meeting(
    app: AppHandle,
    meeting_id: i64,
    format: MeetingExportFormat,
    include_transcript: bool,
    labels: ExportLabels,
    path: String,
) -> Cmd<()> {
    let (m, segments, names) = manager(&app)?.export_content(meeting_id)?;
    let content = ExportContent {
        meeting: &m,
        segments: &segments,
        speaker_names: &names,
        include_transcript,
        labels: &labels,
    };
    export::write(&content, format, &PathBuf::from(path)).map_err(store_err)
}

/// The export as Markdown text, for Copy.
#[tauri::command]
#[specta::specta]
pub fn meeting_as_markdown(
    app: AppHandle,
    meeting_id: i64,
    include_transcript: bool,
    labels: ExportLabels,
) -> Cmd<String> {
    let (m, segments, names) = manager(&app)?.export_content(meeting_id)?;
    Ok(export::markdown(&ExportContent {
        meeting: &m,
        segments: &segments,
        speaker_names: &names,
        include_transcript,
        labels: &labels,
    }))
}

#[tauri::command]
#[specta::specta]
pub fn edit_meeting_ai_notes(app: AppHandle, meeting_id: i64, notes: String) -> Cmd<()> {
    manager(&app)?
        .ctx()?
        .store
        .edit_ai_notes(meeting_id, &notes)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn set_meeting_template(app: AppHandle, meeting_id: i64, template_id: String) -> Cmd<()> {
    let m = manager(&app)?;
    if !template_id.is_empty() && !m.template_exists(&template_id) {
        return Err("No such template.".into());
    }
    m.ctx()?
        .store
        .set_template(meeting_id, &template_id)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn set_meeting_local_ai_only(app: AppHandle, meeting_id: i64, on: bool) -> Cmd<()> {
    manager(&app)?
        .ctx()?
        .store
        .set_local_ai_only(meeting_id, on)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn set_meeting_matter(app: AppHandle, meeting_id: i64, matter: String) -> Cmd<()> {
    if matter.chars().count() > 200 {
        return Err("That is too long.".into());
    }
    manager(&app)?
        .ctx()?
        .store
        .set_matter(meeting_id, &matter)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn set_meeting_tags(app: AppHandle, meeting_id: i64, tags: Vec<String>) -> Cmd<Vec<String>> {
    manager(&app)?
        .ctx()?
        .store
        .set_tags(meeting_id, &tags)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn list_meeting_tags(app: AppHandle) -> Cmd<Vec<String>> {
    let m = manager(&app)?;
    if !m.dir.join("meetings.db").exists() {
        return Ok(Vec::new());
    }
    m.ctx()?.store.all_tags().map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_speakers(app: AppHandle, meeting_id: i64) -> Cmd<Vec<super::MeetingSpeaker>> {
    manager(&app)?
        .ctx()?
        .store
        .speakers(meeting_id)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn rename_meeting_speaker(
    app: AppHandle,
    meeting_id: i64,
    speaker_key: String,
    name: String,
) -> Cmd<()> {
    if name.chars().count() > 60 {
        return Err("That name is too long.".into());
    }
    manager(&app)?
        .ctx()?
        .store
        .rename_speaker(meeting_id, &speaker_key, &name)
        .map_err(store_err)
}

#[tauri::command]
#[specta::specta]
pub fn retry_meeting_accuracy_pass(app: AppHandle, meeting_id: i64) -> Cmd<()> {
    let m: Arc<MeetingsManager> = Arc::clone(&*manager(&app)?);
    m.retry_pass(meeting_id)
}

/// The answer to "Download the accuracy model (1.5 GB)?" for a meeting
/// whose pass is waiting for it.
#[tauri::command]
#[specta::specta]
pub fn answer_meeting_accuracy_download(
    app: AppHandle,
    meeting_id: i64,
    download: bool,
) -> Cmd<()> {
    let m: Arc<MeetingsManager> = Arc::clone(&*manager(&app)?);
    m.answer_download(meeting_id, download)
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_jobs(app: AppHandle) -> Cmd<MeetingJobs> {
    Ok(manager(&app)?.jobs())
}

#[tauri::command]
#[specta::specta]
pub fn get_meeting_options(app: AppHandle) -> Cmd<MeetingOptions> {
    manager(&app)?.options()
}

#[tauri::command]
#[specta::specta]
pub fn change_meeting_settings(app: AppHandle, meetings: MeetingSettings) -> Cmd<()> {
    let manager = manager(&app)?;
    let mut meetings = meetings;
    meetings.local_context_tokens = meetings.local_context_tokens.clamp(2_048, 131_072);
    meetings.billing_increment_minutes = meetings.billing_increment_minutes.min(60);
    if !manager.template_exists(&meetings.default_template) {
        meetings.default_template = BuiltInTemplate::General.id().to_string();
    }
    if let Some(id) = meetings.ai_provider_id.as_deref() {
        if admin::policy().hides(id) {
            return Err("Your administrator has turned that AI off.".into());
        }
    }
    let mut s = settings::get_settings(&app);
    // Given only by answering the download question, never taken back by a
    // settings page that loaded before it.
    meetings.accuracy_download_approved |= s.meetings.accuracy_download_approved;
    let model_changed = s.meetings.model != meetings.model;
    s.meetings = meetings;
    settings::write_settings(&app, s);
    if model_changed {
        manager.release_live_engine();
    }
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "meetings" }),
    );
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn save_note_template(app: AppHandle, template: CustomTemplate) -> Cmd<CustomTemplate> {
    let template = template.validated()?;
    let store = manager(&app)?.ctx()?.store;
    let id = store
        .save_template(&template, now_ms())
        .map_err(store_err)?;
    Ok(CustomTemplate { id, ..template })
}

#[tauri::command]
#[specta::specta]
pub fn delete_note_template(app: AppHandle, id: i64) -> Cmd<()> {
    manager(&app)?
        .ctx()?
        .store
        .delete_template(id)
        .map_err(store_err)?;
    // A default that pointed at it goes back to General.
    let mut s = settings::get_settings(&app);
    if s.meetings.default_template == format!("{CUSTOM_PREFIX}{id}") {
        s.meetings.default_template = BuiltInTemplate::General.id().to_string();
        settings::write_settings(&app, s);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accuracy_model_is_never_downloaded_without_asking() {
        let mut meetings = MeetingSettings::default();
        assert!(!meetings.accuracy_download_approved, "asks by default");
        assert!(needs_download_approval(false, &meetings));
        // Already on this computer: nothing to ask.
        assert!(!needs_download_approval(true, &meetings));
        meetings.accuracy_download_approved = true;
        assert!(!needs_download_approval(false, &meetings));
    }

    #[test]
    fn waiting_for_the_download_answer_is_stored_and_read_back() {
        use super::super::AccuracyStatus;
        let s = AccuracyStatus::NeedsDownload;
        assert_eq!(AccuracyStatus::from_db_str(s.as_db_str()), s);
        assert_eq!(serde_json::to_string(&s).unwrap(), "\"needs_download\"");
    }
}
