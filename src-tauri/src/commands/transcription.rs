use crate::language_detection::LanguageStatus;
use crate::managers::model::ModelManager;
use crate::managers::transcription::TranscriptionManager;
use crate::settings::{get_settings, write_settings, ModelUnloadTimeout};
use serde::Serialize;
use specta::Type;
use std::sync::Arc;
use tauri::{AppHandle, State};

#[derive(Serialize, Type)]
pub struct ModelLoadStatus {
    is_loaded: bool,
    current_model: Option<String>,
}

#[tauri::command]
#[specta::specta]
pub fn set_model_unload_timeout(app: AppHandle, timeout: ModelUnloadTimeout) {
    let mut settings = get_settings(&app);
    settings.model_unload_timeout = timeout;
    write_settings(&app, settings);
}

/// The language transcription on `model_id` will use, for the picker.
#[tauri::command]
#[specta::specta]
pub fn get_language_status(
    app: AppHandle,
    model_manager: State<Arc<ModelManager>>,
    model_id: String,
) -> LanguageStatus {
    let settings = get_settings(&app);
    crate::language_detection::status_for(
        &settings,
        model_manager.get_model_info(&model_id).as_ref(),
        model_manager.language_detector_path().is_some(),
    )
}

#[tauri::command]
#[specta::specta]
pub fn get_model_load_status(
    transcription_manager: State<Arc<TranscriptionManager>>,
) -> Result<ModelLoadStatus, String> {
    Ok(ModelLoadStatus {
        is_loaded: transcription_manager.is_model_loaded(),
        current_model: transcription_manager.get_current_model(),
    })
}

#[tauri::command]
#[specta::specta]
pub fn unload_model_manually(
    transcription_manager: State<Arc<TranscriptionManager>>,
) -> Result<(), String> {
    transcription_manager.ensure_model_unlocked()?;
    transcription_manager.request_unload();
    Ok(())
}

/// What `debug_dictate_wav` did, with timings in ms.
#[derive(Serialize, Type)]
pub struct DebugDictation {
    pub model: Option<String>,
    pub text: String,
    pub cleaned: Option<String>,
    pub load_ms: u64,
    pub transcribe_ms: u64,
    pub cleanup_ms: Option<u64>,
}

/// Isolated debug runs only (`scripts/dev_isolated.py`): dictation of a
/// 16 kHz mono WAV through the real pipeline (speech model, then AI cleanup
/// when asked), for end-to-end checks without a microphone. Opens no
/// recorder, pastes nothing and touches no clipboard: it returns the text.
#[tauri::command]
#[specta::specta]
pub async fn debug_dictate_wav(
    app: AppHandle,
    path: String,
    cleanup: bool,
) -> Result<DebugDictation, String> {
    if !crate::portable::is_debug_isolated() {
        return Err("Only available in an isolated debug run.".into());
    }
    #[cfg(debug_assertions)]
    return dictate_wav(app, path, cleanup).await;
    #[cfg(not(debug_assertions))]
    {
        let _ = (app, path, cleanup);
        Err("Only available in an isolated debug run.".into())
    }
}

#[cfg(debug_assertions)]
async fn dictate_wav(
    app: AppHandle,
    path: String,
    cleanup: bool,
) -> Result<DebugDictation, String> {
    use std::time::{Duration, Instant};
    use tauri::Manager;
    let tm = app
        .try_state::<Arc<TranscriptionManager>>()
        .ok_or("The speech engine isn't ready")?
        .inner()
        .clone();
    let audio = crate::meetings::source::read_wav_16k_mono(std::path::Path::new(&path))
        .map_err(|e| e.to_string())?;
    let (text, load_ms, transcribe_ms) = tauri::async_runtime::spawn_blocking(move || {
        let started = Instant::now();
        if !tm.is_model_loaded() {
            tm.initiate_model_load();
            while !tm.is_model_loaded() {
                if started.elapsed() > Duration::from_secs(300) {
                    return Err("The speech model didn't load in 5 minutes".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let load_ms = started.elapsed().as_millis() as u64;
        let started = Instant::now();
        let text = tm.transcribe(audio).map_err(|e| e.to_string())?;
        Ok((text, load_ms, started.elapsed().as_millis() as u64))
    })
    .await
    .map_err(|e| e.to_string())??;
    let (cleaned, cleanup_ms) = if cleanup {
        let started = Instant::now();
        let out = crate::actions::process_transcription_output(&app, &text, true).await;
        (
            out.post_processed_text,
            Some(started.elapsed().as_millis() as u64),
        )
    } else {
        (None, None)
    };
    Ok(DebugDictation {
        model: tm_model(&app),
        text,
        cleaned,
        load_ms,
        transcribe_ms,
        cleanup_ms,
    })
}

#[cfg(debug_assertions)]
fn tm_model(app: &AppHandle) -> Option<String> {
    use tauri::Manager;
    app.try_state::<Arc<TranscriptionManager>>()
        .and_then(|tm| tm.get_current_model())
}
