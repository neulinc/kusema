//! Kusema: the stable and beta update channels.
//!
//! Stable users read `latest.json` from the newest GitHub release (the address
//! in `tauri.conf.json`). With **Get beta updates** on, Kusema reads
//! `latest-beta.json` instead, an asset on the fixed `updater-beta` release
//! that the release workflow keeps pointing at the newest version, beta or
//! stable (see docs/releasing.md). Betas are GitHub pre-releases, so they never
//! become the release `latest.json` comes from.
//!
//! An update is offered only when the manifest's version is newer than this
//! one (semver, pre-releases included: 0.6.0-beta.1 < 0.6.0-beta.2 < 0.6.0).
//! So turning beta updates off keeps a beta install where it is until a stable
//! release passes it, and a beta user moves onto the stable release that
//! follows their beta.
//!
//! Betas are built as NSIS installers only (MSI needs numeric versions). The
//! updater picks a manifest entry by how this copy was installed, and a beta
//! manifest has no MSI entry, so an MSI install would be offered the NSIS
//! installer and end up installed twice. Beta updates are therefore offered on
//! NSIS installs only. The `DisableBetaUpdates` admin policy turns them off.
//!
//! The check and the download run here rather than in the webview, because the
//! plugin's JavaScript `check()` can only use the address in the config.

use std::sync::Mutex;

use semver::Version;
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::network::{announce, Purpose};
use crate::settings;
use crate::web::admin;

/// The beta manifest. Never changes: the workflow replaces the asset.
pub const BETA_MANIFEST_URL: &str =
    "https://github.com/neulinc/kusema/releases/download/updater-beta/latest-beta.json";

/// Event carrying download progress while an update installs.
pub const PROGRESS_EVENT: &str = "update-download-progress";

#[derive(Serialize, Type, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    Stable,
    Beta,
}

/// Whether this copy may use the beta channel.
#[derive(Serialize, Type, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BetaAvailability {
    Available,
    /// `DisableBetaUpdates` is set: the switch is hidden.
    DisabledByPolicy,
    /// Installed from the MSI, which betas don't have.
    MsiInstall,
}

/// How this copy was installed, as far as the channel cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Installed {
    Nsis,
    Msi,
    /// Dev builds, portable copies and other platforms.
    Other,
}

pub fn installed() -> Installed {
    use tauri::utils::{config::BundleType, platform::bundle_type};
    match bundle_type() {
        Some(BundleType::Nsis) => Installed::Nsis,
        Some(BundleType::Msi) => Installed::Msi,
        _ => Installed::Other,
    }
}

pub fn beta_availability(policy: &admin::AdminPolicy, installed: Installed) -> BetaAvailability {
    if policy.disable_beta_updates {
        BetaAvailability::DisabledByPolicy
    } else if installed == Installed::Msi {
        BetaAvailability::MsiInstall
    } else {
        BetaAvailability::Available
    }
}

/// The channel in force: beta only when the user asked for it and it's allowed.
pub fn channel(beta_setting: bool, availability: BetaAvailability) -> UpdateChannel {
    if beta_setting && availability == BetaAvailability::Available {
        UpdateChannel::Beta
    } else {
        UpdateChannel::Stable
    }
}

/// Whether a manifest's version is an update for this one.
pub fn offers_update(current: &Version, remote: &Version) -> bool {
    remote > current
}

/// A version with a pre-release part ("0.6.0-beta.1").
pub fn is_prerelease(version: &str) -> bool {
    Version::parse(version.trim().trim_start_matches('v')).is_ok_and(|v| !v.pre.is_empty())
}

fn stable_manifest_url(app: &AppHandle) -> String {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("endpoints"))
        .and_then(|endpoints| endpoints.get(0))
        .and_then(|endpoint| endpoint.as_str())
        .unwrap_or("https://github.com/neulinc/kusema/releases/latest/download/latest.json")
        .to_string()
}

/// The manifest address for a channel. Debug builds can point both at a local
/// mock (`KUSEMA_DEBUG_STABLE_MANIFEST`, `KUSEMA_DEBUG_BETA_MANIFEST`).
pub fn manifest_url(app: &AppHandle, channel: UpdateChannel) -> String {
    #[cfg(debug_assertions)]
    {
        let var = match channel {
            UpdateChannel::Stable => "KUSEMA_DEBUG_STABLE_MANIFEST",
            UpdateChannel::Beta => "KUSEMA_DEBUG_BETA_MANIFEST",
        };
        if let Ok(url) = std::env::var(var) {
            return url;
        }
    }
    match channel {
        UpdateChannel::Stable => stable_manifest_url(app),
        UpdateChannel::Beta => BETA_MANIFEST_URL.to_string(),
    }
}

/// This copy's version. Debug builds can pretend to be another
/// (`KUSEMA_DEBUG_APP_VERSION`), to test moving between betas.
fn current_version(app: &AppHandle) -> Version {
    #[cfg(debug_assertions)]
    if let Some(version) = std::env::var("KUSEMA_DEBUG_APP_VERSION")
        .ok()
        .and_then(|v| Version::parse(&v).ok())
    {
        return version;
    }
    app.package_info().version.clone()
}

fn current_channel(app: &AppHandle) -> UpdateChannel {
    let settings = settings::get_settings(app);
    channel(
        settings.beta_updates,
        beta_availability(&admin::policy(), installed()),
    )
}

#[derive(Serialize, Type, Clone, Debug)]
pub struct UpdateChannelInfo {
    pub channel: UpdateChannel,
    pub beta_availability: BetaAvailability,
    /// The version shown in About and the footer.
    pub version: String,
    /// This copy is a beta ("Beta" next to the version).
    pub running_beta: bool,
}

#[tauri::command]
#[specta::specta]
pub fn get_update_channel_info(app: AppHandle) -> UpdateChannelInfo {
    let version = current_version(&app).to_string();
    UpdateChannelInfo {
        channel: current_channel(&app),
        beta_availability: beta_availability(&admin::policy(), installed()),
        running_beta: is_prerelease(&version),
        version,
    }
}

#[tauri::command]
#[specta::specta]
pub fn change_beta_updates_setting(app: AppHandle, enabled: bool) -> Result<(), String> {
    if enabled && beta_availability(&admin::policy(), installed()) != BetaAvailability::Available {
        return Err("Beta updates aren't available on this computer".into());
    }
    let mut settings = settings::get_settings(&app);
    settings.beta_updates = enabled;
    settings::write_settings(&app, settings);
    // A pending update found on the other channel no longer applies.
    if let Some(pending) = app.try_state::<PendingUpdate>() {
        *pending.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    let _ = app.emit(
        "settings-changed",
        serde_json::json!({ "setting": "beta_updates", "value": enabled }),
    );
    Ok(())
}

/// The update found by the last check, kept for `install_update`.
#[derive(Default)]
pub struct PendingUpdate(Mutex<Option<Update>>);

#[derive(Serialize, Type, Clone, Debug)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateCheckResult {
    /// Privileged mode (with downloads blocked) refused the request.
    Blocked,
    UpToDate,
    Available {
        version: String,
        /// The manifest as JSON text, for the portable-install dialog's
        /// installer link.
        raw_json: String,
    },
}

async fn check(app: &AppHandle) -> Result<UpdateCheckResult, String> {
    let channel = current_channel(app);
    let url = manifest_url(app, channel);
    if announce(Purpose::UpdateCheck, &url).is_err() {
        return Ok(UpdateCheckResult::Blocked);
    }
    let current = current_version(app);
    let updater = app
        .updater_builder()
        .endpoints(vec![url.parse().map_err(|e| format!("{e}"))?])
        .map_err(|e| e.to_string())?
        .version_comparator(move |_, release| offers_update(&current, &release.version))
        .build()
        .map_err(|e| e.to_string())?;
    let update = updater.check().await.map_err(|e| e.to_string())?;
    log::info!(
        "Update check ({channel:?}): {}",
        update.as_ref().map_or("up to date", |u| u.version.as_str())
    );
    let result = match &update {
        Some(update) => UpdateCheckResult::Available {
            version: update.version.clone(),
            raw_json: update.raw_json.to_string(),
        },
        None => UpdateCheckResult::UpToDate,
    };
    if let Some(pending) = app.try_state::<PendingUpdate>() {
        *pending.0.lock().unwrap_or_else(|e| e.into_inner()) = update;
    }
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn check_for_update(app: AppHandle) -> Result<UpdateCheckResult, String> {
    check(&app).await
}

#[derive(Serialize, Type, Clone, Debug)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum UpdateProgress {
    Started { content_length: Option<u64> },
    Progress { chunk_length: u32 },
    Finished,
}

/// Downloads and installs the update the last check found (checking again if
/// there's none). Returns whether one was installed; the webview relaunches.
#[tauri::command]
#[specta::specta]
pub async fn install_update(app: AppHandle) -> Result<bool, String> {
    let take = |app: &AppHandle| {
        app.try_state::<PendingUpdate>()
            .and_then(|pending| pending.0.lock().unwrap_or_else(|e| e.into_inner()).take())
    };
    let update = match take(&app) {
        Some(update) => update,
        None => match check(&app).await? {
            UpdateCheckResult::Available { .. } => match take(&app) {
                Some(update) => update,
                None => return Ok(false),
            },
            UpdateCheckResult::Blocked => return Err("blocked".into()),
            UpdateCheckResult::UpToDate => return Ok(false),
        },
    };
    // The download goes to the installer's address; same purpose in the ledger.
    if announce(Purpose::UpdateCheck, update.download_url.as_str()).is_err() {
        return Err("blocked".into());
    }
    let mut started = false;
    let progress_app = app.clone();
    update
        .download_and_install(
            move |chunk, total| {
                if !started {
                    started = true;
                    let _ = progress_app.emit(
                        PROGRESS_EVENT,
                        UpdateProgress::Started {
                            content_length: total,
                        },
                    );
                }
                let _ = progress_app.emit(
                    PROGRESS_EVENT,
                    UpdateProgress::Progress {
                        chunk_length: chunk as u32,
                    },
                );
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    let _ = app.emit(PROGRESS_EVENT, UpdateProgress::Finished);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn policy(disable_beta_updates: bool) -> admin::AdminPolicy {
        admin::AdminPolicy {
            disable_beta_updates,
            ..Default::default()
        }
    }

    #[test]
    fn beta_needs_the_setting_and_permission() {
        let ok = beta_availability(&policy(false), Installed::Nsis);
        assert_eq!(ok, BetaAvailability::Available);
        assert_eq!(channel(true, ok), UpdateChannel::Beta);
        assert_eq!(channel(false, ok), UpdateChannel::Stable);
        // Dev and portable copies may opt in too (portable installs get the
        // download dialog, as for stable updates).
        assert_eq!(
            beta_availability(&policy(false), Installed::Other),
            BetaAvailability::Available
        );
    }

    #[test]
    fn policy_and_msi_keep_the_stable_channel() {
        let blocked = beta_availability(&policy(true), Installed::Nsis);
        assert_eq!(blocked, BetaAvailability::DisabledByPolicy);
        assert_eq!(channel(true, blocked), UpdateChannel::Stable);
        let msi = beta_availability(&policy(false), Installed::Msi);
        assert_eq!(msi, BetaAvailability::MsiInstall);
        assert_eq!(channel(true, msi), UpdateChannel::Stable);
        // The policy wins over the installer type.
        assert_eq!(
            beta_availability(&policy(true), Installed::Msi),
            BetaAvailability::DisabledByPolicy
        );
    }

    #[test]
    fn stable_to_beta() {
        assert!(offers_update(&v("0.5.7"), &v("0.6.0-beta.1")));
    }

    #[test]
    fn beta_to_newer_beta() {
        assert!(offers_update(&v("0.6.0-beta.1"), &v("0.6.0-beta.2")));
        assert!(offers_update(&v("0.6.0-beta.9"), &v("0.6.0-beta.10")));
        assert!(!offers_update(&v("0.6.0-beta.2"), &v("0.6.0-beta.2")));
        assert!(!offers_update(&v("0.6.0-beta.2"), &v("0.6.0-beta.1")));
    }

    #[test]
    fn beta_to_newer_stable() {
        assert!(offers_update(&v("0.6.0-beta.3"), &v("0.6.0")));
        assert!(offers_update(&v("0.6.0-beta.3"), &v("0.6.1")));
    }

    #[test]
    fn opting_out_keeps_a_beta_until_stable_passes_it() {
        // Back on the stable manifest, an older stable release isn't offered.
        assert!(!offers_update(&v("0.6.0-beta.1"), &v("0.5.7")));
        // The stable release of the same version is.
        assert!(offers_update(&v("0.6.0-beta.1"), &v("0.6.0")));
    }

    #[test]
    fn prerelease_versions_are_recognised() {
        assert!(is_prerelease("0.6.0-beta.1"));
        assert!(is_prerelease("v0.6.0-beta.1"));
        assert!(!is_prerelease("0.5.7"));
        assert!(!is_prerelease("not a version"));
    }
}
