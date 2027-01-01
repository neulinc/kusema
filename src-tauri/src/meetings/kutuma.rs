//! Kusema Meetings: "Send with Kutuma". Kutuma is Neulinc's file transfer
//! app (<https://neulinc.com/kutuma/>).
//!
//! After the user has seen the warning and confirmed, a meeting's notes are
//! exported with the usual export code ([`super::export`]) into a dedicated
//! outbox folder on this computer. Kusema then starts `kutuma.exe` with the
//! file's path as its only argument (never through a shell). Kutuma takes it
//! from there; Kusema never picks a device or sends anything itself.
//!
//! - The copy is a normal, unencrypted file, so it's named by the meeting's
//!   date and a short random id, never its title: client names don't appear
//!   on the receiving device's file list.
//! - Outbox files older than 24 hours are deleted at every launch and then
//!   hourly (and before each new export).
//! - Each export is listed in the privacy ledger ("Notes exported for
//!   Kutuma": the meeting's id, the format and the time; no content).
//! - The administrator policy `DisableKutumaSend` hides the button, and the
//!   export is refused here too.
//!
//! Finding Kutuma is platform code behind [`UninstallRegistry`]: on Windows,
//! its Inno Setup uninstall key (`InstallLocation`), per-user first, then
//! per-machine. Other platforms don't find it yet (see
//! docs/portability-report.md). Starting it is behind [`Launcher`], so tests
//! never read the real registry or start the real Kutuma.

use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::AppHandle;

use super::export::{self, ExportContent, ExportLabels, MeetingExportFormat};
use crate::network::{self, ExportKind};
use crate::web::admin;

/// Kutuma's uninstall key (Inno Setup's `{AppId}_is1`), under HKCU or HKLM.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{2F4B9AB7-37F7-4C43-AF6F-A4A0581E6183}_is1";
/// The program in Kutuma's install folder.
pub const KUTUMA_EXE: &str = "kutuma.exe";
/// The outbox, under Kusema's local (non-roaming) app data folder.
pub const OUTBOX_DIR: &str = "outbox";
/// How long a copy may stay in the outbox.
pub const OUTBOX_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// How often the outbox is checked while Kusema runs.
const CLEANUP_INTERVAL: Duration = Duration::from_secs(60 * 60);

/* ─────────────────────────── interfaces ─────────────────────────── */

/// Which part of the registry an uninstall key is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hive {
    /// HKEY_CURRENT_USER: a per-user install.
    CurrentUser,
    /// HKEY_LOCAL_MACHINE: an install for everyone.
    LocalMachine,
}

/// Reads Kutuma's `InstallLocation` from its uninstall key.
pub trait UninstallRegistry {
    fn install_location(&self, hive: Hive) -> Option<String>;
}

/// Starts Kutuma with one file.
pub trait Launcher {
    /// Starts `exe` with `file` as a separate argument, not through a shell.
    fn launch(&self, exe: &Path, file: &Path) -> std::io::Result<()>;
}

/// The real registry (Windows).
#[cfg(windows)]
pub struct WindowsUninstallRegistry;

#[cfg(windows)]
impl UninstallRegistry for WindowsUninstallRegistry {
    fn install_location(&self, hive: Hive) -> Option<String> {
        use winreg::enums::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
        };
        use winreg::RegKey;
        let root = RegKey::predef(match hive {
            Hive::CurrentUser => HKEY_CURRENT_USER,
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
        });
        // A 32-bit installer on 64-bit Windows writes to the 32-bit view.
        [KEY_WOW64_64KEY, KEY_WOW64_32KEY].iter().find_map(|view| {
            root.open_subkey_with_flags(UNINSTALL_KEY, KEY_READ | view)
                .ok()?
                .get_value::<String, _>("InstallLocation")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
    }
}

/// A fixed answer, for debug runs (`KUSEMA_DEBUG_KUTUMA_DIR`).
#[cfg(debug_assertions)]
struct FixedLocation(Option<String>);

#[cfg(debug_assertions)]
impl UninstallRegistry for FixedLocation {
    fn install_location(&self, hive: Hive) -> Option<String> {
        (hive == Hive::CurrentUser)
            .then(|| self.0.clone())
            .flatten()
    }
}

/// Starts a real process.
pub struct ProcessLauncher;

impl Launcher for ProcessLauncher {
    fn launch(&self, exe: &Path, file: &Path) -> std::io::Result<()> {
        use std::process::{Command, Stdio};
        let mut command = Command::new(exe);
        command
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Some(dir) = exe.parent() {
            command.current_dir(dir);
        }
        command.spawn().map(|_| ())
    }
}

/* ─────────────────────────── finding Kutuma ─────────────────────────── */

/// `InstallLocation` as a folder: trimmed, without quotes.
fn clean_location(value: &str) -> PathBuf {
    PathBuf::from(value.trim().trim_matches('"').trim())
}

/// Kutuma's program, per-user install first, then per-machine. A key whose
/// folder has no `kutuma.exe` (a half-removed install) doesn't count.
pub fn find_kutuma(registry: &dyn UninstallRegistry) -> Option<PathBuf> {
    [Hive::CurrentUser, Hive::LocalMachine]
        .into_iter()
        .find_map(|hive| {
            let location = registry.install_location(hive)?;
            let exe = clean_location(&location).join(KUTUMA_EXE);
            if exe.is_file() {
                Some(exe)
            } else {
                log::warn!("Kutuma's uninstall key ({hive:?}) names a folder without {KUTUMA_EXE}");
                None
            }
        })
}

/// This platform's way of finding Kutuma.
fn platform_registry() -> Box<dyn UninstallRegistry> {
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("KUSEMA_DEBUG_KUTUMA_DIR") {
        // Debug runs: a stand-in folder, or "none" for "not installed".
        let dir = dir.to_string_lossy().to_string();
        log::info!("Kutuma: using KUSEMA_DEBUG_KUTUMA_DIR instead of the registry");
        return Box::new(FixedLocation((dir != "none").then_some(dir)));
    }
    #[cfg(windows)]
    {
        Box::new(WindowsUninstallRegistry)
    }
    #[cfg(not(windows))]
    {
        // Not yet: on Linux, Kutuma will be found on PATH or through its
        // .desktop entry (docs/portability-report.md).
        struct NotFound;
        impl UninstallRegistry for NotFound {
            fn install_location(&self, _: Hive) -> Option<String> {
                None
            }
        }
        Box::new(NotFound)
    }
}

/* ─────────────────────────── the outbox ─────────────────────────── */

/// The outbox folder (not created here).
pub fn outbox_dir(app: &AppHandle) -> Result<PathBuf, String> {
    crate::portable::app_local_data_dir(app)
        .map(|dir| dir.join(OUTBOX_DIR))
        .map_err(|e| e.to_string())
}

/// Deletes outbox files last changed `OUTBOX_MAX_AGE` or more before `now`.
/// Only plain files directly in `dir`: never folders or links. Returns how
/// many were deleted. A file in use (Kutuma still sending it) is tried
/// again next time.
pub fn clean_outbox(dir: &Path, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut deleted = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let age = now.duration_since(modified).unwrap_or(Duration::ZERO);
        if age < OUTBOX_MAX_AGE {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => deleted += 1,
            Err(e) => log::warn!("Couldn't delete an old Kutuma outbox file yet: {e}"),
        }
    }
    deleted
}

/// At startup and hourly: empties the outbox of anything 24 hours old.
pub fn start_outbox_cleanup(app: &AppHandle) {
    let Ok(dir) = outbox_dir(app) else { return };
    std::thread::spawn(move || loop {
        let deleted = clean_outbox(&dir, SystemTime::now());
        if deleted > 0 {
            log::info!("Kutuma outbox: deleted {deleted} file(s) older than 24 hours");
        }
        std::thread::sleep(CLEANUP_INTERVAL);
    });
}

fn extension(format: MeetingExportFormat) -> &'static str {
    match format {
        MeetingExportFormat::Docx => "docx",
        MeetingExportFormat::Markdown => "md",
    }
}

fn format_name(format: MeetingExportFormat) -> &'static str {
    match format {
        MeetingExportFormat::Docx => "docx",
        MeetingExportFormat::Markdown => "markdown",
    }
}

/// The meeting's date on this computer's calendar, as `2026-12-27`.
pub fn local_date(started_at_ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(started_at_ms)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "undated".to_string())
}

/// Six random characters, easy to read aloud.
fn short_id() -> String {
    const ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut bytes = [0u8; 6];
    if getrandom::fill(&mut bytes).is_err() {
        // Not secret, only distinct: the time will do.
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        bytes = (nanos as u64).to_le_bytes()[..6]
            .try_into()
            .unwrap_or([0; 6]);
    }
    bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect()
}

/// `Meeting 2026-12-27 k7m2qp.docx`: the date and an id, never the title.
pub fn outbox_file_name(date: &str, id: &str, format: MeetingExportFormat) -> String {
    format!("Meeting {date} {id}.{}", extension(format))
}

/* ─────────────────────────── sending ─────────────────────────── */

/// Whether "Send with Kutuma" can go ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum KutumaAvailability {
    Available,
    NotInstalled,
    /// `DisableKutumaSend`.
    TurnedOff,
}

/// What a send did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum KutumaSendOutcome {
    /// Kutuma was started with the file.
    Opened,
    /// The user didn't confirm the warning: nothing was written.
    NotConfirmed,
    /// Kutuma isn't installed: nothing was written.
    NotInstalled,
    /// `DisableKutumaSend`: nothing was written.
    TurnedOff,
}

/// Everything a send touches, so tests can fake it.
pub struct SendEnv<'a> {
    pub registry: &'a dyn UninstallRegistry,
    pub launcher: &'a dyn Launcher,
    pub outbox: &'a Path,
    pub now: SystemTime,
    pub turned_off: bool,
    /// Lists the export in the privacy ledger: (meeting id, format).
    pub record: &'a dyn Fn(i64, &str) -> Result<(), String>,
}

/// What to send.
pub struct SendRequest {
    pub meeting_id: i64,
    pub started_at_ms: i64,
    pub format: MeetingExportFormat,
    /// The user confirmed the warning about an unencrypted copy.
    pub confirmed: bool,
}

pub fn availability(registry: &dyn UninstallRegistry, turned_off: bool) -> KutumaAvailability {
    if turned_off {
        KutumaAvailability::TurnedOff
    } else if find_kutuma(registry).is_some() {
        KutumaAvailability::Available
    } else {
        KutumaAvailability::NotInstalled
    }
}

/// Exports with `write` into the outbox, lists it in the ledger and starts
/// Kutuma with it. Writes nothing unless the policy allows it, the user
/// confirmed and Kutuma is installed.
pub fn send(
    env: &SendEnv,
    request: &SendRequest,
    write: &dyn Fn(&Path) -> anyhow::Result<()>,
) -> Result<KutumaSendOutcome, String> {
    if env.turned_off {
        return Ok(KutumaSendOutcome::TurnedOff);
    }
    if !request.confirmed {
        return Ok(KutumaSendOutcome::NotConfirmed);
    }
    let Some(exe) = find_kutuma(env.registry) else {
        return Ok(KutumaSendOutcome::NotInstalled);
    };

    std::fs::create_dir_all(env.outbox)
        .map_err(|e| format!("Couldn't create the Kutuma outbox: {e}"))?;
    clean_outbox(env.outbox, env.now);

    let date = local_date(request.started_at_ms);
    let path = loop {
        let path = env
            .outbox
            .join(outbox_file_name(&date, &short_id(), request.format));
        if !path.exists() {
            break path;
        }
    };
    let discard = |error: String| {
        let _ = std::fs::remove_file(&path);
        error
    };
    write(&path).map_err(|e| discard(format!("Couldn't export the notes: {e:#}")))?;
    (env.record)(request.meeting_id, format_name(request.format)).map_err(discard)?;
    env.launcher
        .launch(&exe, &path)
        .map_err(|e| discard(format!("Couldn't start Kutuma: {e}")))?;
    log::info!(
        "Kutuma: started with meeting {}'s notes",
        request.meeting_id
    );
    Ok(KutumaSendOutcome::Opened)
}

/* ─────────────────────────── commands ─────────────────────────── */

#[tauri::command]
#[specta::specta]
pub fn kutuma_availability() -> KutumaAvailability {
    availability(
        platform_registry().as_ref(),
        admin::policy().disable_kutuma_send,
    )
}

/// "Send with Kutuma", after the warning. `confirmed` is false if the user
/// cancelled (then nothing happens).
#[tauri::command]
#[specta::specta]
pub fn send_meeting_with_kutuma(
    app: AppHandle,
    meeting_id: i64,
    format: MeetingExportFormat,
    include_transcript: bool,
    labels: ExportLabels,
    confirmed: bool,
) -> Result<KutumaSendOutcome, String> {
    let (m, segments, names) = super::manager(&app)?.export_content(meeting_id)?;
    let outbox = outbox_dir(&app)?;
    let registry = platform_registry();
    let record =
        |id: i64, format: &str| network::record_export(ExportKind::KutumaNotes, id, format);
    let env = SendEnv {
        registry: registry.as_ref(),
        launcher: &ProcessLauncher,
        outbox: &outbox,
        now: SystemTime::now(),
        turned_off: admin::policy().disable_kutuma_send,
        record: &record,
    };
    let request = SendRequest {
        meeting_id,
        started_at_ms: m.started_at,
        format,
        confirmed,
    };
    let content = ExportContent {
        meeting: &m,
        segments: &segments,
        speaker_names: &names,
        include_transcript,
        labels: &labels,
    };
    send(&env, &request, &|path| {
        export::write(&content, format, path)
    })
}

#[cfg(test)]
#[path = "kutuma_tests.rs"]
mod tests;
