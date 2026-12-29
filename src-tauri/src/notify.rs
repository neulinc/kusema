//! Kusema: system notifications, for news the user would otherwise miss
//! while Kusema sits in the tray: a background download that failed.
//! Shown only when Kusema's window isn't in front (there, the window says it
//! itself). Windows shows a toast, and clicking it opens Kusema; other
//! platforms log it until they get their own (the Linux beta follows
//! v0.6.0).

use tauri::{AppHandle, Manager};

/// Tells the user a download didn't finish: `name` is the model's name.
/// The window shows it with Retry; this is for when the window is hidden.
pub fn download_failed(app: &AppHandle, name: &str) {
    if main_window_in_front(app) {
        return;
    }
    let locale = crate::settings::get_settings(app).app_language;
    let strings = crate::tray_i18n::get_tray_translations(Some(locale));
    show(
        app,
        &strings.download_failed_title,
        &strings.download_failed_body.replace("{{name}}", name),
    );
}

fn main_window_in_front(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| {
        w.is_visible().unwrap_or(false)
            && !w.is_minimized().unwrap_or(false)
            && w.is_focused().unwrap_or(false)
    })
}

pub fn show(app: &AppHandle, title: &str, body: &str) {
    log::info!("Notification: {title}");
    platform::show(app, title, body);
}

#[cfg(windows)]
mod platform {
    use tauri::AppHandle;
    use tauri_winrt_notification::{Duration, Toast};

    pub fn show(app: &AppHandle, title: &str, body: &str) {
        // An installed Kusema has its Start menu shortcut's id (the bundle
        // identifier, set by the installer); a debug build has none, so it
        // borrows PowerShell's, as Tauri's own notification plugin does.
        let app_id = if cfg!(debug_assertions) {
            Toast::POWERSHELL_APP_ID.to_string()
        } else {
            app.config().identifier.clone()
        };
        let (app, title, body) = (app.clone(), title.to_string(), body.to_string());
        // WinRT calls block briefly; keep them off the caller's thread.
        std::thread::spawn(move || {
            let shown = Toast::new(&app_id)
                .title(&title)
                .text1(&body)
                .duration(Duration::Short)
                .on_activated(move |_| {
                    crate::show_main_window(&app);
                    Ok(())
                })
                .show();
            if let Err(e) = shown {
                log::warn!("Couldn't show a notification: {e}");
            }
        });
    }
}

#[cfg(not(windows))]
mod platform {
    use tauri::AppHandle;

    pub fn show(_app: &AppHandle, _title: &str, _body: &str) {}
}
