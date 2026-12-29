//! Kusema smart setup: the role, the hardware check, and what setup
//! recommends from them. The recommendation is a pure function of what was
//! read (tested for every tier without the computer to match); the commands
//! around it read the hardware and apply what the user accepted.
//!
//! See docs/smart-setup-design.md.

use crate::hardware::{self, HardwareInfo, Tier};
use crate::local_ai::catalog::{self as ai_catalog, NotesMode};
use crate::local_ai::memory::{self, Fit};
use crate::settings::{self, AppSettings};
use crate::web::admin::AdminPolicy;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Law,
    Healthcare,
    Student,
    General,
}

impl Role {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "law" => Self::Law,
            "healthcare" => Self::Healthcare,
            "student" => Self::Student,
            "general" => Self::General,
            _ => return None,
        })
    }

    /// Law and Healthcare may want Privileged mode.
    fn is_professional(self) -> bool {
        matches!(self, Self::Law | Self::Healthcare)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum SettingsMode {
    Simple,
    Advanced,
}

/// Decides the Settings view once: Advanced for everyone who already used
/// Kusema (nothing they use disappears), Simple for new users, or what the
/// administrator's SettingsMode says for new users.
pub fn migrate(settings: &mut AppSettings) -> bool {
    if settings.settings_mode.is_some() {
        return false;
    }
    settings.settings_mode = Some(if settings.onboarding_completed {
        SettingsMode::Advanced
    } else {
        match crate::web::admin::policy().settings_mode.as_deref() {
            Some("advanced") => SettingsMode::Advanced,
            _ => SettingsMode::Simple,
        }
    });
    true
}

/// What a role changes. Cleanup style and everything else stay as they are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct RoleDefaults {
    pub legal_vocabulary: bool,
    pub medical_vocabulary: bool,
    pub meeting_template: String,
    pub tutor: bool,
}

pub fn role_defaults(role: Role) -> RoleDefaults {
    let (legal, medical, template, tutor) = match role {
        Role::Law => (true, false, "client_intake", false),
        Role::Healthcare => (false, true, "soap", false),
        Role::Student => (false, false, "lecture", true),
        Role::General => (false, false, "general", false),
    };
    RoleDefaults {
        legal_vocabulary: legal,
        medical_vocabulary: medical,
        meeting_template: template.to_string(),
        tutor,
    }
}

/* ───────────────────────── speech model ───────────────────────── */

pub const PARAKEET_ENGLISH: &str = "parakeet-unified-en-0.6b";
pub const PARAKEET_EUROPEAN: &str = "parakeet-tdt-0.6b-v3";
pub const CANARY: &str = "canary-180m-flash";
/// Parakeet must run at least this many times faster than real time on a
/// Basic computer, or Canary (faster, less accurate) is used instead.
pub const PARAKEET_MIN_SPEED: f32 = 3.0;
const CANARY_LANGUAGES: [&str; 4] = ["en", "de", "es", "fr"];
const EUROPEAN_LANGUAGES: [&str; 25] = [
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt",
    "pl", "pt", "ro", "ru", "sk", "sl", "es", "sv", "uk",
];

/// Parakeet for the language, if there is one: None for languages outside
/// both Parakeets (setup's per-language choice stands).
pub fn parakeet_for(language: &str) -> Option<&'static str> {
    let language = language.trim().to_ascii_lowercase();
    if language == "en" {
        Some(PARAKEET_ENGLISH)
    } else if EUROPEAN_LANGUAGES.contains(&language.as_str()) {
        Some(PARAKEET_EUROPEAN)
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct SpeechChoice {
    /// None: setup's own choice for the language stands.
    pub model: Option<String>,
    /// Basic computer, a language Canary covers, Parakeet not yet timed:
    /// time it once it's downloaded, then decide.
    pub speed_check_needed: bool,
    /// Chosen by the administrator's SpeechModel policy.
    pub by_policy: bool,
}

/// The speech model. `parakeet_speed`: times faster than real time, from
/// the speed check (Basic computers only).
pub fn speech_choice(
    tier: Tier,
    language: &str,
    parakeet_speed: Option<f32>,
    policy: &AdminPolicy,
) -> SpeechChoice {
    if let Some(model) = &policy.speech_model {
        return SpeechChoice {
            model: Some(model.clone()),
            speed_check_needed: false,
            by_policy: true,
        };
    }
    let parakeet = parakeet_for(language);
    let canary_ok = CANARY_LANGUAGES.contains(&language.trim().to_ascii_lowercase().as_str());
    if tier == Tier::Basic && canary_ok {
        return match parakeet_speed {
            Some(speed) if speed >= PARAKEET_MIN_SPEED => SpeechChoice {
                model: parakeet.map(str::to_string),
                speed_check_needed: false,
                by_policy: false,
            },
            Some(_) => SpeechChoice {
                model: Some(CANARY.to_string()),
                speed_check_needed: false,
                by_policy: false,
            },
            None => SpeechChoice {
                model: parakeet.map(str::to_string),
                speed_check_needed: true,
                by_policy: false,
            },
        };
    }
    SpeechChoice {
        model: parakeet.map(str::to_string),
        speed_check_needed: false,
        by_policy: false,
    }
}

/* ───────────────────────── recommendation ───────────────────────── */

/// Why setup doesn't suggest a built-in local AI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum NoLocalAi {
    /// Under 12 GB of memory, few threads or no AVX2: cloud AI works best.
    BasicComputer,
    /// The smallest model doesn't fit the memory free right now.
    NotEnoughMemory { need_gb: u64, free_gb: u64 },
    /// Not enough disk space with 2 GB to spare.
    NotEnoughDisk,
    /// The administrator turned it off, or chose a model that doesn't fit.
    Policy,
    /// No pinned runtime for this platform yet.
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct LocalAiOffer {
    pub model: Option<String>,
    /// Download size, the runtime included if it isn't there yet.
    pub size_mb: u64,
    pub downloaded: bool,
    pub notes: Option<NotesMode>,
    pub none_reason: Option<NoLocalAi>,
    /// Every built-in model that would load right now, for Customize.
    pub fitting: Vec<String>,
    /// Chosen by the LocalAIModel policy.
    pub by_policy: bool,
    /// AI cleanup of dictation on by default: only where the model runs on
    /// a graphics card, fast enough not to hold up each dictation.
    pub cleanup_on: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AccuracyOffer {
    pub shown: bool,
    pub ticked: bool,
    pub size_mb: u64,
    pub downloaded: bool,
    pub by_policy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum PrivilegedOff {
    /// No local AI: Privileged mode would leave no AI at all.
    NoLocalAi,
    /// The local AI is below a 30B-class model: it quotes key lines
    /// instead of writing notes.
    SmallModel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct PrivilegedOffer {
    /// Shown at all (Law and Healthcare).
    pub shown: bool,
    pub on: bool,
    pub off_reason: Option<PrivilegedOff>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct Recommendation {
    pub tier: Tier,
    pub role: Role,
    pub speech: SpeechChoice,
    /// Download size of the speech model, if it isn't there yet.
    pub speech_size_mb: u64,
    pub accuracy: AccuracyOffer,
    pub local_ai: LocalAiOffer,
    pub privileged: PrivilegedOffer,
    pub defaults: RoleDefaults,
    pub total_download_mb: u64,
    /// "local_ai", "accuracy": left out for disk space, in that order.
    pub dropped_for_disk: Vec<String>,
    /// A laptop on battery: long notes run best plugged in.
    pub battery_note: bool,
}

/// What's already on this computer, and sizes, for the recommendation.
#[derive(Clone, Debug, Default)]
pub struct OnDisk {
    pub speech_size_mb: u64,
    pub speech_downloaded: bool,
    pub accuracy_size_mb: u64,
    pub accuracy_downloaded: bool,
    pub runtime_ready: bool,
    pub runtime_size_mb: u64,
    pub local_ai_downloaded: Vec<String>,
    pub local_ai_supported: bool,
}

/// The built-in model to suggest, or why none.
fn local_ai_pick(
    info: &HardwareInfo,
    tier: Tier,
    policy: &AdminPolicy,
    on_disk: &OnDisk,
) -> (
    Option<&'static ai_catalog::BuiltInModel>,
    Option<NoLocalAi>,
    bool,
) {
    let free = hardware::FreeMemory {
        ram_free_mb: info.ram_free_mb,
        commit_free_mb: info.commit_free_mb,
    };
    if !on_disk.local_ai_supported {
        return (None, Some(NoLocalAi::Unsupported), false);
    }
    match policy.local_ai_model.as_deref() {
        Some("none") => return (None, Some(NoLocalAi::Policy), true),
        Some(id) => {
            return match ai_catalog::model(id) {
                Some(m)
                    if matches!(
                        memory::choose_context(m, memory::MIN_CONTEXT, free),
                        Fit::Fits { .. }
                    ) =>
                {
                    (Some(m), None, true)
                }
                _ => (None, Some(NoLocalAi::Policy), true),
            }
        }
        None => {}
    }
    if tier == Tier::Basic {
        return (None, Some(NoLocalAi::BasicComputer), false);
    }
    let fits_at = |id: &str, ctx: u32| {
        ai_catalog::model(id)
            .filter(|m| matches!(memory::choose_context(m, ctx, free), Fit::Fits { context } if context >= ctx))
    };
    // 32 GB or more: the full-notes model, if it fits right now at 16k.
    if info.ram_total_mb >= 31 * 1024 {
        if let Some(m) = fits_at(ai_catalog::QWEN_35B, 16_384) {
            return (Some(m), None, false);
        }
    }
    if let Some(m) = fits_at(ai_catalog::QWEN_4B, memory::MIN_CONTEXT) {
        return (Some(m), None, false);
    }
    let small = ai_catalog::model(ai_catalog::QWEN_4B).expect("the 4B is in the catalog");
    let reason = match memory::choose_context(small, memory::MIN_CONTEXT, free) {
        Fit::TooBig { need_mb, free_mb } => NoLocalAi::NotEnoughMemory {
            need_gb: memory::gb_up(need_mb),
            free_gb: memory::gb_down(free_mb),
        },
        Fit::Fits { .. } => NoLocalAi::BasicComputer,
    };
    (None, Some(reason), false)
}

/// Space kept free on the models drive.
const DISK_SPARE_MB: u64 = 2 * 1024;

pub fn recommend(
    info: &HardwareInfo,
    role: Role,
    language: &str,
    parakeet_speed: Option<f32>,
    policy: &AdminPolicy,
    on_disk: &OnDisk,
) -> Recommendation {
    let tier = hardware::tier_for(info);
    let speech = speech_choice(tier, language, parakeet_speed, policy);
    let speech_size_mb = if on_disk.speech_downloaded {
        0
    } else {
        on_disk.speech_size_mb
    };

    let mut accuracy = AccuracyOffer {
        shown: tier != Tier::Basic,
        ticked: matches!(tier, Tier::Gpu | Tier::Strong),
        size_mb: on_disk.accuracy_size_mb,
        downloaded: on_disk.accuracy_downloaded,
        by_policy: false,
    };
    if let Some(on) = policy.meetings_accuracy_pass {
        accuracy = AccuracyOffer {
            shown: true,
            ticked: on,
            by_policy: true,
            ..accuracy
        };
    }

    let (model, none_reason, by_policy) = local_ai_pick(info, tier, policy, on_disk);
    let free = hardware::FreeMemory {
        ram_free_mb: info.ram_free_mb,
        commit_free_mb: info.commit_free_mb,
    };
    let fitting = ai_catalog::MODELS
        .iter()
        .filter(|m| {
            matches!(
                memory::choose_context(m, memory::MIN_CONTEXT, free),
                Fit::Fits { .. }
            )
        })
        .filter(|m| {
            policy
                .local_ai_model
                .as_deref()
                .is_none_or(|only| only == m.id)
        })
        .map(|m| m.id.to_string())
        .collect();
    let mut local_ai = match model {
        Some(m) => {
            let downloaded = on_disk.local_ai_downloaded.iter().any(|id| id == m.id);
            let runtime = if on_disk.runtime_ready {
                0
            } else {
                on_disk.runtime_size_mb
            };
            LocalAiOffer {
                model: Some(m.id.to_string()),
                size_mb: if downloaded { 0 } else { m.size_mb() } + runtime,
                downloaded,
                notes: Some(m.notes),
                none_reason: None,
                fitting,
                by_policy,
                cleanup_on: tier == Tier::Gpu,
            }
        }
        None => LocalAiOffer {
            model: None,
            size_mb: 0,
            downloaded: false,
            notes: None,
            none_reason,
            fitting,
            by_policy,
            cleanup_on: false,
        },
    };

    // Disk: drop the local AI model first, then the accuracy model.
    let mut dropped_for_disk = Vec::new();
    let accuracy_mb = |a: &AccuracyOffer| {
        if a.ticked && !a.downloaded {
            a.size_mb
        } else {
            0
        }
    };
    let total = |l: &LocalAiOffer, a: &AccuracyOffer| speech_size_mb + l.size_mb + accuracy_mb(a);
    if total(&local_ai, &accuracy) + DISK_SPARE_MB > info.disk_free_mb && local_ai.size_mb > 0 {
        local_ai = LocalAiOffer {
            model: None,
            size_mb: 0,
            downloaded: false,
            notes: None,
            none_reason: Some(NoLocalAi::NotEnoughDisk),
            cleanup_on: false,
            ..local_ai
        };
        dropped_for_disk.push("local_ai".to_string());
    }
    if total(&local_ai, &accuracy) + DISK_SPARE_MB > info.disk_free_mb && accuracy_mb(&accuracy) > 0
    {
        accuracy.ticked = false;
        dropped_for_disk.push("accuracy".to_string());
    }

    let privileged = if !role.is_professional() {
        PrivilegedOffer {
            shown: false,
            on: false,
            off_reason: None,
        }
    } else {
        match local_ai.notes {
            Some(NotesMode::Full) => PrivilegedOffer {
                shown: true,
                on: true,
                off_reason: None,
            },
            Some(NotesMode::Extract) => PrivilegedOffer {
                shown: true,
                on: false,
                off_reason: Some(PrivilegedOff::SmallModel),
            },
            None => PrivilegedOffer {
                shown: true,
                on: false,
                off_reason: Some(PrivilegedOff::NoLocalAi),
            },
        }
    };

    Recommendation {
        tier,
        role,
        speech,
        speech_size_mb,
        total_download_mb: total(&local_ai, &accuracy),
        accuracy,
        local_ai,
        privileged,
        defaults: role_defaults(role),
        dropped_for_disk,
        battery_note: info.battery && info.on_battery,
    }
}

/* ───────────────────────── commands ───────────────────────── */

#[derive(Clone, Debug, Serialize, Type)]
pub struct HardwareCheck {
    pub info: HardwareInfo,
    pub tier: Tier,
}

fn read_hardware(app: &AppHandle) -> HardwareInfo {
    let models_dir = crate::portable::app_data_dir(app)
        .map(|d| d.join("models"))
        .unwrap_or_default();
    let mut info = hardware::probe().read(&models_dir);
    if !info.simulated {
        let vulkan = app
            .try_state::<Arc<crate::managers::transcription::TranscriptionManager>>()
            .map(|tm| tm.gpu_memory_mb())
            .unwrap_or_default();
        info.gpu_usable = hardware::vulkan_agrees(info.gpu_dedicated_mb, &vulkan);
    }
    info
}

/// Setup's "Checking your computer": nothing leaves the computer.
#[tauri::command]
#[specta::specta]
pub async fn check_hardware(app: AppHandle) -> HardwareCheck {
    let info = tauri::async_runtime::spawn_blocking(move || read_hardware(&app))
        .await
        .unwrap_or_else(|_| hardware::probe().read(std::path::Path::new(".")));
    HardwareCheck {
        tier: hardware::tier_for(&info),
        info,
    }
}

/// A speech model's entry from a catalog id ("parakeet-unified-en-0.6b",
/// what setup, the SpeechModel policy and the onboarding list use) or a full
/// model id ("handy-computer/parakeet-unified-en-0.6b-gguf/…gguf", what
/// `selected_model` holds). Catalog ids are the repo name without `-gguf`.
pub(crate) fn speech_model_info(
    models: &crate::managers::model::ModelManager,
    id: &str,
) -> Option<crate::managers::model::ModelInfo> {
    let id = id.trim();
    models.get_model_info(id).or_else(|| {
        let repo_name = format!("{id}-gguf");
        let mut matches: Vec<_> = models
            .get_available_models()
            .into_iter()
            .filter(|m| !m.is_custom)
            .filter(|m| match &m.source {
                crate::managers::model::ModelSource::HuggingFace { repo_id, .. } => {
                    repo_id.rsplit('/').next() == Some(repo_name.as_str())
                }
                _ => false,
            })
            .collect();
        // One catalog entry per repo (its default file); if there were more,
        // one already downloaded saves a download.
        matches.sort_by_key(|m| !m.is_downloaded);
        matches.into_iter().next()
    })
}

fn on_disk(app: &AppHandle, speech_model: Option<&str>) -> OnDisk {
    let models = app.try_state::<Arc<crate::managers::model::ModelManager>>();
    let info = |id: &str| models.as_ref().and_then(|m| m.get_model_info(id));
    let speech = speech_model.and_then(|id| {
        models
            .as_ref()
            .and_then(|m| speech_model_info(m.inner(), id))
    });
    let accuracy = info(crate::meetings::settings::ACCURACY_MODEL);
    let local = app
        .try_state::<Arc<crate::local_ai::LocalAi>>()
        .map(|l| l.status());
    OnDisk {
        speech_size_mb: speech.as_ref().map_or(0, |m| m.size_mb),
        speech_downloaded: speech.as_ref().is_some_and(|m| m.is_downloaded),
        accuracy_size_mb: accuracy.as_ref().map_or(1_549, |m| m.size_mb),
        accuracy_downloaded: accuracy.as_ref().is_some_and(|m| m.is_downloaded),
        runtime_ready: local.as_ref().is_some_and(|l| l.runtime_ready),
        runtime_size_mb: local.as_ref().map_or(30, |l| l.runtime_size_mb),
        local_ai_downloaded: local
            .as_ref()
            .map(|l| {
                l.models
                    .iter()
                    .filter(|m| m.downloaded)
                    .map(|m| m.id.clone())
                    .collect()
            })
            .unwrap_or_default(),
        local_ai_supported: local.as_ref().is_some_and(|l| l.supported),
    }
}

/// What setup suggests for this role and language on this computer.
#[tauri::command]
#[specta::specta]
pub async fn get_setup_recommendation(
    app: AppHandle,
    role: Role,
    language: String,
    parakeet_speed: Option<f32>,
) -> Recommendation {
    tauri::async_runtime::spawn_blocking(move || {
        let info = read_hardware(&app);
        let policy = crate::web::admin::policy();
        let tier = hardware::tier_for(&info);
        let speech = speech_choice(tier, &language, parakeet_speed, &policy);
        let disk = on_disk(&app, speech.model.as_deref());
        let r = recommend(&info, role, &language, parakeet_speed, &policy, &disk);
        // Tier, role, model ids, sizes and memory figures: no names, paths
        // or anything typed.
        log::info!(
            "Setup recommendation: {}",
            serde_json::to_string(&r).unwrap_or_default()
        );
        r
    })
    .await
    .expect("the recommendation doesn't panic")
}

/// What the user accepted on the Recommendation screen (or ticked on
/// Re-run setup's list of changes). Each part is applied only if present.
#[derive(Clone, Debug, Default, Deserialize, Type)]
pub struct SetupChoices {
    pub role: Option<Role>,
    /// Apply the role's vocabulary and meeting template.
    pub role_defaults: bool,
    /// The meetings accuracy pass on (and its download approved) or off.
    pub accuracy: Option<bool>,
    /// A built-in model to use for AI, or "" for none.
    pub local_ai_model: Option<String>,
    pub privileged: Option<bool>,
    /// AI cleanup of dictation on or off.
    pub ai_cleanup: Option<bool>,
}

pub fn apply_choices(settings: &mut AppSettings, choices: &SetupChoices, policy: &AdminPolicy) {
    if let Some(role) = choices.role {
        settings.setup_role = Some(role);
        if choices.role_defaults {
            let d = role_defaults(role);
            settings.vocabulary_packs.legal = d.legal_vocabulary;
            settings.vocabulary_packs.medical = d.medical_vocabulary;
            settings.meetings.default_template = d.meeting_template;
            settings.assistant_tutor = d.tutor;
        }
    }
    if let Some(on) = choices.accuracy {
        settings.meetings.accuracy_pass = Some(on);
        if on {
            settings.meetings.accuracy_download_approved = true;
        }
    }
    if let Some(model) = &choices.local_ai_model {
        if let Some(m) = ai_catalog::model(model) {
            if crate::local_ai::allowed(m.id) {
                settings
                    .post_process_models
                    .insert(crate::local_ai::PROVIDER_ID.to_string(), m.id.to_string());
                // The administrator's DefaultAIProvider wins over setup.
                if policy.default_ai_provider.is_none() {
                    settings.post_process_provider_id = crate::local_ai::PROVIDER_ID.to_string();
                }
            }
        }
    }
    if let Some(on) = choices.privileged {
        settings.privileged_mode = on;
    }
    if let Some(on) = choices.ai_cleanup {
        settings.post_process_enabled = on;
        // With the built-in AI, this is a guess until its first timing.
        settings.cleanup_auto_pending =
            settings.post_process_provider_id == crate::local_ai::PROVIDER_ID;
    }
}

/// Whether the AI in use is a cloud service (fast enough for AI cleanup
/// of every dictation), not one on this computer or network.
pub fn uses_cloud_ai(settings: &AppSettings) -> bool {
    settings.active_post_process_provider().is_some_and(|p| {
        p.id != crate::local_ai::PROVIDER_ID && !crate::meetings::ai::is_local(p, settings)
    })
}

/// The administrator's DefaultAIProvider and DefaultAIModel, for a new user
/// (a provider HiddenProviders hides is ignored, and logged).
pub fn apply_default_provider(settings: &mut AppSettings, policy: &AdminPolicy) {
    let Some(provider) = &policy.default_ai_provider else {
        return;
    };
    if policy.hides(provider) {
        log::warn!("DefaultAIProvider '{provider}' is hidden by HiddenProviders; ignored");
        return;
    }
    if !settings
        .post_process_providers
        .iter()
        .any(|p| p.id == *provider)
    {
        log::warn!("DefaultAIProvider '{provider}' isn't a known provider; ignored");
        return;
    }
    settings.post_process_provider_id = provider.clone();
    if let Some(model) = &policy.default_ai_model {
        settings
            .post_process_models
            .insert(provider.clone(), model.clone());
    }
}

#[tauri::command]
#[specta::specta]
pub fn apply_setup_choices(app: AppHandle, choices: SetupChoices) -> Result<(), String> {
    let policy = crate::web::admin::policy();
    let mut s = settings::get_settings(&app);
    apply_choices(&mut s, &choices, &policy);
    settings::write_settings(&app, s);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "setup" }),
    );
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn set_settings_mode(app: AppHandle, mode: SettingsMode) -> Result<(), String> {
    if crate::web::admin::policy().settings_mode.as_deref() == Some("simple-locked")
        && mode == SettingsMode::Advanced
    {
        return Err("Your administrator keeps Settings on Simple.".into());
    }
    let mut s = settings::get_settings(&app);
    s.settings_mode = Some(mode);
    settings::write_settings(&app, s);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "settings_mode" }),
    );
    Ok(())
}

/// Basic computers: how many times faster than real time the loaded
/// speech model transcribes 3 s of audio (the second of two runs, so
/// loading doesn't count). Never touches a microphone: the audio is made
/// up here.
#[tauri::command]
#[specta::specta]
pub async fn measure_speech_speed(app: AppHandle) -> Result<f32, String> {
    let tm = app
        .try_state::<Arc<crate::managers::transcription::TranscriptionManager>>()
        .ok_or("The speech engine isn't ready")?
        .inner()
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        let audio = test_tone_speech(3.0);
        // The model may not be loaded yet (just downloaded): load it first,
        // as the first run below waits for a load in progress.
        tm.initiate_model_load();
        let _ = tm.transcribe(audio.clone()).map_err(|e| e.to_string())?;
        let started = std::time::Instant::now();
        tm.transcribe(audio).map_err(|e| e.to_string())?;
        let secs = started.elapsed().as_secs_f32().max(0.001);
        log::info!(
            "Setup: the speech model runs at {:.1}x real time ({} ms for 3 s)",
            3.0 / secs,
            (secs * 1000.0) as u32
        );
        Ok(3.0 / secs)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Speech-like test audio at 16 kHz: voiced syllables (a buzz with
/// formants), four a second, so the model works as hard as on speech.
fn test_tone_speech(seconds: f32) -> Vec<f32> {
    let rate = 16_000.0;
    let n = (seconds * rate) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            let syllable = (t * 4.0).fract();
            let envelope = (syllable * std::f32::consts::PI).sin().powi(2);
            let pitch = 120.0 + 20.0 * (t * 1.3).sin();
            let voice: f32 = [1.0f32, 0.5, 0.35, 0.2]
                .iter()
                .enumerate()
                .map(|(h, a)| a * (2.0 * std::f32::consts::PI * pitch * (h as f32 + 1.0) * t).sin())
                .sum();
            let formant = (2.0 * std::f32::consts::PI * 700.0 * t).sin() * 0.3;
            0.2 * envelope * (voice + formant)
        })
        .collect()
}

/// For SkipSetup: what's applied without screens, and whether the user must
/// still approve the downloads (no ApproveDownloads policy).
#[derive(Clone, Debug, Serialize, Type)]
pub struct SkipSetupStatus {
    pub active: bool,
    pub needs_download_approval: bool,
    pub speech_model: Option<String>,
    pub local_ai_model: Option<String>,
    pub total_download_mb: u64,
}

/// Under SkipSetup on a first run: applies the policies and the hardware
/// recommendation, marks setup done, and starts the downloads when
/// ApproveDownloads allows. Called once by the app at startup.
#[tauri::command]
#[specta::specta]
pub async fn run_skip_setup(app: AppHandle) -> SkipSetupStatus {
    // Once per launch: the window may ask again (React's development double
    // run, a reload), and a second run would apply the settings again and
    // start every download a second time.
    static RAN: tokio::sync::Mutex<Option<SkipSetupStatus>> = tokio::sync::Mutex::const_new(None);
    let mut ran = RAN.lock().await;
    if let Some(status) = ran.as_ref() {
        return status.clone();
    }
    let status = skip_setup_once(app).await;
    *ran = Some(status.clone());
    status
}

async fn skip_setup_once(app: AppHandle) -> SkipSetupStatus {
    let policy = crate::web::admin::policy();
    let inactive = SkipSetupStatus {
        active: false,
        needs_download_approval: false,
        speech_model: None,
        local_ai_model: None,
        total_download_mb: 0,
    };
    let first_run = !settings::get_settings(&app).onboarding_completed;
    if !policy.skip_setup {
        if first_run {
            log::info!("Setup: showing first-run setup");
        }
        return inactive;
    }
    let language = crate::system_languages::suggested_languages(
        crate::system_languages::system_languages()
            .iter()
            .map(String::as_str),
    )
    .into_iter()
    .next()
    .unwrap_or_else(|| "en".into());
    let role = policy
        .setup_role
        .as_deref()
        .and_then(Role::parse)
        .unwrap_or(Role::General);
    let app2 = app.clone();
    let rec = tauri::async_runtime::spawn_blocking(move || {
        let info = read_hardware(&app2);
        let tier = hardware::tier_for(&info);
        // No speed check without screens: Canary where it applies on Basic.
        let speed = (tier == Tier::Basic).then_some(0.0);
        let speech = speech_choice(tier, &language, speed, &policy);
        let disk = on_disk(&app2, speech.model.as_deref());
        recommend(&info, role, &language, speed, &policy, &disk)
    })
    .await
    .expect("the recommendation doesn't panic");
    let policy = crate::web::admin::policy();
    if first_run {
        let mut s = settings::get_settings(&app);
        apply_choices(
            &mut s,
            &SetupChoices {
                role: Some(role),
                role_defaults: true,
                accuracy: Some(rec.accuracy.ticked),
                local_ai_model: rec.local_ai.model.clone(),
                privileged: Some(rec.privileged.on),
                ai_cleanup: Some(rec.local_ai.cleanup_on),
            },
            &policy,
        );
        apply_default_provider(&mut s, &policy);
        if uses_cloud_ai(&s) {
            s.post_process_enabled = true;
            s.cleanup_auto_pending = false;
        }
        // Without ApproveDownloads the accuracy model waits for the user's
        // yes too (given with the others, in approve_setup_downloads),
        // unless the administrator's MeetingsAccuracyPass approved it.
        if !policy.approve_downloads && policy.meetings_accuracy_pass != Some(true) {
            s.meetings.accuracy_download_approved = false;
        }
        if let Some(model) = &rec.speech.model {
            // `selected_model` holds the full model id, not the catalog id.
            let models = app.try_state::<Arc<crate::managers::model::ModelManager>>();
            s.selected_model = models
                .and_then(|m| speech_model_info(m.inner(), model))
                .map_or_else(|| model.clone(), |m| m.id);
        }
        s.onboarding_completed = true;
        settings::write_settings(&app, s);
        log::info!("SkipSetup: applied the policies and the hardware recommendation");
    }
    let status = SkipSetupStatus {
        active: true,
        needs_download_approval: !policy.approve_downloads && rec.total_download_mb > 0,
        speech_model: rec.speech.model.clone(),
        local_ai_model: rec.local_ai.model.clone(),
        total_download_mb: rec.total_download_mb,
    };
    if policy.approve_downloads && rec.total_download_mb > 0 {
        start_downloads(
            &app,
            rec.speech.model.clone(),
            rec.local_ai.model.clone(),
            rec.accuracy.ticked,
        );
    }
    status
}

/// Starts the given downloads in the background, in order: speech model,
/// local AI, accuracy model.
pub fn start_downloads(
    app: &AppHandle,
    speech: Option<String>,
    local_ai: Option<String>,
    accuracy: bool,
) {
    if let Some(id) = &local_ai {
        let mut s = settings::get_settings(app);
        if s.local_ai_download_approved.as_ref() != Some(id) {
            s.local_ai_download_approved = Some(id.clone());
            settings::write_settings(app, s);
        }
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let models = app
            .try_state::<Arc<crate::managers::model::ModelManager>>()
            .map(|m| m.inner().clone());
        if let (Some(models), Some(id)) = (&models, &speech) {
            match speech_model_info(models, id) {
                Some(m) if !m.is_downloaded => {
                    if let Err(e) = models.download_model(&m.id).await {
                        download_failed(&app, &m.id, &m.name, &e.to_string());
                    }
                }
                Some(_) => {}
                None => log::warn!("Setup: speech model {id} isn't offered"),
            }
        }
        // The speech model comes first, so dictation works as soon as
        // possible: the setup screen starts its download itself, just before
        // asking for these, so wait for any speech download in progress.
        if let (Some(models), Some(_)) = (&models, &local_ai) {
            wait_for_speech_downloads(models).await;
        }
        if let (Some(local), Some(id)) = (
            app.try_state::<Arc<crate::local_ai::LocalAi>>(),
            local_ai.as_deref(),
        ) {
            let local = local.inner().clone();
            if let Err(e) = local.download(id).await {
                log::warn!("Setup download of {id} failed: {e}");
            }
        }
        if accuracy {
            let id = crate::meetings::settings::ACCURACY_MODEL;
            if let Some(models) = &models {
                if let Some(m) = models.get_model_info(id).filter(|m| !m.is_downloaded) {
                    if let Err(e) = models.download_model(id).await {
                        download_failed(&app, id, &m.name, &e.to_string());
                    }
                }
            }
        }
    });
}

/// Kusema: at launch, starts again the setup downloads that were approved
/// but hadn't finished when Kusema quit, so the Done screen and Settings
/// never show "waiting" for a download that isn't running.
pub fn resume_setup_downloads(app: &AppHandle) {
    let s = settings::get_settings(app);
    let builtin = crate::local_ai::PROVIDER_ID;
    let local_ai = s.local_ai_download_approved.clone().filter(|id| {
        s.post_process_provider_id == builtin
            && s.post_process_models.get(builtin) == Some(id)
            && app
                .try_state::<Arc<crate::local_ai::LocalAi>>()
                .is_some_and(|l| !l.installed(id))
    });
    let accuracy = s.meetings.accuracy_pass == Some(true)
        && s.meetings.accuracy_download_approved
        && app
            .try_state::<Arc<crate::managers::model::ModelManager>>()
            .and_then(|m| m.get_model_info(crate::meetings::settings::ACCURACY_MODEL))
            .is_some_and(|m| !m.is_downloaded);
    if local_ai.is_none() && !accuracy {
        return;
    }
    log::info!("Setup: starting again the downloads that didn't finish");
    start_downloads(app, None, local_ai, accuracy);
}

/// A background download failed: the window shows it with Retry (the same
/// event as a download started from a model picker), and a notification
/// says so if the window isn't in front.
fn download_failed(app: &AppHandle, id: &str, name: &str, error: &str) {
    log::warn!("Setup download of {id} failed: {error}");
    let _ = app.emit(
        "model-download-failed",
        serde_json::json!({ "model_id": id, "error": error }),
    );
    crate::notify::download_failed(app, name);
}

/// Waits (at most 30 minutes) while a speech model downloads, including
/// one that starts in the next second.
async fn wait_for_speech_downloads(models: &crate::managers::model::ModelManager) {
    let started = std::time::Instant::now();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    while models
        .get_available_models()
        .iter()
        .any(|m| m.is_downloading)
        && started.elapsed() < std::time::Duration::from_secs(30 * 60)
    {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// SkipSetup without ApproveDownloads: the user said yes to the downloads.
#[tauri::command]
#[specta::specta]
pub fn approve_setup_downloads(
    app: AppHandle,
    speech_model: Option<String>,
    local_ai_model: Option<String>,
) {
    let mut s = settings::get_settings(&app);
    let accuracy = s.meetings.accuracy_pass == Some(true);
    if accuracy && !s.meetings.accuracy_download_approved {
        s.meetings.accuracy_download_approved = true;
        settings::write_settings(&app, s);
    }
    start_downloads(&app, speech_model, local_ai_model, accuracy);
}

#[cfg(test)]
#[path = "smart_tests.rs"]
mod tests;
