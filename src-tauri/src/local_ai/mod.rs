//! Kusema's built-in local AI: llama.cpp's `llama-server`, pinned and
//! mirrored, run on demand on 127.0.0.1 with a random key per launch, behind
//! the `kusema_local` provider. AI requests to it go through `llm_client`
//! like any provider's (and so through the network gate and the ledger).
//!
//! - **Memory safeguard** (`memory`): a model loads only if it fits this
//!   computer's free memory with 4 GB to spare, at the largest context that
//!   does (down to 8k); otherwise Kusema refuses with a plain message. A
//!   watchdog stops it if free memory stays under 2 GB for 15 s.
//! - **Context sized to the job:** Qwen models get up to 64k so a whole
//!   meeting fits one pass; the server is restarted larger only when a
//!   request needs it and memory allows.
//! - **Checked before every start:** each unpacked runtime file against its
//!   pinned SHA-256; a file that fails is deleted and fetched again.
//! - **Ends with Kusema:** a Job Object on Windows (`runtime`), and the idle
//!   timeout the speech model uses.

pub mod catalog;
pub mod memory;
pub mod runtime;

use crate::hardware::{self, HardwareProbe};
use crate::managers::model::download::{HttpDownloadEvent, HttpDownloadOutcome};
use crate::managers::model::ModelManager;
use crate::settings::{self, ModelUnloadTimeout, PostProcessApiFormat, PostProcessProvider};
use catalog::{BuiltInModel, NotesMode, Origin};
use hf_hub::api::tokio::CancellationToken;
use memory::Fit;
use runtime::{LaunchSpec, LocalAiRuntime, RunningServer};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

/// The provider id.
pub const PROVIDER_ID: &str = "kusema_local";
/// AI cleanup of a dictation taking this long or less is quick enough to be
/// on by default (a graphics card: about 1.5–2 s for the 4B; the processor:
/// 7–8 s).
pub const FAST_CLEANUP_MS: u32 = 3_000;
/// Its address in the settings: only "on this computer" matters there; the
/// real port is chosen at each launch.
const PLACEHOLDER_URL: &str = "http://127.0.0.1/v1";

pub const STATUS_EVENT: &str = "local-ai-status-changed";
pub const PROGRESS_EVENT: &str = "local-ai-download-progress";
/// A load refused, or a model stopped, for memory: the app shows it translated.
pub const MEMORY_EVENT: &str = "local-ai-memory";

/// The provider, for settings' defaults.
pub fn provider() -> PostProcessProvider {
    PostProcessProvider {
        id: PROVIDER_ID.to_string(),
        label: "Built-in (on this computer)".to_string(),
        base_url: PLACEHOLDER_URL.to_string(),
        allow_base_url_edit: false,
        models_endpoint: None,
        supports_structured_output: false,
        api_format: PostProcessApiFormat::OpenAi,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum MemoryNotice {
    Refused {
        model: String,
        need_gb: u64,
        free_gb: u64,
    },
    Stopped {
        model: String,
    },
}

struct Running {
    model_id: String,
    context: u32,
    port: u16,
    key: String,
    server: Box<dyn RunningServer>,
    last_used: Instant,
}

pub struct LocalAi {
    app: AppHandle,
    dir: PathBuf,
    probe: Box<dyn HardwareProbe>,
    runtime: Box<dyn LocalAiRuntime>,
    running: Mutex<Option<Running>>,
    /// One start at a time.
    starting: tokio::sync::Mutex<()>,
    downloading: Mutex<Option<(String, CancellationToken)>>,
    /// The last download that failed (model id, error), until it's tried
    /// again: shown with Retry instead of "waiting".
    failed: Mutex<Option<(String, String)>>,
    watchdog_started: AtomicBool,
    /// The watchdog stopped the model for memory since the last request
    /// finished: that request's failure is explained with the message.
    stopped_for_memory: AtomicBool,
}

static LOCAL_AI: OnceLock<Arc<LocalAi>> = OnceLock::new();

/// Sets up the built-in local AI (nothing starts until a request needs it).
pub fn init(app: &AppHandle) {
    let dir = match crate::portable::app_data_dir(app) {
        Ok(dir) => dir.join("local-ai"),
        Err(e) => {
            log::warn!("Built-in local AI unavailable: no data folder ({e})");
            return;
        }
    };
    let local_ai = Arc::new(LocalAi {
        app: app.clone(),
        dir,
        probe: hardware::probe(),
        runtime: runtime::platform(),
        running: Mutex::new(None),
        starting: tokio::sync::Mutex::new(()),
        downloading: Mutex::new(None),
        failed: Mutex::new(None),
        watchdog_started: AtomicBool::new(false),
        stopped_for_memory: AtomicBool::new(false),
    });
    remove_partials_of_old_files(&local_ai.dir);
    app.manage(Arc::clone(&local_ai));
    let _ = LOCAL_AI.set(local_ai);
}

fn get() -> Result<&'static Arc<LocalAi>, String> {
    LOCAL_AI
        .get()
        .ok_or_else(|| "The built-in local AI isn't ready yet.".to_string())
}

/// Leftovers from an older pinned build or model: anything in the folder
/// Kusema doesn't list any more is removed (never the user's own files,
/// which never live here).
fn remove_partials_of_old_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir.join("models")) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let known = catalog::MODELS
            .iter()
            .any(|m| name == m.file || name == format!("{}.partial", m.file));
        if !known {
            log::info!("Built-in local AI: removing an old file, {name}");
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn runtime_dir(dir: &Path) -> PathBuf {
    dir.join(format!("runtime-{}", catalog::LLAMA_BUILD))
}

fn model_path(dir: &Path, model: &BuiltInModel) -> PathBuf {
    dir.join("models").join(model.file)
}

fn model_downloaded(dir: &Path, model: &BuiltInModel) -> bool {
    model_path(dir, model)
        .metadata()
        .is_ok_and(|m| m.len() == model.size)
}

fn sha256_file(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).ok()?;
    Some(format!("{:x}", hasher.finalize()))
}

/// Every runtime file present with its pinned hash. A file that fails is
/// deleted, so the next download replaces it; it never runs.
fn runtime_verified(dir: &Path) -> bool {
    let rt = runtime_dir(dir);
    let mut ok = true;
    for (name, sha) in catalog::RUNTIME_FILES {
        let path = rt.join(name);
        match sha256_file(&path) {
            Some(actual) if actual == *sha => {}
            Some(_) => {
                log::warn!("Built-in local AI: {name} doesn't match its pinned hash; removing it");
                let _ = fs::remove_file(&path);
                ok = false;
            }
            None => ok = false,
        }
    }
    ok
}

fn runtime_present(dir: &Path) -> bool {
    let rt = runtime_dir(dir);
    catalog::RUNTIME_FILES
        .iter()
        .all(|(name, _)| rt.join(name).is_file())
}

fn free_port() -> Result<u16, String> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("No free port for the AI: {e}"))
}

fn random_key() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| format!("No randomness for the AI's key: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn idle_limit(timeout: ModelUnloadTimeout) -> Option<Duration> {
    match timeout {
        ModelUnloadTimeout::Never => None,
        ModelUnloadTimeout::Immediately => Some(Duration::from_secs(30)),
        ModelUnloadTimeout::Sec15 => Some(Duration::from_secs(15)),
        ModelUnloadTimeout::Min2 => Some(Duration::from_secs(120)),
        ModelUnloadTimeout::Min5 => Some(Duration::from_secs(300)),
        ModelUnloadTimeout::Min10 => Some(Duration::from_secs(600)),
        ModelUnloadTimeout::Min15 => Some(Duration::from_secs(900)),
        ModelUnloadTimeout::Hour1 => Some(Duration::from_secs(3600)),
    }
}

/// The model the administrator allows, if they set one: `Ok(None)` when
/// any is allowed, `Err` when built-in local AI is turned off.
fn policy_model() -> Result<Option<String>, String> {
    match crate::web::admin::policy().local_ai_model.as_deref() {
        None => Ok(None),
        Some("none") => Err("Your administrator has turned off the built-in local AI.".into()),
        Some(id) => Ok(Some(id.to_string())),
    }
}

/// May this model be used here (policy)?
pub fn allowed(model_id: &str) -> bool {
    match policy_model() {
        Ok(None) => true,
        Ok(Some(only)) => only == model_id,
        Err(_) => false,
    }
}

/// Tokens a request will need: its text, generously, plus room for the answer.
pub fn tokens_for_chars(chars: usize) -> u32 {
    (chars / 3 + 2_048).min(u32::MAX as usize) as u32
}

impl LocalAi {
    fn emit_status(&self) {
        let _ = self.app.emit(STATUS_EVENT, self.status());
    }

    fn notice(&self, notice: MemoryNotice) {
        let _ = self.app.emit(MEMORY_EVENT, notice);
    }

    /// Stops the server, if one is running.
    pub fn stop(&self, why: &str) {
        let stopped = self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(mut running) = stopped {
            running.server.stop();
            log::info!("Built-in local AI: stopped {} ({why})", running.model_id);
            self.emit_status();
        }
    }

    /// The server for `model_id`, able to take `wanted` tokens: the running
    /// one if it can, else a fresh start at a context that fits memory.
    /// Returns (base URL, key).
    pub async fn prepare(&self, model_id: &str, wanted: u32) -> Result<(String, String), String> {
        let model = catalog::model(model_id).ok_or_else(|| {
            "Choose a built-in AI model in Settings → AI Provider first.".to_string()
        })?;
        if !allowed(model.id) {
            policy_model()?;
            return Err(format!(
                "Your administrator allows a different built-in AI model, not {}.",
                model.label
            ));
        }
        if !self.runtime.supported() {
            return Err("The built-in local AI isn't available on this computer.".into());
        }
        if !model_downloaded(&self.dir, model) || !runtime_present(&self.dir) {
            return Err(format!(
                "{} isn't downloaded yet. Download it in Settings → AI Provider.",
                model.label
            ));
        }
        let _one_start = self.starting.lock().await;
        // Reuse the running server if it's this model and big enough (or
        // as big as this model goes).
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(r) = running.as_mut() {
                let big_enough = r.context >= wanted || r.context >= model.max_context;
                if r.model_id == model.id && big_enough && r.server.is_alive() {
                    r.last_used = Instant::now();
                    return Ok((format!("http://127.0.0.1:{}/v1", r.port), r.key.clone()));
                }
            }
        }
        self.stop("a different model or a longer request");
        self.start(model, wanted).await
    }

    async fn start(&self, model: &BuiltInModel, wanted: u32) -> Result<(String, String), String> {
        if !runtime_verified(&self.dir) {
            self.emit_status();
            return Err(
                "The built-in AI's files failed their safety check and were removed. Download them again in Settings → AI Provider."
                    .into(),
            );
        }
        let free = self.probe.free_memory();
        let context = match memory::choose_context(model, wanted, free) {
            Fit::Fits { context } => context,
            Fit::TooBig { need_mb, free_mb } => {
                log::warn!(
                    "Built-in local AI: refused to load {} (needs {need_mb} MB free, {free_mb} MB free)",
                    model.id
                );
                self.notice(MemoryNotice::Refused {
                    model: model.label.to_string(),
                    need_gb: memory::gb_up(need_mb),
                    free_gb: memory::gb_down(free_mb),
                });
                return Err(memory::refused_message(need_mb, free_mb));
            }
        };
        let spec = LaunchSpec {
            exe: runtime_dir(&self.dir).join(catalog::SERVER_EXE),
            model: model_path(&self.dir, model),
            context,
            port: free_port()?,
            key: random_key()?,
            log_file: crate::portable::app_data_dir(&self.app)
                .map(|d| d.join("logs").join("local-ai.log"))
                .unwrap_or_else(|_| self.dir.join("local-ai.log")),
        };
        log::info!(
            "Built-in local AI: starting {} at {}k context ({} MB free)",
            model.id,
            context / 1024,
            free.ram_free_mb
        );
        let server = self.runtime.start(&spec)?;
        let mut running = Running {
            model_id: model.id.to_string(),
            context,
            port: spec.port,
            key: spec.key.clone(),
            server,
            last_used: Instant::now(),
        };
        // Loading reads the whole file: about 10 s per GB from a slow disk.
        let limit = Duration::from_secs(60 + model.size_mb() / 100);
        let started = Instant::now();
        let mut dog = memory::Watchdog::default();
        let mut last_check = Instant::now();
        loop {
            let port = spec.port;
            let health = tokio::task::spawn_blocking(move || {
                crate::network::loopback_health(port, Duration::from_millis(500))
            })
            .await
            .ok()
            .flatten();
            if health == Some(200) {
                break;
            }
            if !running.server.is_alive() {
                return Err("The built-in AI stopped while loading. See local-ai.log in Kusema's logs folder.".into());
            }
            // Loading can take the memory others are using: watch it too.
            if last_check.elapsed() >= Duration::from_secs(memory::CHECK_EVERY_SECS) {
                last_check = Instant::now();
                if dog.check(self.probe.free_memory()) {
                    running.server.stop();
                    self.notice(MemoryNotice::Stopped {
                        model: model.label.to_string(),
                    });
                    return Err(memory::STOPPED_MESSAGE.into());
                }
            }
            if started.elapsed() > limit {
                running.server.stop();
                return Err("The built-in AI took too long to load.".into());
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        log::info!(
            "Built-in local AI: {} ready in {:.1} s",
            model.id,
            started.elapsed().as_secs_f32()
        );
        let url = format!("http://127.0.0.1:{}/v1", spec.port);
        let key = spec.key;
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(running);
        self.ensure_watchdog();
        self.emit_status();
        Ok((url, key))
    }

    /// Every 5 s while a model runs: stops it for low memory, a crash, or
    /// idleness.
    fn ensure_watchdog(&self) {
        if self.watchdog_started.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::spawn(|| {
            let Ok(this) = get() else { return };
            let mut dog = memory::Watchdog::default();
            loop {
                std::thread::sleep(Duration::from_secs(memory::CHECK_EVERY_SECS));
                let (model, alive, idle) = {
                    let mut running = this.running.lock().unwrap_or_else(|e| e.into_inner());
                    match running.as_mut() {
                        None => {
                            dog = memory::Watchdog::default();
                            continue;
                        }
                        Some(r) => (
                            r.model_id.clone(),
                            r.server.is_alive(),
                            r.last_used.elapsed(),
                        ),
                    }
                };
                if !alive {
                    log::warn!("Built-in local AI: {model} exited by itself");
                    this.stop("it exited");
                    continue;
                }
                if dog.check(this.probe.free_memory()) {
                    log::warn!(
                        "Built-in local AI: stopping {model}, the computer is low on memory"
                    );
                    this.stopped_for_memory.store(true, Ordering::SeqCst);
                    this.stop("low memory");
                    let label = catalog::model(&model).map_or(model.clone(), |m| m.label.into());
                    this.notice(MemoryNotice::Stopped { model: label });
                    continue;
                }
                let timeout = settings::get_settings(&this.app).model_unload_timeout;
                if idle_limit(timeout).is_some_and(|limit| idle > limit) {
                    this.stop("idle");
                }
            }
        });
    }

    /// Marks the running server as used (a request finished on it).
    fn touch(&self) {
        if let Some(r) = self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            r.last_used = Instant::now();
        }
    }

    pub fn status(&self) -> BuiltInAiStatus {
        let free = self.probe.free_memory();
        let downloading = self
            .downloading
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(id, _)| id.clone());
        let running = self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|r| RunningInfo {
                model: r.model_id.clone(),
                context: r.context,
            });
        let runtime_ready = runtime_present(&self.dir);
        let failed = self
            .failed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let models = catalog::MODELS
            .iter()
            .map(|m| BuiltInModelStatus {
                id: m.id.to_string(),
                label: m.label.to_string(),
                developer: m.developer.to_string(),
                origin: m.origin,
                license: m.license.to_string(),
                size_mb: m.size_mb(),
                notes: m.notes,
                correction_ok: m.correction_ok,
                downloaded: model_downloaded(&self.dir, m),
                downloading: downloading.as_deref() == Some(m.id),
                download_error: failed
                    .as_ref()
                    .filter(|(id, _)| id == m.id)
                    .map(|(_, e)| e.clone()),
                allowed: allowed(m.id),
                fits_now: memory::choose_context(m, memory::MIN_CONTEXT, free),
                memory_measured: m.measured,
            })
            .collect();
        BuiltInAiStatus {
            supported: self.runtime.supported(),
            runtime_ready,
            runtime_size_mb: catalog::LLAMA_ZIP_SIZE.div_ceil(1024 * 1024),
            free_ram_mb: free.ram_free_mb,
            models,
            running,
        }
    }

    /// Downloads the runtime (if missing) and `model_id`. Resumes; returns
    /// Ok when cancelled.
    /// Kusema: `model_id` and the runtime are both on disk.
    pub fn installed(&self, model_id: &str) -> bool {
        catalog::model(model_id)
            .is_some_and(|m| model_downloaded(&self.dir, m) && runtime_present(&self.dir))
    }

    pub async fn download(&self, model_id: &str) -> Result<(), String> {
        let model = catalog::model(model_id).ok_or("Unknown built-in AI model")?;
        if !allowed(model.id) {
            return Err("Your administrator doesn't allow this built-in AI model.".into());
        }
        let token = CancellationToken::new();
        {
            let mut slot = self.downloading.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_some() {
                return Err("A built-in AI model is already downloading.".into());
            }
            *slot = Some((model.id.to_string(), token.clone()));
        }
        *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.emit_status();
        let result = self.fetch(model, &token).await;
        *self.downloading.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Err(e) = &result {
            *self.failed.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((model.id.to_string(), e.clone()));
        }
        self.emit_status();
        if let Err(e) = &result {
            log::warn!("Built-in local AI: download of {} failed: {e}", model.id);
            crate::notify::download_failed(&self.app, model.label);
        } else if model_downloaded(&self.dir, model) && runtime_present(&self.dir) {
            // How long cleanup takes here, for the line next to its switch.
            let (app, id) = (self.app.clone(), model.id.to_string());
            tauri::async_runtime::spawn(crate::actions::measure_local_cleanup(app, id));
        }
        result
    }

    async fn fetch(&self, model: &BuiltInModel, token: &CancellationToken) -> Result<(), String> {
        if let Some(e) = crate::portable::debug_download_failure(model.id) {
            return Err(e);
        }
        fs::create_dir_all(self.dir.join("models")).map_err(|e| e.to_string())?;
        let runtime_needed = !runtime_present(&self.dir);
        let runtime_size = if runtime_needed {
            catalog::LLAMA_ZIP_SIZE
        } else {
            0
        };
        let model_needed = !model_downloaded(&self.dir, model);
        let total = runtime_size + if model_needed { model.size } else { 0 };
        let app = self.app.clone();
        let id = model.id.to_string();
        let progress = move |base: u64, p: &crate::managers::model::DownloadProgress| {
            let downloaded = base + p.downloaded;
            let _ = app.emit(
                PROGRESS_EVENT,
                LocalAiProgress {
                    model: id.clone(),
                    downloaded,
                    total,
                    bytes_per_sec: p.bytes_per_sec,
                },
            );
        };
        if runtime_needed {
            let zip = self.dir.join(format!("{}.partial", catalog::LLAMA_ZIP));
            let outcome = fetch_from(
                "local-ai-runtime",
                &catalog::runtime_urls(),
                &zip,
                catalog::LLAMA_ZIP_SIZE,
                catalog::LLAMA_ZIP_SHA256,
                token,
                &|p| progress(0, p),
            )
            .await?;
            if let HttpDownloadOutcome::Cancelled = outcome {
                return Ok(());
            }
            let target = runtime_dir(&self.dir);
            let archive = zip.clone();
            tokio::task::spawn_blocking(move || unpack_runtime(&archive, &target))
                .await
                .map_err(|e| e.to_string())??;
            let _ = fs::remove_file(&zip);
            if !runtime_verified(&self.dir) {
                return Err("The AI runtime didn't pass its safety check after unpacking.".into());
            }
        }
        if model_needed {
            let target = model_path(&self.dir, model);
            let partial = target.with_file_name(format!("{}.partial", model.file));
            let outcome = fetch_from(
                model.id,
                &model.urls(),
                &partial,
                model.size,
                model.sha256,
                token,
                &|p| progress(runtime_size, p),
            )
            .await?;
            if let HttpDownloadOutcome::Cancelled = outcome {
                return Ok(());
            }
            fs::rename(&partial, &target).map_err(|e| e.to_string())?;
            log::info!("Built-in local AI: {} downloaded", model.id);
        }
        Ok(())
    }

    pub fn cancel_download(&self) {
        if let Some((_, token)) = self
            .downloading
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            token.cancel();
        }
    }

    /// Removes a downloaded model (stopping it first if it's running).
    pub fn delete(&self, model_id: &str) -> Result<(), String> {
        let model = catalog::model(model_id).ok_or("Unknown built-in AI model")?;
        let running_it = self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|r| r.model_id == model.id);
        if running_it {
            self.stop("deleted");
        }
        let path = model_path(&self.dir, model);
        if path.exists() {
            fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        let _ = fs::remove_file(path.with_file_name(format!("{}.partial", model.file)));
        self.emit_status();
        Ok(())
    }
}

/// One file from the first source that serves it with the pinned size and
/// hash (the downloader deletes anything that doesn't match).
async fn fetch_from(
    what: &str,
    urls: &[String],
    partial: &Path,
    size: u64,
    sha256: &str,
    token: &CancellationToken,
    progress: &(dyn Fn(&crate::managers::model::DownloadProgress) + Send + Sync),
) -> Result<HttpDownloadOutcome, String> {
    let mut failures = Vec::new();
    for url in urls {
        let emit = |event: HttpDownloadEvent<'_>| {
            if let HttpDownloadEvent::Progress(p) = event {
                progress(p);
            }
        };
        match ModelManager::download_http_resumable_with_events(
            crate::network::Purpose::ModelDownload,
            what,
            url,
            partial,
            Some(size),
            Some(sha256),
            token,
            &emit,
        )
        .await
        {
            Ok(outcome) => return Ok(outcome),
            Err(e) => {
                log::warn!("Built-in local AI: {what} from {url} failed: {e}");
                failures.push(e.to_string());
            }
        }
    }
    Err(format!("Downloading failed. {}", failures.join(" | ")))
}

/// Unpacks only the listed files, flat, into `target`.
fn unpack_runtime(archive: &Path, target: &Path) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(fs::File::open(archive).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(target).map_err(|e| e.to_string())?;
    for (name, _) in catalog::RUNTIME_FILES {
        let mut entry = zip
            .by_name(name)
            .map_err(|_| format!("{name} is missing from the AI runtime"))?;
        let out = target.join(name);
        let tmp = out.with_extension("unpacking");
        let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
        drop(file);
        fs::rename(&tmp, &out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/* ───────────────────────── for llm_client ───────────────────────── */

/// For a request to the `kusema_local` provider: the provider with the real
/// address, and the launch's key.
pub async fn resolve(
    provider: &PostProcessProvider,
    model: &str,
    request_chars: usize,
) -> Result<(PostProcessProvider, String), String> {
    let (base_url, key) = get()?
        .prepare(model, tokens_for_chars(request_chars))
        .await?;
    Ok((
        PostProcessProvider {
            base_url,
            ..provider.clone()
        },
        key,
    ))
}

/// The built-in model running now, if any (a request to another model, or
/// with nothing running, starts one first, which takes seconds).
pub fn running_model() -> Option<String> {
    let local_ai = get().ok()?;
    let running = local_ai.running.lock().unwrap_or_else(|e| e.into_inner());
    running.as_ref().map(|r| r.model_id.clone())
}

/// After a request: keeps the server from going idle, and turns a failure
/// caused by the watchdog into its plain message.
pub fn after_request<T>(result: Result<T, String>) -> Result<T, String> {
    if let Ok(local_ai) = get() {
        local_ai.touch();
        let stopped = local_ai.stopped_for_memory.swap(false, Ordering::SeqCst);
        if stopped && result.is_err() {
            return result.map_err(|_| memory::STOPPED_MESSAGE.to_string());
        }
    }
    result
}

/// The notes mode for a built-in model id; None for an unknown one.
pub fn notes_mode(model_id: &str) -> Option<NotesMode> {
    catalog::model(model_id).map(|m| m.notes)
}

/// The context notes can count on for a transcript of `chars` with
/// `model_id`: what the server runs at if it's big enough, else what a
/// fresh start would get from free memory now (at least 8k).
pub fn context_for_notes(model_id: &str, chars: usize) -> u32 {
    let Some(model) = catalog::model(model_id) else {
        return memory::MIN_CONTEXT;
    };
    let wanted = tokens_for_chars(chars).saturating_add(4_096);
    let Ok(local_ai) = get() else {
        return memory::MIN_CONTEXT;
    };
    if let Some(r) = local_ai
        .running
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|r| r.model_id == model.id && r.context >= wanted)
    {
        return r.context;
    }
    match memory::choose_context(model, wanted, local_ai.probe.free_memory()) {
        Fit::Fits { context } => context,
        Fit::TooBig { .. } => memory::MIN_CONTEXT,
    }
}

/* ───────────────────────── commands ───────────────────────── */

#[derive(Clone, Debug, Serialize, Type)]
pub struct BuiltInModelStatus {
    pub id: String,
    pub label: String,
    pub developer: String,
    pub origin: Origin,
    pub license: String,
    pub size_mb: u64,
    pub notes: NotesMode,
    pub correction_ok: bool,
    pub downloaded: bool,
    pub downloading: bool,
    /// Why its last download failed, until it's tried again.
    pub download_error: Option<String>,
    /// The administrator's LocalAIModel policy allows it.
    pub allowed: bool,
    /// Whether it would load right now, at the smallest context.
    pub fits_now: Fit,
    pub memory_measured: bool,
}

#[derive(Clone, Debug, Serialize, Type)]
pub struct RunningInfo {
    pub model: String,
    pub context: u32,
}

#[derive(Clone, Debug, Serialize, Type)]
pub struct BuiltInAiStatus {
    pub supported: bool,
    pub runtime_ready: bool,
    pub runtime_size_mb: u64,
    pub free_ram_mb: u64,
    pub models: Vec<BuiltInModelStatus>,
    pub running: Option<RunningInfo>,
}

#[derive(Clone, Debug, Serialize, Type)]
pub struct LocalAiProgress {
    pub model: String,
    pub downloaded: u64,
    pub total: u64,
    pub bytes_per_sec: Option<f64>,
}

#[tauri::command]
#[specta::specta]
pub fn get_local_ai_status(local_ai: tauri::State<'_, Arc<LocalAi>>) -> BuiltInAiStatus {
    local_ai.status()
}

#[tauri::command]
#[specta::specta]
pub async fn download_local_ai_model(
    local_ai: tauri::State<'_, Arc<LocalAi>>,
    model_id: String,
) -> Result<(), String> {
    let local_ai = Arc::clone(&local_ai);
    local_ai.download(&model_id).await
}

#[tauri::command]
#[specta::specta]
pub fn cancel_local_ai_download(local_ai: tauri::State<'_, Arc<LocalAi>>) {
    local_ai.cancel_download();
}

#[tauri::command]
#[specta::specta]
pub fn delete_local_ai_model(
    local_ai: tauri::State<'_, Arc<LocalAi>>,
    model_id: String,
) -> Result<(), String> {
    local_ai.delete(&model_id)
}

/// Makes `model_id` the built-in provider's model, and (with
/// `use_for_ai`) the AI provider for cleanup, the Assistant and meetings.
#[tauri::command]
#[specta::specta]
pub fn select_local_ai_model(
    app: AppHandle,
    model_id: String,
    use_for_ai: bool,
) -> Result<(), String> {
    let model = catalog::model(&model_id).ok_or("Unknown built-in AI model")?;
    if !allowed(model.id) {
        return Err("Your administrator doesn't allow this built-in AI model.".into());
    }
    let mut s = settings::get_settings(&app);
    s.post_process_models
        .insert(PROVIDER_ID.to_string(), model.id.to_string());
    if use_for_ai {
        s.post_process_provider_id = PROVIDER_ID.to_string();
    }
    settings::write_settings(&app, s);
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "post_process_models" }),
    );
    if let Some(local_ai) = LOCAL_AI.get() {
        local_ai.stop("another model was chosen");
    }
    Ok(())
}

/// Which model may run the transcript correction pass, given the one the
/// user chose. Ministral never does: with it chosen, the 4B does if it's
/// allowed and downloaded; otherwise the pass is unavailable, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum CorrectionModel {
    Use { model: String },
    Unavailable { reason: CorrectionUnavailable },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CorrectionUnavailable {
    /// The chosen model isn't safe for it, and the 4B can't stand in.
    ModelNotSuitable,
    /// No built-in model chosen.
    NoModel,
}

pub fn correction_model(
    chosen: &str,
    allowed: impl Fn(&str) -> bool,
    downloaded: impl Fn(&str) -> bool,
) -> CorrectionModel {
    match catalog::model(chosen) {
        Some(m) if m.correction_ok => CorrectionModel::Use {
            model: m.id.to_string(),
        },
        Some(_) => {
            let fallback = catalog::QWEN_4B;
            if allowed(fallback) && downloaded(fallback) {
                CorrectionModel::Use {
                    model: fallback.to_string(),
                }
            } else {
                CorrectionModel::Unavailable {
                    reason: CorrectionUnavailable::ModelNotSuitable,
                }
            }
        }
        None => CorrectionModel::Unavailable {
            reason: CorrectionUnavailable::NoModel,
        },
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_correction_model(
    app: AppHandle,
    local_ai: tauri::State<'_, Arc<LocalAi>>,
) -> CorrectionModel {
    let s = settings::get_settings(&app);
    let chosen = s
        .post_process_models
        .get(PROVIDER_ID)
        .cloned()
        .unwrap_or_default();
    correction_model(&chosen, allowed, |id| {
        catalog::model(id).is_some_and(|m| model_downloaded(&local_ai.dir, m))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ministral_never_corrects_the_transcript() {
        let yes = |_: &str| true;
        let no = |_: &str| false;
        assert_eq!(
            correction_model(catalog::MINISTRAL_8B, yes, yes),
            CorrectionModel::Use {
                model: catalog::QWEN_4B.into()
            }
        );
        // The 4B not downloaded, or not allowed by policy: unavailable.
        assert_eq!(
            correction_model(catalog::MINISTRAL_8B, yes, no),
            CorrectionModel::Unavailable {
                reason: CorrectionUnavailable::ModelNotSuitable
            }
        );
        assert_eq!(
            correction_model(catalog::MINISTRAL_8B, no, yes),
            CorrectionModel::Unavailable {
                reason: CorrectionUnavailable::ModelNotSuitable
            }
        );
        for id in [catalog::QWEN_4B, catalog::QWEN_9B, catalog::QWEN_35B] {
            assert_eq!(
                correction_model(id, no, no),
                CorrectionModel::Use { model: id.into() }
            );
        }
        assert_eq!(
            correction_model("", yes, yes),
            CorrectionModel::Unavailable {
                reason: CorrectionUnavailable::NoModel
            }
        );
    }

    #[test]
    fn requests_are_sized_generously() {
        assert_eq!(tokens_for_chars(0), 2_048);
        assert_eq!(tokens_for_chars(30_000), 12_048);
    }

    #[test]
    fn unpacking_takes_only_the_listed_files() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("kusema-unpack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("rt.zip");
        {
            let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            for (name, _) in catalog::RUNTIME_FILES {
                zip.start_file(*name, options).unwrap();
                zip.write_all(name.as_bytes()).unwrap();
            }
            zip.start_file("ggml-rpc-server.exe", options).unwrap();
            zip.write_all(b"not wanted").unwrap();
            zip.finish().unwrap();
        }
        let target = dir.join("out");
        unpack_runtime(&archive, &target).unwrap();
        assert!(target.join("llama-server.exe").is_file());
        assert!(!target.join("ggml-rpc-server.exe").exists());
        // Wrong contents never pass the hash check, and are removed.
        let data = dir.join("data");
        fs::create_dir_all(runtime_dir(&data)).unwrap();
        for (name, _) in catalog::RUNTIME_FILES {
            fs::copy(target.join(name), runtime_dir(&data).join(name)).unwrap();
        }
        assert!(runtime_present(&data));
        assert!(!runtime_verified(&data));
        assert!(!runtime_present(&data));
        let _ = fs::remove_dir_all(&dir);
    }
}
