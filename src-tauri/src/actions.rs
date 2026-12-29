#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use crate::apple_intelligence;
use crate::assistant::AskMode;
use crate::audio_feedback::{play_feedback_sound, play_feedback_sound_blocking, SoundType};
use crate::audio_toolkit::VadPolicy;
use crate::managers::audio::{recording_error_type, AudioRecordingManager};
use crate::managers::history::HistoryManager;
use crate::managers::model::ModelManager;
use crate::managers::transcription::policy::{live_decode, LiveDecode, ModelTraits};
use crate::managers::transcription::StreamWorkKind;
use crate::managers::transcription::{Transcription, TranscriptionManager};
use crate::settings::{get_settings, AppSettings, OverlayStyle, APPLE_INTELLIGENCE_PROVIDER_ID};
use crate::shortcut;
use crate::tray::{set_tray_state, TrayIconState};
use crate::utils::{
    self, show_processing_overlay, show_recording_overlay, show_transcribing_overlay,
};
use crate::TranscriptionCoordinator;
use log::{debug, error, warn};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri::{AppHandle, Emitter};
use tauri_specta::Event;

/// How a dictation ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptionOutcome {
    /// The text was typed.
    Typed,
    /// Nothing was heard, so nothing was typed.
    Empty,
    /// The microphone sent only digital silence (e.g. muted).
    Silent,
    /// Transcribing or pasting failed.
    Failed,
}

/// Emitted when a dictation finishes (not on cancel); onboarding uses it to measure speed.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct TranscriptionCompleteEvent {
    pub outcome: TranscriptionOutcome,
    pub audio_seconds: f64,
    pub wait_seconds: f64,
}

fn emit_transcription_complete(
    app: &AppHandle,
    outcome: TranscriptionOutcome,
    sample_count: usize,
    stop_time: Instant,
) {
    let event = TranscriptionCompleteEvent {
        outcome,
        audio_seconds: sample_count as f64
            / crate::audio_toolkit::constants::WHISPER_SAMPLE_RATE as f64,
        wait_seconds: stop_time.elapsed().as_secs_f64(),
    };
    if let Err(e) = event.emit(app) {
        warn!("Failed to emit transcription complete: {e}");
    }
}

/// Nothing to type: `Silent` if the microphone sent only zeros, else `Empty`.
fn empty_outcome(input_silent: bool) -> TranscriptionOutcome {
    if input_silent {
        TranscriptionOutcome::Silent
    } else {
        TranscriptionOutcome::Empty
    }
}

const CANCELLATION_POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Bumped per recording session, so a late paste from an earlier session
/// doesn't reset the tray or hide the overlay of a newer one.
static RECORDING_SESSION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, serde::Serialize)]
struct RecordingErrorEvent {
    error_type: String,
    detail: Option<String>,
}

/// Drop guard that finishes the transcription pipeline, including immediate
/// model unloading on early exits.
struct FinishGuard(AppHandle, Arc<TranscriptionManager>);
impl Drop for FinishGuard {
    fn drop(&mut self) {
        self.1.maybe_unload_immediately("transcription session");
        if let Some(c) = self.0.try_state::<TranscriptionCoordinator>() {
            c.notify_processing_finished();
        }
        // The pipeline just freed its large transient buffers (captured PCM,
        // WAV copy, engine scratch); hand the cached pages back to the OS so
        // they don't sit in malloc arenas until they get swapped out (#1792).
        crate::memory::trim_freed_memory();
    }
}

/// Kusema: the last press of an Assistant or editing hotkey said why it
/// couldn't start (no window to look at or edit), so its release does nothing.
static PRESS_REFUSED: AtomicBool = AtomicBool::new(false);

// Shortcut Action Trait
pub trait ShortcutAction: Send + Sync {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
}

// Transcribe Action
struct TranscribeAction {
    post_process: bool,
    /// Kusema Assistant mode: answer the text instead of pasting it.
    assistant: Option<AskMode>,
}

/// Field name for structured output JSON schema
const TRANSCRIPTION_FIELD: &str = "transcription";

/// Strip invisible Unicode characters that some LLMs may insert
fn strip_invisible_chars(s: &str) -> String {
    s.replace(['\u{200B}', '\u{200C}', '\u{200D}', '\u{FEFF}'], "")
}

/// Strip a leading `<think>...</think>` block. Some endpoints can't disable
/// reasoning, and some local servers put the reasoning text into `content`
/// instead of a separate field — without this the user would get the model's
/// chain of thought pasted along with the cleaned transcription.
pub(crate) fn strip_think_block(s: &str) -> &str {
    if let Some(rest) = s.trim_start().strip_prefix("<think>") {
        if let Some(end) = rest.find("</think>") {
            return rest[end + "</think>".len()..].trim_start();
        }
    }
    s
}

/// Build a system prompt from the user's prompt template.
/// Removes `${output}` placeholder since the transcription is sent as the user message.
fn build_system_prompt(prompt_template: &str) -> String {
    prompt_template.replace("${output}", "").trim().to_string()
}

/// The prompt with `transcription` in place of `${output}`. When the
/// prompt opens with the transcript (`<transcript>${output}</transcript>`,
/// as the built-in prompts do), the transcript moves to the end: the
/// instructions stay the same from one dictation to the next, so a local
/// server (llama.cpp, Ollama, LM Studio) reuses them from its prompt cache
/// instead of reading them again after every new transcript.
pub(crate) fn instructions_first(prompt: &str, transcription: &str) -> String {
    const OPENING: &str = "<transcript>\n${output}\n</transcript>";
    let trimmed = prompt.trim_start();
    let Some(rest) = trimmed.strip_prefix(OPENING) else {
        return prompt.replace("${output}", transcription);
    };
    if rest.contains("${output}") {
        return prompt.replace("${output}", transcription);
    }
    let rest = rest.trim_start().replacen(
        "The above is",
        "The text in the <transcript> tags at the end is",
        1,
    );
    format!(
        "{}\n\n<transcript>\n{}\n</transcript>",
        rest.trim_end(),
        transcription
    )
}

/// Returns `true` when a transcription has no meaningful content to
/// post-process (empty or whitespace-only). Used to skip the post-processing
/// LLM call when nothing was actually transcribed, which would otherwise make
/// the model reply with an error message such as "you need to provide the
/// transcription".
fn is_blank_transcription(transcription: &str) -> bool {
    transcription.trim().is_empty()
}

pub(crate) async fn complete_unless_cancelled<F, C>(
    operation: F,
    is_cancelled: C,
) -> Option<F::Output>
where
    F: Future,
    C: Fn() -> bool,
{
    tokio::pin!(operation);

    loop {
        if is_cancelled() {
            return None;
        }

        if let Ok(result) =
            tokio::time::timeout(CANCELLATION_POLL_INTERVAL, operation.as_mut()).await
        {
            return Some(result);
        }
    }
}

fn should_use_streaming_overlay(style: OverlayStyle, is_streaming: bool) -> bool {
    style == OverlayStyle::Live && is_streaming
}

/// Kusema: `style` is the app's style (see `crate::app_styles`), if it has one.
async fn post_process_transcription(
    settings: &AppSettings,
    transcription: &str,
    style: Option<&str>,
) -> Option<String> {
    if is_blank_transcription(transcription) {
        debug!("Post-processing skipped because the transcription is empty");
        return None;
    }

    let provider = match settings.active_post_process_provider().cloned() {
        Some(provider) => provider,
        None => {
            debug!("Post-processing enabled but no provider is selected");
            return None;
        }
    };

    let model = settings
        .post_process_models
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();

    if model.trim().is_empty() {
        debug!(
            "Post-processing skipped because provider '{}' has no model configured",
            provider.id
        );
        return None;
    }

    let prompt = match selected_prompt(settings) {
        Some(prompt) => prompt.prompt.clone(),
        None => {
            debug!(
                "Post-processing skipped because prompt '{}' was not found",
                settings
                    .post_process_selected_prompt_id
                    .as_deref()
                    .unwrap_or_default()
            );
            return None;
        }
    };

    if prompt.trim().is_empty() {
        debug!("Post-processing skipped because the selected prompt is empty");
        return None;
    }
    let prompt = match style {
        Some(style) => crate::app_styles::with_style(&prompt, style),
        None => prompt,
    };

    debug!(
        "Starting LLM post-processing with provider '{}' (model: {})",
        provider.id, model
    );

    let api_key = settings
        .post_process_api_keys
        .get(&provider.id)
        .cloned()
        .unwrap_or_default();

    // Kusema: Claude on Amazon Bedrock takes the Messages API (see bedrock.rs).
    let provider = crate::bedrock::for_model(&provider, &model);

    // Ask these providers to skip reasoning/thinking — post-processing rarely
    // benefits from it and it adds seconds of latency. llm_client picks the
    // field the endpoint understands and retries without it if rejected.
    let disable_reasoning =
        crate::local_providers::key_optional(&provider.id) || provider.id == "openrouter";

    if provider.supports_structured_output {
        debug!("Using structured outputs for provider '{}'", provider.id);

        let system_prompt = build_system_prompt(&prompt);
        let user_content = transcription.to_string();

        // Handle Apple Intelligence separately since it uses native Swift APIs
        if provider.id == APPLE_INTELLIGENCE_PROVIDER_ID {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                if !apple_intelligence::check_apple_intelligence_availability() {
                    debug!(
                        "Apple Intelligence selected but not currently available on this device"
                    );
                    return None;
                }

                let token_limit = model.trim().parse::<i32>().unwrap_or(0);
                return match apple_intelligence::process_text_with_system_prompt(
                    &system_prompt,
                    &user_content,
                    token_limit,
                ) {
                    Ok(result) => {
                        if result.trim().is_empty() {
                            debug!("Apple Intelligence returned an empty response");
                            None
                        } else {
                            let result = strip_invisible_chars(&result);
                            debug!(
                                "Apple Intelligence post-processing succeeded. Output length: {} chars",
                                result.len()
                            );
                            Some(result)
                        }
                    }
                    Err(err) => {
                        error!("Apple Intelligence post-processing failed: {}", err);
                        None
                    }
                };
            }

            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            {
                debug!("Apple Intelligence provider selected on unsupported platform");
                return None;
            }
        }

        // Define JSON schema for transcription output
        let json_schema = serde_json::json!({
            "type": "object",
            "properties": {
                (TRANSCRIPTION_FIELD): {
                    "type": "string",
                    "description": "The cleaned and processed transcription text"
                }
            },
            "required": [TRANSCRIPTION_FIELD],
            "additionalProperties": false
        });

        match crate::llm_client::send_chat_completion_with_schema(
            &provider,
            api_key.clone(),
            &model,
            user_content,
            Some(system_prompt),
            Some(json_schema),
            disable_reasoning,
        )
        .await
        {
            Ok(Some(content)) => {
                // Parse the JSON response to extract the transcription field
                let content = strip_think_block(&content);
                match serde_json::from_str::<serde_json::Value>(content) {
                    Ok(json) => {
                        if let Some(transcription_value) =
                            json.get(TRANSCRIPTION_FIELD).and_then(|t| t.as_str())
                        {
                            let result = strip_invisible_chars(transcription_value);
                            debug!(
                                "Structured output post-processing succeeded for provider '{}'. Output length: {} chars",
                                provider.id,
                                result.len()
                            );
                            return Some(result);
                        } else {
                            error!("Structured output response missing 'transcription' field");
                            return Some(strip_invisible_chars(content));
                        }
                    }
                    Err(e) => {
                        error!(
                            "Failed to parse structured output JSON: {}. Returning raw content.",
                            e
                        );
                        return Some(strip_invisible_chars(content));
                    }
                }
            }
            Ok(None) => {
                error!("LLM API response has no content");
                return None;
            }
            Err(e) if crate::network::is_blocked(&e) => {
                warn!("{e}");
                return None;
            }
            Err(e) => {
                warn!(
                    "Structured output failed for provider '{}': {}. Falling back to legacy mode.",
                    provider.id, e
                );
                // Fall through to legacy mode below
            }
        }
    }

    // Legacy mode: the prompt with the text in place of ${output}, the
    // instructions first so a local server can reuse them from its cache.
    let processed_prompt = instructions_first(&prompt, transcription);
    debug!("Processed prompt length: {} chars", processed_prompt.len());

    match crate::llm_client::send_chat_completion(
        &provider,
        api_key,
        &model,
        processed_prompt,
        disable_reasoning,
    )
    .await
    {
        Ok(Some(content)) => {
            let content = strip_invisible_chars(strip_think_block(&content));
            debug!(
                "LLM post-processing succeeded for provider '{}'. Output length: {} chars",
                provider.id,
                content.len()
            );
            Some(content)
        }
        Ok(None) => {
            error!("LLM API response has no content");
            None
        }
        Err(e) => {
            error!(
                "LLM post-processing failed for provider '{}': {}. Falling back to original transcription.",
                provider.id,
                e
            );
            None
        }
    }
}

/// The cleanup prompt: the one selected, or the first (the default, which
/// setup writes for the role) when none was ever picked. Kusema's AI cleanup
/// switch is on the Simple page and the prompt list isn't, so a new user
/// turning cleanup on has no prompt selected.
fn selected_prompt(settings: &AppSettings) -> Option<&crate::settings::LLMPrompt> {
    match &settings.post_process_selected_prompt_id {
        Some(id) => settings.post_process_prompts.iter().find(|p| &p.id == id),
        None => settings.post_process_prompts.first(),
    }
}

/// Saves how long a built-in cleanup took: averaged with the last one, or
/// (a fresh measurement) in its place.
fn record_cleanup_time(app: &AppHandle, model: &str, took: Duration, average: bool) {
    let ms = took.as_millis().min(u32::MAX as u128) as u32;
    let mut settings = get_settings(app);
    let value = match settings.local_ai_cleanup_ms.get(model) {
        Some(old) if average => (old + ms) / 2,
        _ => ms,
    };
    settings
        .local_ai_cleanup_ms
        .insert(model.to_string(), value);
    crate::settings::write_settings(app, settings);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "local_ai_cleanup_ms" }),
    );
}

/// A made-up dictation of typical length, for timing cleanup.
const SAMPLE_DICTATION: &str = "um so the the client called this morning and uh \
    she wants to move the meeting to Thursday no sorry Wednesday at ten and \
    can you send her the updated agreement before then";

/// Times AI cleanup of one dictation with a built-in model on this
/// computer: once to load it (not counted), then once more. Runs after the
/// model's download; the memory safeguard applies as to any request.
pub(crate) async fn measure_local_cleanup(app: AppHandle, model: String) {
    let mut settings = get_settings(&app);
    settings.post_process_provider_id = crate::local_ai::PROVIDER_ID.to_string();
    settings
        .post_process_models
        .insert(crate::local_ai::PROVIDER_ID.to_string(), model.clone());
    if post_process_transcription(&settings, SAMPLE_DICTATION, None)
        .await
        .is_none()
    {
        log::info!("Built-in local AI: couldn't time cleanup with {model} now");
        return;
    }
    let started = Instant::now();
    if post_process_transcription(&settings, SAMPLE_DICTATION, None)
        .await
        .is_some()
    {
        let took = started.elapsed();
        log::info!(
            "Built-in local AI: cleanup of a sample dictation takes {} ms with {model}",
            took.as_millis()
        );
        record_cleanup_time(&app, &model, took, false);
        decide_cleanup_default(&app, &model);
    }
}

/// Setup's cleanup choice for the built-in AI was a guess (see
/// `cleanup_auto_pending`): the first timing decides it, unless the user
/// has flipped the switch since or chose another AI.
fn decide_cleanup_default(app: &AppHandle, model: &str) {
    let mut settings = get_settings(app);
    let Some(ms) = settings.local_ai_cleanup_ms.get(model).copied() else {
        return;
    };
    let uses_it = settings.post_process_provider_id == crate::local_ai::PROVIDER_ID
        && settings
            .post_process_models
            .get(crate::local_ai::PROVIDER_ID)
            .map(String::as_str)
            == Some(model);
    if !settings.cleanup_auto_pending || !uses_it {
        return;
    }
    let on = cleanup_default_for(ms);
    log::info!(
        "Built-in local AI: cleanup takes {ms} ms here, so AI cleanup is {} by default",
        if on { "on" } else { "off" }
    );
    settings.post_process_enabled = on;
    settings.cleanup_auto_pending = false;
    crate::settings::write_settings(app, settings);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "post_process_enabled" }),
    );
}

/// On by default when one dictation's cleanup is quick.
fn cleanup_default_for(ms: u32) -> bool {
    ms <= crate::local_ai::FAST_CLEANUP_MS
}

pub(crate) struct ProcessedTranscription {
    pub final_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt: Option<String>,
}

pub(crate) async fn process_transcription_output(
    app: &AppHandle,
    transcription: &str,
    post_process: bool,
) -> ProcessedTranscription {
    let settings = get_settings(app);
    let mut final_text = transcription.to_string();
    let mut post_processed_text: Option<String> = None;
    let mut post_process_prompt: Option<String> = None;

    if post_process {
        // Kusema: Privileged mode. The text is still typed, just not cleaned up;
        // the choke point refuses the request and records that it did.
        if let Some(provider) = settings.active_post_process_provider().filter(|provider| {
            provider.id != APPLE_INTELLIGENCE_PROVIDER_ID
                && crate::network::would_block(
                    crate::network::Purpose::PostProcessing,
                    &provider.base_url,
                )
        }) {
            crate::network::announce_refusal(app, &provider.label);
        }
        // Kusema styles per app: the program the text is about to go into.
        let style = crate::app_styles::for_foreground(&settings);
        if let Some(style) = &style {
            crate::app_styles::announce(app, style);
        }
        let style = style.as_ref().map(|s| s.instruction.as_str());
        // The built-in model's cleanup time, when it was already running (a
        // cold start's loading time isn't the cost of a dictation).
        let timed_model = settings
            .active_post_process_provider()
            .filter(|p| p.id == crate::local_ai::PROVIDER_ID)
            .and_then(|_| {
                settings
                    .post_process_models
                    .get(crate::local_ai::PROVIDER_ID)
            })
            .filter(|m| crate::local_ai::running_model().as_deref() == Some(m.as_str()))
            .cloned();
        let started = Instant::now();
        if let Some(processed_text) =
            post_process_transcription(&settings, &final_text, style).await
        {
            if let Some(model) = timed_model {
                record_cleanup_time(app, &model, started.elapsed(), true);
            }
            post_processed_text = Some(processed_text.clone());
            final_text = processed_text;

            if let Some(prompt) = selected_prompt(&settings) {
                post_process_prompt = Some(prompt.prompt.clone());
            }
        }
    }

    ProcessedTranscription {
        final_text,
        post_processed_text,
        post_process_prompt,
    }
}

impl ShortcutAction for TranscribeAction {
    fn start(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        let start_time = Instant::now();
        debug!("TranscribeAction::start called for binding: {}", binding_id);
        // Kusema: a new recording interrupts a spoken reply; an assistant
        // question gets the voice ready while the user speaks.
        crate::tts::stop(app);
        if matches!(self.assistant, Some(AskMode::Plain | AskMode::Screen)) {
            crate::tts::prepare(app);
            // Kusema paste-the-answer: where "…and type it" would type.
            crate::assistant::note_target_at_press(app);
        }
        // Kusema: dictation that starts "Kusema, …" is routed when it's
        // transcribed; note where the user is now.
        if self.assistant.is_none() {
            crate::kusema_key::note_press(app);
        }
        // The window is captured now, before any overlay of ours can cover it.
        // If there's nothing that can be captured, say why instead of recording.
        PRESS_REFUSED.store(false, Ordering::SeqCst);
        if self.assistant == Some(AskMode::Screen) && !crate::screen::capture_at_press(app) {
            PRESS_REFUSED.store(true, Ordering::SeqCst);
            return;
        }
        // Kusema voice editing: the window and control with the caret, likewise.
        if self.assistant == Some(AskMode::Edit) && !crate::voice_edit::at_press(app) {
            PRESS_REFUSED.store(true, Ordering::SeqCst);
            return;
        }

        // Load model in the background
        let tm = app.state::<Arc<TranscriptionManager>>();
        let rm = app.state::<Arc<AudioRecordingManager>>();

        // Load ASR model and VAD model in parallel
        let kickoff_started = Instant::now();
        tm.initiate_model_load();
        let rm_clone = Arc::clone(&rm);
        std::thread::spawn(move || {
            if let Err(e) = rm_clone.preload_vad() {
                debug!("VAD pre-load failed: {}", e);
            }
        });
        let kickoff_elapsed = kickoff_started.elapsed();

        // Don't open the mic if nothing can transcribe the recording; the load
        // kicked off above fails and reports why.
        if !tm.is_model_loaded() {
            let selected_model = get_settings(app).selected_model;
            if let Err(e) = app
                .state::<Arc<ModelManager>>()
                .get_model_path(&selected_model)
            {
                warn!("Not starting recording: no model can transcribe it ({})", e);
                return;
            }
        }

        let binding_id = binding_id.to_string();
        RECORDING_SESSION.fetch_add(1, Ordering::SeqCst);
        let tray_started = Instant::now();
        set_tray_state(app, TrayIconState::Recording);
        let tray_elapsed = tray_started.elapsed();

        // Get the microphone mode to determine audio feedback timing
        let plan_started = Instant::now();
        let settings = get_settings(app);
        let is_always_on = settings.always_on_microphone;

        let selected_model_info = app
            .state::<Arc<ModelManager>>()
            .get_model_info(&settings.selected_model);

        // Use the app-facing model capability as the single pre-recording source
        // for live streaming decisions. Unknown support is represented as false
        // until the model registry is updated by discovery or runtime load.
        let model_supports_streaming = selected_model_info
            .as_ref()
            .map(|m| m.supports_streaming)
            .unwrap_or(false)
            // Kusema: a model's stream is only the live preview; off with it.
            && crate::preview::enabled(&settings);
        let vad_policy = if !settings.vad_enabled {
            VadPolicy::Disabled
        } else if model_supports_streaming {
            VadPolicy::Streaming
        } else {
            VadPolicy::Offline
        };
        // Before the model loads, whether it keeps its accuracy on long audio
        // is unknown, so assume not: the worker decides again with the loaded
        // model, and a wrong guess costs only an idle worker.
        let expected_model = ModelTraits {
            streaming: model_supports_streaming,
            long_form: false,
        };
        if live_decode(expected_model, settings.long_form_chunking) != LiveDecode::None {
            tm.start_stream();
        }
        let plan_elapsed = plan_started.elapsed();

        // Sizing the overlay follows the same advertised capability. A model that
        // doesn't stream (or whose capability is not known yet) gets the compact
        // pill instead of an oversized transparent live window.
        let overlay_started = Instant::now();
        // Kusema: the pill's mode icon.
        crate::overlay::set_mode(
            app,
            match self.assistant {
                Some(AskMode::Plain) => "ask",
                Some(AskMode::Screen) => "ask_screen",
                Some(AskMode::Edit) => "edit",
                None => "dictation",
            },
        );
        match settings.overlay_style {
            // Kusema: says which mode is listening.
            OverlayStyle::Live | OverlayStyle::Minimal if self.assistant == Some(AskMode::Edit) => {
                utils::show_editing_overlay(app)
            }
            OverlayStyle::Live if model_supports_streaming => utils::show_streaming_overlay(app),
            OverlayStyle::Live | OverlayStyle::Minimal => show_recording_overlay(app),
            OverlayStyle::None => {} // show_overlay_state no-ops on None anyway
        }
        // Everything above runs before capture can begin, so each span here is
        // added keypress->capture latency.
        debug!(
            "start-path pre-recording steps: model_kickoff={:?} tray={:?} settings+stream_plan={:?} overlay={:?}",
            kickoff_elapsed,
            tray_elapsed,
            plan_elapsed,
            overlay_started.elapsed()
        );
        debug!("Microphone mode - always_on: {}", is_always_on);

        let mut recording_error: Option<anyhow::Error> = None;
        let recording_start_time = Instant::now();
        match rm.try_start_recording(&binding_id, vad_policy) {
            Ok(readiness) => {
                debug!(
                    "Recording request accepted in {:?}; waiting for first microphone samples",
                    recording_start_time.elapsed()
                );
                let generation = readiness.generation();
                let app_clone = app.clone();
                let rm_clone = Arc::clone(&rm);
                std::thread::spawn(move || {
                    if !readiness.wait() {
                        debug!("Microphone readiness wait ended without receiving samples");
                        return;
                    }

                    // Development-only preview hook for evaluating the brief
                    // arming animation on hardware that normally starts too fast
                    // to make it visible.
                    #[cfg(debug_assertions)]
                    if let Ok(delay_ms) = std::env::var("HANDY_DEBUG_MIC_READY_DELAY_MS")
                        .unwrap_or_default()
                        .parse::<u64>()
                    {
                        let delay_ms = delay_ms.min(10_000);
                        if delay_ms > 0 {
                            debug!("Delaying microphone-ready cue by {delay_ms}ms for UI preview");
                            std::thread::sleep(Duration::from_millis(delay_ms));
                        }
                    }

                    if !rm_clone.is_recording_readiness_current(generation) {
                        debug!("Microphone became ready for an inactive recording");
                        return;
                    }

                    debug!("Microphone is receiving samples; recording is ready");
                    utils::emit_recording_ready(&app_clone);

                    // The start chime is a readiness cue, so it must follow the
                    // first real input callback rather than Stream::play() or a
                    // fixed delay. The helper returns immediately when feedback
                    // is disabled; mute still follows the same readiness point.
                    if rm_clone.is_recording_readiness_current(generation) {
                        play_feedback_sound_blocking(&app_clone, SoundType::Start);
                    }
                    if rm_clone.is_recording_readiness_current(generation) {
                        rm_clone.apply_mute();
                    }
                });
            }
            Err(e) => {
                debug!("Failed to start recording: {}", e);
                recording_error = Some(e);
            }
        }

        if recording_error.is_none() {
            // Dynamically register the cancel shortcut in a separate task to avoid deadlock
            shortcut::register_cancel_shortcut(app);
        } else {
            // Starting failed (for example due to blocked microphone permissions).
            // Revert UI state so we don't stay stuck in the recording overlay.
            tm.cancel_stream();
            utils::hide_recording_overlay(app);
            set_tray_state(app, TrayIconState::Idle);
            if let Some(err) = recording_error {
                let _ = app.emit(
                    "recording-error",
                    RecordingErrorEvent {
                        error_type: recording_error_type(&err).to_string(),
                        detail: Some(format!("{err:#}")),
                    },
                );
            }
        }

        debug!(
            "TranscribeAction::start completed in {:?}",
            start_time.elapsed()
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        // Kusema: the press said why it couldn't start; there's nothing to
        // stop, and a "Transcribing" pill would replace that message.
        if PRESS_REFUSED.swap(false, Ordering::SeqCst) {
            debug!("TranscribeAction::stop: the press was refused, nothing to stop");
            // Still tells the coordinator this take is over.
            drop(FinishGuard(
                app.clone(),
                Arc::clone(&app.state::<Arc<TranscriptionManager>>()),
            ));
            return;
        }
        // Prevent a slow microphone from emitting a ready event or start chime
        // after the user has already requested stop.
        app.state::<Arc<AudioRecordingManager>>()
            .invalidate_recording_readiness();

        // Unregister the cancel shortcut when transcription stops
        shortcut::unregister_cancel_shortcut(app);

        let stop_time = Instant::now();
        debug!("TranscribeAction::stop called for binding: {}", binding_id);

        let ah = app.clone();
        let rm = Arc::clone(&app.state::<Arc<AudioRecordingManager>>());
        let tm = Arc::clone(&app.state::<Arc<TranscriptionManager>>());
        let hm = Arc::clone(&app.state::<Arc<HistoryManager>>());

        set_tray_state(app, TrayIconState::Transcribing);
        // Stop should give immediate visual feedback. Live streaming can keep
        // the larger panel, but it still switches from listening to a working
        // spinner while the stream finalizes. Non-streaming paths use the
        // compact transcribing pill (None no-ops in show_*).
        let style = get_settings(app).overlay_style;
        // Capture this before finalizing the stream so every later working state
        // targets the same overlay that was shown for this transcription.
        let use_streaming_overlay = should_use_streaming_overlay(style, tm.is_streaming());
        if use_streaming_overlay {
            tm.emit_stream_working(StreamWorkKind::Transcribing);
        } else {
            show_transcribing_overlay(app);
        }

        // Unmute before playing audio feedback so the stop sound is audible
        rm.remove_mute();

        // Play audio feedback for recording stop
        play_feedback_sound(app, SoundType::Stop);

        let binding_id = binding_id.to_string(); // Clone binding_id for the async task
        let post_process = self.post_process;
        let assistant = self.assistant;
        let cancel_generation = rm.cancel_generation();

        tauri::async_runtime::spawn(async move {
            let _guard = FinishGuard(ah.clone(), Arc::clone(&tm));
            // Taken now so it's dropped whichever way this task ends.
            let screenshot = (assistant == Some(AskMode::Screen))
                .then(|| crate::screen::take_capture(&ah))
                .flatten();
            debug!(
                "Starting async transcription task for binding: {}",
                binding_id
            );

            let stop_recording_time = Instant::now();
            if let Some(samples) = rm.stop_recording(&binding_id, cancel_generation) {
                // Read now: by the time transcribing ends, another take may
                // have replaced it.
                let input_silent = rm.last_input_silent();
                debug!(
                    "Recording stopped and samples retrieved in {:?}, sample count: {}",
                    stop_recording_time.elapsed(),
                    samples.len()
                );

                if rm.was_cancelled_since(cancel_generation) {
                    debug!("Transcription operation cancelled after recording stop");
                    tm.cancel_stream();
                    utils::hide_recording_overlay(&ah);
                    set_tray_state(&ah, TrayIconState::Idle);
                    return;
                }

                if samples.is_empty() {
                    debug!("Recording produced no audio samples; skipping persistence");
                    // Tear down any streaming worker so its channel doesn't leak
                    // and block the next start_stream.
                    tm.cancel_stream();
                    utils::hide_recording_overlay(&ah);
                    set_tray_state(&ah, TrayIconState::Idle);
                    emit_transcription_complete(&ah, empty_outcome(input_silent), 0, stop_time);
                } else {
                    // Save WAV concurrently with transcription
                    let sample_count = samples.len();
                    let file_name = format!("handy-{}.wav", chrono::Utc::now().timestamp());
                    let wav_path = hm.recordings_dir().join(&file_name);
                    let wav_path_for_verify = wav_path.clone();
                    let samples_for_wav = samples.clone();
                    let wav_handle = tauri::async_runtime::spawn_blocking(move || {
                        crate::audio_toolkit::save_wav_file(&wav_path, &samples_for_wav)
                    });

                    // Transcribe concurrently with WAV save: the live decode's
                    // result when it has one (all audio was already fed to it),
                    // otherwise a batch run of the samples. A cancel is surfaced
                    // as an error, so it never starts a batch run.
                    let transcription_time = Instant::now();
                    let transcription_result = tm.transcribe_recording(samples);

                    // Await WAV save and verify
                    let wav_saved = match wav_handle.await {
                        Ok(Ok(())) => {
                            match crate::audio_toolkit::verify_wav_file(
                                &wav_path_for_verify,
                                sample_count,
                            ) {
                                Ok(()) => true,
                                Err(e) => {
                                    error!("WAV verification failed: {}", e);
                                    false
                                }
                            }
                        }
                        Ok(Err(e)) => {
                            error!("Failed to save WAV file: {}", e);
                            false
                        }
                        Err(e) => {
                            error!("WAV save task panicked: {}", e);
                            false
                        }
                    };

                    if rm.was_cancelled_since(cancel_generation) {
                        debug!("Transcription operation cancelled before output handling");
                        utils::hide_recording_overlay(&ah);
                        set_tray_state(&ah, TrayIconState::Idle);
                        return;
                    }

                    match transcription_result {
                        Ok(Transcription {
                            text: transcription,
                            language,
                        }) => {
                            debug!(
                                "Transcription completed in {:?}: '{}'",
                                transcription_time.elapsed(),
                                utils::redact_text(&transcription)
                            );

                            // Kusema: "Kusema, …" asks, edits or looks at the
                            // screen instead of being typed.
                            let mut assistant = assistant;
                            let mut post_process = post_process;
                            let mut screenshot = screenshot;
                            let mut transcription = transcription;
                            if assistant.is_none() {
                                let app_for_route = ah.clone();
                                let said = transcription.clone();
                                let routed = tauri::async_runtime::spawn_blocking(move || {
                                    crate::kusema_key::route_dictation(&app_for_route, &said)
                                })
                                .await
                                .ok()
                                .flatten();
                                match routed {
                                    Some(crate::kusema_key::Routed::As(mode, text, capture)) => {
                                        assistant = Some(mode);
                                        post_process = false;
                                        transcription = text;
                                        if capture.is_some() {
                                            screenshot = capture;
                                        }
                                    }
                                    Some(crate::kusema_key::Routed::Done) => {
                                        // A message about it keeps the pill a while.
                                        if !crate::overlay::notice_showing() {
                                            utils::hide_recording_overlay(&ah);
                                        }
                                        set_tray_state(&ah, TrayIconState::Idle);
                                        return;
                                    }
                                    None => {}
                                }
                            }

                            // Kusema: local cleanup, for text that gets typed.
                            // A question to the Assistant is left as spoken.
                            let transcription = if assistant.is_none() {
                                crate::cleanup::apply(
                                    &get_settings(&ah),
                                    &transcription,
                                    language.as_ref().and_then(|l| l.language.as_deref()),
                                )
                            } else {
                                transcription
                            };

                            if post_process {
                                if use_streaming_overlay {
                                    tm.emit_stream_working(StreamWorkKind::Polishing);
                                } else {
                                    show_processing_overlay(&ah);
                                }
                            }
                            let Some(processed) = complete_unless_cancelled(
                                process_transcription_output(&ah, &transcription, post_process),
                                || rm.was_cancelled_since(cancel_generation),
                            )
                            .await
                            else {
                                debug!("Transcription operation cancelled during output handling");
                                utils::hide_recording_overlay(&ah);
                                set_tray_state(&ah, TrayIconState::Idle);
                                return;
                            };

                            if rm.was_cancelled_since(cancel_generation) {
                                debug!("Transcription operation cancelled before paste");
                                utils::hide_recording_overlay(&ah);
                                set_tray_state(&ah, TrayIconState::Idle);
                                return;
                            }

                            // Save to history if WAV was saved
                            if wav_saved {
                                // Kusema: only a marker, never the screenshot.
                                let transcription = match assistant {
                                    Some(AskMode::Screen) => {
                                        format!("[screenshot] {transcription}")
                                    }
                                    Some(AskMode::Edit) => format!("[edit] {transcription}"),
                                    _ => transcription,
                                };
                                if let Err(err) = hm.save_entry(
                                    file_name,
                                    transcription,
                                    post_process,
                                    processed.post_processed_text.clone(),
                                    processed.post_process_prompt.clone(),
                                    language,
                                ) {
                                    error!("Failed to save history entry: {}", err);
                                }
                            }

                            // Kusema: an edit heard as nothing says so, and so
                            // does a question.
                            let unheard_question = processed.final_text.is_empty()
                                && matches!(assistant, Some(AskMode::Plain | AskMode::Screen))
                                && crate::assistant::tell_failure(
                                    &ah,
                                    &crate::assistant::failure::Failure::NothingHeard,
                                    false,
                                    None,
                                );
                            if processed.final_text.is_empty() && assistant != Some(AskMode::Edit) {
                                if !unheard_question {
                                    utils::hide_recording_overlay(&ah);
                                }
                                set_tray_state(&ah, TrayIconState::Idle);
                                emit_transcription_complete(
                                    &ah,
                                    empty_outcome(input_silent),
                                    sample_count,
                                    stop_time,
                                );
                            } else if let Some(mode) = assistant {
                                if use_streaming_overlay {
                                    tm.emit_stream_working(StreamWorkKind::Polishing);
                                } else {
                                    show_processing_overlay(&ah);
                                }
                                // Escape must reach an in-flight request too.
                                shortcut::register_cancel_shortcut(&ah);
                                let is_cancelled = || rm.was_cancelled_since(cancel_generation);
                                // Kusema: an edit's message keeps the overlay a moment.
                                let mut keep_overlay = false;
                                match mode {
                                    AskMode::Plain => {
                                        crate::assistant::ask(
                                            &ah,
                                            processed.final_text,
                                            crate::assistant::AskOptions::spoken(&ah),
                                            is_cancelled,
                                        )
                                        .await
                                    }
                                    AskMode::Screen => {
                                        crate::assistant::ask_about_screen(
                                            &ah,
                                            processed.final_text,
                                            screenshot,
                                            crate::assistant::AskOptions::spoken(&ah),
                                            is_cancelled,
                                        )
                                        .await
                                    }
                                    AskMode::Edit => {
                                        keep_overlay = crate::voice_edit::handle(
                                            &ah,
                                            processed.final_text,
                                            is_cancelled,
                                        )
                                        .await
                                    }
                                }
                                // A reply still being spoken keeps the UI until it ends.
                                if !rm.was_cancelled_since(cancel_generation)
                                    && !crate::tts::is_speaking(&ah)
                                    && !keep_overlay
                                    && !crate::overlay::notice_showing()
                                {
                                    shortcut::unregister_cancel_shortcut(&ah);
                                    utils::hide_recording_overlay(&ah);
                                    set_tray_state(&ah, TrayIconState::Idle);
                                }
                            } else {
                                let ah_clone = ah.clone();
                                let paste_time = Instant::now();
                                let final_text = processed.final_text;
                                let rm_for_paste = Arc::clone(&rm);
                                // Taken before the paste thread exists, and so
                                // before the next session can start.
                                let session = RECORDING_SESSION.load(Ordering::SeqCst);
                                // Off the main thread: paste sleeps between steps, and a
                                // paste into Handy's own windows needs the main thread free.
                                std::thread::Builder::new()
                                    .name("paste".into())
                                    .spawn(move || {
                                        if rm_for_paste.was_cancelled_since(cancel_generation) {
                                            debug!(
                                                "Transcription operation cancelled before paste"
                                            );
                                            utils::hide_recording_overlay(&ah_clone);
                                            set_tray_state(&ah_clone, TrayIconState::Idle);
                                            return;
                                        }

                                        let typed = final_text.clone();
                                        let outcome =
                                            match utils::paste(final_text, ah_clone.clone()) {
                                                Ok(()) => {
                                                    crate::voice_edit::note_pasted(
                                                        &ah_clone, &typed,
                                                    );
                                                    debug!(
                                                        "Text pasted successfully in {:?}",
                                                        paste_time.elapsed()
                                                    );
                                                    crate::setup::first_wins::record(
                                                        &ah_clone,
                                                        crate::setup::first_wins::Win::Dictated,
                                                    );
                                                    TranscriptionOutcome::Typed
                                                }
                                                Err(e) => {
                                                    error!("Failed to paste transcription: {}", e);
                                                    let _ = ah_clone.emit("paste-error", ());
                                                    TranscriptionOutcome::Failed
                                                }
                                            };
                                        // A new session may have started while
                                        // this paste ran; the UI is now its.
                                        if RECORDING_SESSION.load(Ordering::SeqCst) == session {
                                            utils::hide_recording_overlay(&ah_clone);
                                            set_tray_state(&ah_clone, TrayIconState::Idle);
                                            // Kusema: it began close to "Kusema".
                                            crate::kusema_key::hint_after_typed(&ah_clone);
                                        }
                                        emit_transcription_complete(
                                            &ah_clone,
                                            outcome,
                                            sample_count,
                                            stop_time,
                                        );
                                    })
                                    .map(|_| ())
                                    .unwrap_or_else(|e| {
                                        error!("Failed to start the paste thread: {:?}", e);
                                        utils::hide_recording_overlay(&ah);
                                        set_tray_state(&ah, TrayIconState::Idle);
                                        emit_transcription_complete(
                                            &ah,
                                            TranscriptionOutcome::Failed,
                                            sample_count,
                                            stop_time,
                                        );
                                    });
                            }
                        }
                        Err(err) => {
                            if rm.was_cancelled_since(cancel_generation) {
                                debug!(
                                    "Transcription operation cancelled after transcription error"
                                );
                                utils::hide_recording_overlay(&ah);
                                set_tray_state(&ah, TrayIconState::Idle);
                                return;
                            }

                            error!("Transcription failed: {}", err);
                            // Surface the failure to the UI (toast). The full
                            // message is also in handy.log via the line above.
                            let _ = ah.emit("transcription-error", err.to_string());
                            // Save entry with empty text so user can retry
                            if wav_saved {
                                if let Err(save_err) = hm.save_entry(
                                    file_name,
                                    String::new(),
                                    post_process,
                                    None,
                                    None,
                                    None,
                                ) {
                                    error!("Failed to save failed history entry: {}", save_err);
                                }
                            }
                            utils::hide_recording_overlay(&ah);
                            set_tray_state(&ah, TrayIconState::Idle);
                            emit_transcription_complete(
                                &ah,
                                TranscriptionOutcome::Failed,
                                sample_count,
                                stop_time,
                            );
                        }
                    }
                }
            } else {
                debug!("No samples retrieved from recording stop");
                // Tear down any streaming worker so its channel doesn't leak.
                tm.cancel_stream();
                utils::hide_recording_overlay(&ah);
                set_tray_state(&ah, TrayIconState::Idle);
                if !rm.was_cancelled_since(cancel_generation) {
                    emit_transcription_complete(&ah, TranscriptionOutcome::Empty, 0, stop_time);
                }
            }
        });

        debug!(
            "TranscribeAction::stop completed in {:?}",
            stop_time.elapsed()
        );
    }
}

// Cancel Action
struct CancelAction;

impl ShortcutAction for CancelAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        // Kusema: with a confirmation card open, Escape answers just that.
        if crate::screen::card::cancel_open(app) {
            return;
        }
        // Kusema type-to-ask: with the Ask box in front, Escape closes it.
        if crate::ask_box::cancel_open(app) {
            return;
        }
        utils::cancel_current_operation(app);
    }

    fn stop(&self, _app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        // Nothing to do on stop for cancel
    }
}

// Test Action
struct TestAction;

impl ShortcutAction for TestAction {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Started - {} (App: {})", // Changed "Pressed" to "Started" for consistency
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Stopped - {} (App: {})", // Changed "Released" to "Stopped" for consistency
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }
}

// Static Action Map
pub static ACTION_MAP: Lazy<HashMap<String, Arc<dyn ShortcutAction>>> = Lazy::new(|| {
    let mut map = HashMap::new();
    map.insert(
        "transcribe".to_string(),
        Arc::new(TranscribeAction {
            post_process: false,
            assistant: None,
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "transcribe_with_post_process".to_string(),
        Arc::new(TranscribeAction {
            post_process: true,
            assistant: None,
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "assistant".to_string(),
        Arc::new(TranscribeAction {
            post_process: false,
            assistant: Some(AskMode::Plain),
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "assistant_screen".to_string(),
        Arc::new(TranscribeAction {
            post_process: false,
            assistant: Some(AskMode::Screen),
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::voice_edit::BINDING.to_string(),
        Arc::new(TranscribeAction {
            post_process: false,
            assistant: Some(AskMode::Edit),
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::dictation::BINDING.to_string(),
        Arc::new(crate::dictation::DictateContinuousAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::network::TOGGLE_BINDING.to_string(),
        Arc::new(crate::network::TogglePrivilegedAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        crate::ask_box::BINDING.to_string(),
        Arc::new(crate::ask_box::AskBoxAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "cancel".to_string(),
        Arc::new(CancelAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "test".to_string(),
        Arc::new(TestAction) as Arc<dyn ShortcutAction>,
    );
    map
});

#[cfg(test)]
mod tests {
    #[test]
    fn cleanup_is_on_by_default_only_when_quick() {
        // Measured: the 4B on a GTX 1650 1.4–1.8 s; on the processor 7–8 s.
        assert!(super::cleanup_default_for(1_805));
        assert!(super::cleanup_default_for(3_000));
        assert!(!super::cleanup_default_for(3_001));
        assert!(!super::cleanup_default_for(7_500));
    }

    #[test]
    fn cleanup_uses_the_default_prompt_until_one_is_picked() {
        let mut s = crate::settings::get_default_settings();
        s.post_process_selected_prompt_id = None;
        let first = s.post_process_prompts[0].id.clone();
        assert_eq!(super::selected_prompt(&s).map(|p| &p.id), Some(&first));
        s.post_process_selected_prompt_id = Some("gone".into());
        assert!(super::selected_prompt(&s).is_none());
    }

    #[test]
    fn instructions_come_before_the_transcript() {
        let prompt = "<transcript>\n${output}\n</transcript>\n\nThe above is dictated text. Clean it.\nReturn only the cleaned text.";
        let built = super::instructions_first(prompt, "um hello there");
        assert_eq!(
            built,
            "The text in the <transcript> tags at the end is dictated text. Clean it.\nReturn only the cleaned text.\n\n<transcript>\num hello there\n</transcript>"
        );
        // The same instructions lead every request.
        let other = super::instructions_first(prompt, "second dictation");
        assert_eq!(
            built.split("<transcript>").next(),
            other.split("<transcript>").next()
        );
        // A prompt of the user's own is left as written.
        assert_eq!(super::instructions_first("Fix: ${output}", "x"), "Fix: x");
        let defaults = crate::settings::get_default_settings();
        let built = super::instructions_first(&defaults.post_process_prompts[0].prompt, "text");
        assert!(
            built.ends_with("<transcript>\ntext\n</transcript>"),
            "{built}"
        );
        assert!(!built.contains("The above is"));
    }

    use super::{
        complete_unless_cancelled, is_blank_transcription, should_use_streaming_overlay,
        strip_think_block,
    };
    use crate::settings::OverlayStyle;
    use std::future;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn blank_transcription_is_detected() {
        assert!(is_blank_transcription(""));
        assert!(is_blank_transcription("   "));
        assert!(is_blank_transcription("\t\n  \r\n"));
    }

    #[test]
    fn non_blank_transcription_is_kept() {
        assert!(!is_blank_transcription("hello"));
        assert!(!is_blank_transcription("  hello  "));
    }

    #[test]
    fn completed_operation_returns_its_output() {
        let result = tauri::async_runtime::block_on(complete_unless_cancelled(
            future::ready("done"),
            || false,
        ));

        assert_eq!(result, Some("done"));
    }

    #[test]
    fn pending_operation_stops_after_cancellation() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_for_thread = Arc::clone(&cancelled);
        let cancel_thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            cancelled_for_thread.store(true, Ordering::Release);
        });

        let result = tauri::async_runtime::block_on(complete_unless_cancelled(
            future::pending::<()>(),
            || cancelled.load(Ordering::Acquire),
        ));

        cancel_thread.join().unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn leading_think_block_is_stripped() {
        assert_eq!(
            strip_think_block("<think>pondering...</think>Cleaned text."),
            "Cleaned text."
        );
        assert_eq!(
            strip_think_block("  \n<think>multi\nline</think>\n  Cleaned text."),
            "Cleaned text."
        );
    }

    #[test]
    fn content_without_think_block_is_unchanged() {
        assert_eq!(strip_think_block("Cleaned text."), "Cleaned text.");
        assert_eq!(
            strip_think_block("Mentions <think> mid-sentence."),
            "Mentions <think> mid-sentence."
        );
        // Unclosed block: leave untouched rather than guess
        assert_eq!(
            strip_think_block("<think>never closed"),
            "<think>never closed"
        );
    }

    #[test]
    fn live_overlay_uses_streaming_states_only_for_streaming_models() {
        assert!(should_use_streaming_overlay(OverlayStyle::Live, true));
        assert!(!should_use_streaming_overlay(OverlayStyle::Live, false));
        assert!(!should_use_streaming_overlay(OverlayStyle::Minimal, true));
        assert!(!should_use_streaming_overlay(OverlayStyle::None, true));
    }
}
