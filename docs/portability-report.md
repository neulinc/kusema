# Linux portability report

Planning for the Linux beta, which comes right after v0.6.0. macOS comes later and is only mentioned where a choice affects it.

This report lists every piece of Windows-only code in Kusema. For each one it gives:

- what the code does;
- what replaces it on Linux, for X11 and for Wayland where they differ;
- a difficulty rating;
- the risks.

The last sections give a recommended build order and the test hardware the beta needs.

**Difficulty:** low means up to about 2 days, medium about 3–7 days, high more than a week or open questions. Each estimate includes tests.

**Where things stand:**

- The Linux build already compiles. The `nix build check` workflow builds it on every push.
- Every Windows piece sits behind `#[cfg(windows)]` with a stub for other platforms.
- On Linux today, Kusema runs with Handy's features. Most Kusema additions are missing or do nothing there.

## 1. What Handy upstream already handles on Linux

None of this needs new work beyond testing and renaming:

| Area                                 | Where                                                                                                                       | Notes                                                                                                                        |
| ------------------------------------ | --------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| Microphone capture                   | `handy-recorder` (cpal, ALSA, which PipeWire and PulseAudio also serve)                                                     | Device list, resampling, failure detection                                                                                   |
| Speech models on the GPU             | `transcribe-cpp` with `vulkan` + `dynamic-backends` (`Cargo.toml`, Linux target)                                            | Same backends as Windows; OpenBLAS on the CPU                                                                                |
| Transcription worker process         | `engine_supervisor/` (`set_process_name`, `take_stdout_for_protocol`, unix signals)                                         | Already written for Linux                                                                                                    |
| Typing and pasting                   | `clipboard.rs` (`try_direct_typing_linux`, `try_send_key_combo_linux`), `input.rs`                                          | wtype, dotool, ydotool, xdotool, kwtype; `wl-copy` on Wayland; Settings lists the tools found (`get_available_typing_tools`) |
| Recording pill overlay               | `overlay.rs` (`configure_layer_shell_position`), `gtk-layer-shell`                                                          | `HANDY_NO_GTK_LAYER_SHELL=1` turns it off                                                                                    |
| Classic shortcuts                    | `handy-keys`, `tauri-plugin-global-shortcut`, `rdev`                                                                        | X11 works; Wayland is limited (section 2.1)                                                                                  |
| Output mute check                    | `managers/audio.rs` `get_mute` (wpctl, then pactl)                                                                          | Used by "mute while recording"                                                                                               |
| Startup entry, single instance, tray | `tauri-plugin-autostart` (XDG autostart file), `tauri-plugin-single-instance` (D-Bus), Tauri tray (libayatana-appindicator) | Stock GNOME needs the AppIndicator extension for a tray icon (section 2.15)                                                  |
| Spoken-language guess                | `system_languages.rs` `read` (sys-locale)                                                                                   | Already reads `LANG` on Linux                                                                                                |
| WebKitGTK workarounds                | `main.rs` (DMABUF renderer off)                                                                                             | From Handy                                                                                                                   |
| Packaging                            | `tauri.conf.json` `bundle.linux` (deb, rpm, AppImage); Handy's `build.yml` Ubuntu jobs                                      | Paths still say `/usr/lib/Handy`; rename to Kusema                                                                           |
| Nix package                          | `flake.nix`, `nix/`                                                                                                         | Sets `HANDY_DISABLE_UPDATER=1`                                                                                               |
| Kokoro voices                        | `tts/kokoro/assets.rs` `LINUX_X64`, `LINUX_ARM64`                                                                           | ONNX Runtime for Linux is already pinned (size + SHA-256) and listed in the download manifest                                |
| API keys in the OS keychain          | `secrets.rs` with `keyring` 4 (Secret Service store)                                                                        | Kusema's code, but already cross-platform (section 2.3)                                                                      |

## 2. Windows-only code, piece by piece

### 2.1 The Kusema key

- **Files:** `kusema_key/hook.rs` (`windows::start`, `inject`, `send_mask`, `reinstall_soon`, `key_name`); `kusema_key/mod.rs` (`init`, `apply_settings`, `is_held`, `classic_while_held`, `captured_key`).
- **What it does:**
  - A low-level keyboard hook (`WH_KEYBOARD_LL`) on its own thread watches one key, Right Ctrl by default.
  - It swallows that key so other apps never see it, and turns holds and double taps into gestures.
  - It catches Space and T while the key is held, and the key capture for Settings.
  - It sends a masking key so Windows doesn't open the Start menu.
  - The pure logic (`classify`, `HookState`, `gesture.rs`) is already platform-neutral and tested.
- **Linux replacement:**
  - **X11:** XInput2 raw key events (x11rb, MIT/Apache) to see the key. Swallowing it needs a passive grab (`XGrabKey` on the keycode with any modifier). A grab on a modifier key is unreliable in some apps (games, remote desktops), so test early.
  - **Wayland:** no app can see or swallow global keys. There are three routes:
    1. **The GlobalShortcuts portal** (`org.freedesktop.portal.GlobalShortcuts`). It works on KDE Plasma 5.27+ and recent GNOME. It reports press and release, so hold-to-talk works. It usually won't accept a modifier on its own, so the default binding has to be a chord (for example Ctrl+Alt+Space), or the user picks a key in the desktop's dialog.
    2. **evdev + uinput**, SpeakoFlow's approach. Kusema would read `/dev/input/event*` and send back what it doesn't swallow through `/dev/uinput`. It needs the `input` group, which lets the user's processes read every keystroke on the machine, so it's a security cost the user has to agree to. Never the default.
    3. **A desktop shortcut that runs `kusema --toggle-transcription`.** It already works today. It gives toggle only, no hold.
- **Plan (decided, section 4):**
  - X11: the Kusema key as on Windows.
  - Wayland: a GlobalShortcuts portal chord by default; the evdev engine as an opt-in under Advanced, which explains its keystroke-access cost; on GNOME Wayland, the XWayland switch, with a `KUSEMA_ALLOW_WAYLAND=1` opt-out.
  - On Linux, Settings → Kusema key shows only what works (`KusemaKeySettings.tsx` already has an `isLinux` branch).
- **Difficulty:** high.
- **Risks:**
  - The portal's support and dialogs differ by desktop version.
  - On Wayland, "Hold Right Ctrl", the headline gesture, can't be the default, so first-run setup and the "first three wins" text need a Linux wording.
  - Space or T while held needs the evdev engine on Wayland.

### 2.2 Typing and pasting into apps, and the things around it

| Piece                                    | File and function                                                                                                  | What it does on Windows                                                                                                                              | Linux replacement                                                                                                                                                                                                                                                                                                | Difficulty                            |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------- |
| Reliable paste (paste receipts)          | `paste_tx/windows.rs`; `paste_tx/mod.rs` `try_reliable_paste`                                                      | Puts the text on the clipboard as delayed rendering, takes `WM_RENDERFORMAT` as the receipt that the app read it, then restores the user's clipboard | **X11:** own the `CLIPBOARD` selection and treat `SelectionRequest` as the receipt, the same design. **Wayland:** only the focused client may set the selection, and `wl-copy` forks a helper, so no receipt. Fall back to Handy's timed restore. `wlr-data-control` could do it on wlroots and KDE              | medium (X11), high (Wayland, partial) |
| Foreground window, focus, modifier state | `dictation/platform.rs` `foreground`, `focus`, `modifier_held`                                                     | Remembers where dictation started and returns focus there; waits for modifiers to be released before typing                                          | **X11:** `_NET_ACTIVE_WINDOW`, `XSetInputFocus`, `XQueryKeymap`. **Wayland:** no window or focus API for apps. Type into whatever has focus (what Handy does) and skip "return to the window"                                                                                                                    | medium                                |
| Input idle time ("scratch that" safety)  | `dictation/platform.rs` `last_input_tick`                                                                          | `GetLastInputInfo`: continuous dictation ignores "scratch that" if the user typed or clicked since                                                   | **X11:** XScreenSaver `XScreenSaverQueryInfo`. **Wayland:** `ext-idle-notify-v1` (KDE, wlroots) or GNOME's `org.gnome.Mutter.IdleMonitor`. If neither is there, disable "scratch that" after outside input instead of guessing                                                                                   | medium                                |
| Private clipboard write                  | `dictation/platform.rs` `write_clipboard_private`                                                                  | Writes the clipboard with formats that keep it out of clipboard history and cloud sync                                                               | Add the `x-kde-passwordManagerHint: secret` MIME type, which Klipper honours. GNOME has no standard. Say so in Settings rather than promise privacy                                                                                                                                                              | low                                   |
| Voice editing (read and select text)     | `voice_edit/platform.rs` `selection`, `select`, `with_text_pattern`, `window_title`, `app_of`, `any_modifier_held` | UI Automation TextPattern: reads the selection and the text around the caret, selects words and lines                                                | **AT-SPI** over D-Bus (the `atspi` crate, MIT/Apache, built on zbus): `org.a11y.atspi.Text` for caret, selection and text. GTK and Qt apps support it well; Chromium and Electron apps only with accessibility turned on; terminals partly. Keystroke editing (`voice_edit/keys.rs`) works through enigo already | high                                  |
| Navigation keys                          | `voice_edit/keys.rs` `enigo_key`                                                                                   | Maps keys to Windows virtual keys                                                                                                                    | enigo's Linux keys (the `#[cfg(not(windows))]` branch exists); test on X11 and with ydotool on Wayland                                                                                                                                                                                                           | low                                   |
| Shift+Insert paste                       | `input.rs` `send_paste_shift_insert`                                                                               | A paste method for terminals                                                                                                                         | Works through the Linux tools already; test only                                                                                                                                                                                                                                                                 | low                                   |

**Risks:**

- Wayland can't do reliable paste receipts or focus return, so on GNOME Wayland Kusema behaves like Handy does today.
- Voice editing should launch on Linux as a beta, labelled by app type, with the Windows-only switch in `GeneralSettings.tsx` widened only after testing.

### 2.3 API keys: Credential Manager

- **File:** `secrets.rs` (`KeyringStore`, `load_keys`, `for_disk`).
- **What it does:** keeps API keys in the OS keychain and blanks them in the settings file. If the keychain can't be used, keys stay in the file.
- **Linux replacement:** already written. `keyring` 4 uses the Secret Service store (zbus), which GNOME Keyring and KWallet (KDE 5.97+ and 6) both provide.
- **Difficulty:** low (testing).
- **Risks:**
  - With no keyring daemon (minimal window managers, a locked keyring after an automatic login), keys fall back to the settings file. Settings should say so.
  - The calls run on a worker thread, because Secret Service can block while it prompts the user to unlock the keyring.

### 2.4 Meetings encryption key: DPAPI → Secret Service

- **File:** `meetings/crypto.rs` (`protect`, `unprotect`, `load_or_create_secret`).
- **What it does:** keeps a random 32-byte secret in `meetings/key.bin`, sealed with DPAPI for the current user. It derives the SQLCipher key and the audio-chunk key from it (HKDF). Today the Linux `protect` returns an error, so Meetings can't be used.
- **Linux replacement:**
  - Keep the 32-byte secret itself in the Secret Service, as an item labelled "Kusema meetings key" with attributes (`application=kusema`, `purpose=meetings`), instead of a sealed file.
  - `load_or_create_secret` becomes a platform interface (`MeetingKeyStore`): DPAPI file on Windows, Secret Service on Linux, Keychain on macOS later.
- **Difficulty:** medium.
- **Risks:**
  - **Data loss:** deleting the keyring, or resetting the login keyring after a password reset, makes all meetings unreadable. This is the same as losing a Windows profile, but it happens more easily on Linux. The Meetings page must say so plainly before the first meeting.
  - With no Secret Service, Meetings refuses to start and explains why in plain words, rather than store the key unprotected (decided, section 4). A passphrase option is deferred.
  - A locked keyring at first use triggers the desktop's unlock prompt, so Kusema has to wait for it, not fail.

### 2.5 Administrator policies: registry → `/etc/kusema/policy.json`

- **Files:** `web/admin.rs` (reads `HKLM\SOFTWARE\Policies\Neulinc\Kusema` with winreg, once at startup); `commands/audio.rs` (`read_registry_permission_access`, `get_windows_microphone_permission_status_impl`), the Windows microphone privacy check.
- **Linux replacement:**
  - Read `/etc/kusema/policy.json` with the same names (`DisableWebAccess`, `SkipSetup`, `LocalAIModel` and the rest, numbers for the `REG_DWORD` values).
  - Accept the file only if it's owned by root and not writable by anyone else, so users can't change it.
  - Fill in the same `AdminPolicy` struct, so everything downstream stays the same.
  - The Nix module can write the file declaratively.
  - The microphone privacy check has no Linux counterpart outside Flatpak, so it returns "allowed" (the existing `not(windows)` branch).
- **Difficulty:** low.
- **Risks:** a malformed file. Log it and ignore that value only, never the whole file. Document it in `docs/it-admin.md` with an Ansible or Puppet example.

### 2.6 Meeting system audio: WASAPI loopback → PipeWire / PulseAudio monitor

- **Files:** `meetings/loopback_windows.rs` (`Loopback::start`, `stop`, `fill_to_now`, the `IMMNotificationClient` device watcher); `meetings/source.rs` `DeviceSource`.
- **What it does:**
  - Captures what the default output device plays (the other people on a call) as 16 kHz mono.
  - Fills silence with zeros from the clock, so time lines up with the microphone.
  - Reopens on a new default device without stopping the meeting.
- **Linux replacement:**
  - **PipeWire, the first choice** (default on Ubuntu 22.10+, Fedora 34+, Debian 12+): a capture stream with `stream.capture.sink = true`, linked to the default sink. With autoconnect, PipeWire moves it when the default sink changes, which gives the device-change behaviour without a watcher. Use the `pipewire` crate (MIT) against libpipewire (MIT).
  - **PulseAudio fallback:** record from `@DEFAULT_MONITOR@`, with a subscription to server events to notice a change of default sink. libpulse is LGPL-2.1, so see the licence note in section 4.
  - Don't match cpal device names containing "monitor". That's SpeakoFlow's approach, and their own notes call it fragile.
  - Keep the zero-filling clock and the injected-source test path unchanged.
- **Difficulty:** medium.
- **Risks:**
  - Bluetooth headsets switching profile (A2DP to HFP) mid-call.
  - Apps that pick their own output device instead of the default.
  - Flatpak sandboxes, which are out of scope for the beta.
  - Echo when the user has no headphones: same as Windows; the headphones tip already covers it.

### 2.7 Hardware check: DXGI / Win32 → /proc, /sys and Vulkan

- **Files:** `hardware/windows.rs` (`memory_status`, `cpu_name`, `largest_gpu`, `disk_free_mb`, `battery`, `WindowsProbe::read`, `free_memory`); `hardware/mod.rs` (`platform_probe`; the `not(windows)` probe reads only `/proc/meminfo`); `meetings/settings.rs` `total_memory_gb` (already reads `/proc/meminfo`); `utils.rs` `native_windows_machine` (Windows-on-ARM check, nothing to port).
- **Linux replacement:**

  | What                       | Source                                                                                                                                                                                                                   |
  | -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
  | Memory and free memory     | `MemTotal` and `MemAvailable` in `/proc/meminfo`. Use `MemAvailable`, not `MemFree`, so the built-in AI's 4 GB margin isn't fooled by the page cache. Add the cgroup limit (`/sys/fs/cgroup/memory.max`) when it's lower |
  | Processor name and threads | `/proc/cpuinfo` and `std::thread::available_parallelism`                                                                                                                                                                 |
  | Graphics memory            | Vulkan device enumeration (the `vulkan_agrees` check already exists) as the main source; the cross-check is `/sys/class/drm/card*/device/mem_info_vram_total` (AMD) or NVML/`nvidia-smi` (NVIDIA proprietary)            |
  | Free disk                  | `statvfs` on the models folder                                                                                                                                                                                           |
  | Battery                    | `/sys/class/power_supply/*/type == Battery` and `online` for AC                                                                                                                                                          |

- **Difficulty:** medium.
- **Risks:**
  - Intel and AMD integrated GPUs report shared memory, so the GPU tier must keep requiring dedicated VRAM, as on Windows.
  - NVIDIA with the nouveau driver has no usable Vulkan for llama.cpp.
  - Tests use the existing `KUSEMA_DEBUG_HARDWARE` profiles plus a real reading on each test machine.

### 2.8 Built-in local AI: llama.cpp runtime and Job Object cleanup

- **Files:** `local_ai/runtime.rs` (`platform`, `windows::job`, `start`, `RunningServer::stop`); `local_ai/catalog.rs` (`LLAMA_ZIP = llama-b13759-bin-win-vulkan-x64.zip`, `runtime_urls`); `local_ai/mod.rs` (`runtime_present`, `runtime_verified`, which expect Windows file names).
- **What it does:**
  - Runs `llama-server.exe` with no window, inside a Job Object with kill-on-close, so it ends whenever Kusema exits or crashes.
  - The runtime zip is pinned (size + SHA-256), mirrored on `huggingface.co/kusema` and listed in check-downloads.
  - Linux today: `supported()` is false, so the built-in AI doesn't appear.
- **Linux replacement:**
  - **Process cleanup:** spawn `llama-server` with `pre_exec` calling `prctl(PR_SET_PDEATHSIG, SIGKILL)`, plus `setpgid` so a stop kills its whole process group. `PR_SET_PDEATHSIG` fires when the spawning thread exits, not the process, so spawn from a long-lived thread (the local AI's own). Re-check `getppid()` after `prctl` for the race where Kusema died during the spawn. Also kill it on `Drop`, as on Windows.
  - **Runtime builds:** llama.cpp publishes `llama-b13759-bin-ubuntu-vulkan-x64.zip` and the CPU-only `ubuntu-x64` build for the same release. Pin both (size + SHA-256), mirror them under `kusema/llama-cpp-runtime` at a fixed revision, and add them to `scripts/check_downloads.py` and the download manifest.
  - **Choosing a build:** Vulkan when a Vulkan GPU with enough VRAM is found, otherwise CPU.
  - After unzipping, set the executable bit, and load the shared libraries with an `LD_LIBRARY_PATH` that points only at the runtime folder.
- **Difficulty:** medium.
- **Risks:**
  - Upstream's prebuilt Linux binaries are built on an Ubuntu runner, so they need that glibc version or newer. They may not run on older LTS releases or on musl. If that matters, build our own in CI from the same tag and mirror it.
  - Vulkan drivers vary (Mesa RADV and ANV are fine; NVIDIA needs the proprietary driver).
  - The free-memory guard must use `MemAvailable` (section 2.7).

### 2.9 Download failures and notifications (beta.4)

- **Files:** `notify.rs` (`download_failed`; Windows uses `tauri-winrt-notification`; other platforms only log); `setup/smart.rs` (`download_failed`, `resume_setup_downloads`); `managers/model.rs` (`register_download`, `wait_for_running_download`, `failed_downloads`); `portable.rs` `debug_download_failure`.
- **What it does:** a background download that fails shows Try again in the window, and a notification if the window isn't in front. Approved downloads resume at the next launch, and a second request for a running download waits for it.
- **Linux replacement:**
  - All of it except the notification is platform-neutral and needs nothing new.
  - For the notification, use `notify-rust` (MIT/Apache) over the freedesktop Notifications D-Bus interface, with a "default" action that opens the main window.
  - The "window is in front" check (`is_visible`, `is_focused`, `is_minimized`) works through Tauri on X11. Wayland may report focus wrongly, so it may show a notification while the window is open. That's harmless.
- **Difficulty:** low.
- **Risks:**
  - notify-rust uses zbus (section 2.17).
  - Some notification servers (minimal window managers without a daemon) show nothing, so the in-window Try again stays the main signal, which it already is.

### 2.10 Voices: Windows voices → Kokoro only

- **Files:** `tts/system.rs` (Windows: WinRT `SpeechSynthesizer`, OneCore voices; Linux: `espeak-ng` or `espeak` if installed).
- **Plan (decided, section 4):**
  - On Linux, offer Kokoro voices only (already pinned for Linux; `tts/kokoro/`).
  - Remove the `espeak-ng` path from Linux builds when the Linux work starts. eSpeak NG is GPL-3.0. Calling an installed program isn't linking, but the reuse report and the build plan already rule eSpeak out, and Kokoro covers English.
  - Settings says spoken replies are in English only on Linux.
- **Difficulty:** low.
- **Risks:**
  - Kokoro has English voices only today, so spoken replies in other languages would have no voice on Linux. The voice settings should say "Spoken replies are in English only on Linux" rather than fail silently.
  - ONNX Runtime needs a CPU with AVX. Old processors get no voice and a clear message.

### 2.11 Recording glow and the pill

| Piece                      | File and function                                                                                                       | What it does                                                       | Linux replacement                                                                                                                                                                                                                                                                      | Difficulty |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| Edge glow                  | `glow/windows_impl.rs` (four layered, click-through, topmost strips on their own thread); `glow/mod.rs` `current_style` | The screen-edge glow while recording                               | **X11:** four override-redirect ARGB windows with an empty input shape (XShape), drawn once, as on Windows. **Wayland:** `gtk-layer-shell` on the overlay layer with an empty input region (KDE, wlroots). GNOME Wayland has no layer-shell, so no glow there, or XWayland (section 3) | medium     |
| Hidden from screen capture | `glow/mod.rs` `exclude_from_capture` (`WDA_EXCLUDEFROMCAPTURE`); same for the pill                                      | Keeps the glow and the pill out of screen shares and screenshots   | **No Linux equivalent.** Hide the glow and pill for the instant of an "Ask about my screen" capture, and warn in Settings that a screen share will show them                                                                                                                           | low        |
| Pill overlay               | `overlay.rs` (`#[cfg(target_os = "windows")]` positioning; Linux layer-shell code already there)                        | The recording pill                                                 | Handy's Linux code already does it; check the Kusema pill's glow margin (`PILL_GLOW_PAD`) and transparency under layer-shell and X11                                                                                                                                                   | low        |
| Overlay recovery           | `overlay_recovery.rs` (`watch`)                                                                                         | Rebuilds the overlay after a GPU or page-process crash in WebView2 | WebKitGTK crashes differently; first check whether it's needed at all                                                                                                                                                                                                                  | low        |
| Capture-area flash         | `screen/flash.rs` `flash`                                                                                               | Briefly outlines the window that "Ask about my screen" captured    | X11: a short-lived override-redirect frame. Wayland: none (the portal shows its own UI)                                                                                                                                                                                                | low        |

**Risks:**

- Compositors differ in how they draw layer-shell and transparency.
- The Windows-only glow switch in `GeneralSettings.tsx` should become "where supported".

### 2.12 "Ask about my screen": screenshots → XDG portal

- **Files:** `screen/capture.rs` (Windows: the foreground window's DWM bounds, copied from the composited screen with GDI; other platforms: `other` returns "not supported"); `kusema_key/mod.rs` `capture_press_window`.
- **Linux replacement:**
  - **Wayland, and X11 desktops that have it:** the Screenshot portal (`org.freedesktop.portal.Screenshot`) through `ashpd` (MIT, zbus). The first use opens the desktop's permission dialog, and some desktops show an interactive picker every time.
  - Wayland gives no window bounds, so the capture is the whole screen (or the user's pick in the portal), not the foreground window. The confirmation card must show what will be sent before Send, which it already does.
  - **X11:** `XGetImage` of the active window's area through x11rb, which matches Windows behaviour without a dialog.
  - Don't use `xcap`: it's on the reuse report's "Don't take" list.
- **Difficulty:** medium.
- **Risks:**
  - A full-screen capture sends more than the user means to, such as other windows or notifications. The card's preview is the safeguard; consider a crop step.
  - The portal's dialog breaks the "one press" flow on GNOME.

### 2.13 Active app for per-app styles

- **Files:** `app_styles.rs` (`active`) calls `voice_edit::process_name`, which is `voice_edit/platform.rs` `app_of` (process name from the foreground window); the matching lists are Windows exe names (`outlook.exe`, `winword.exe`, `ms-teams.exe`, `slack.exe`).
- **Linux replacement:**
  - **X11:** `_NET_ACTIVE_WINDOW` → `_NET_WM_PID` → `/proc/<pid>/exe` (and `WM_CLASS` as a backup).
  - **Wayland:** no standard. There are desktop-specific sources:
    - KDE: a KWin script over D-Bus;
    - sway: IPC `get_tree`;
    - Hyprland: `hyprctl activewindow`;
    - GNOME: an extension only.
  - Fall back to "no app style" when unknown.
  - Add Linux names to the default lists (`thunderbird`, `libreoffice`, `slack`, `teams-for-linux`, browsers by `WM_CLASS`).
- **Difficulty:** medium (X11 low, Wayland high and partial).
- **Risks:**
  - Flatpak and Snap apps show `bwrap` or `snap` as the process, so match on `WM_CLASS` and the app id too.
  - Per-app styles on GNOME Wayland would only work with an extension. Say so in Settings rather than show a switch that does nothing.

### 2.14 Updater and packaging

- **Files:** `tauri.conf.json` (`bundle.targets: all`; Linux deb, rpm and AppImage settings from Handy); `Cargo.toml` (`tauri-plugin-updater` without its `zip` feature); `update_channel.rs` and the release workflow (which merges `windows-x86_64` and `windows-x86_64-nsis` into `latest-beta.json`); `.github/workflows/release.yml` (Windows only).
- **Linux plan:**
  - **Packages (decided, section 4):**
    - **The .deb is the main download.** The updater doesn't touch it: its users get new versions from the Releases page (an apt repository could come later).
    - An AppImage that updates itself through the Tauri updater, built with `bundleMediaFramework: false` and shipped with a third-party notices file for any LGPL libraries it bundles.
    - rpm can stay a build artifact without support.
  - **Build:** on Ubuntu 22.04, for the widest glibc compatibility. Handy's `build.yml` already has the 22.04 and 24.04 jobs.
  - **Updater artifacts:** Linux uses `.AppImage.tar.gz` plus `.sig`, which needs the updater's archive support. The `zip` feature was dropped because of zip 4 advisories. Check whether `.tar.gz` needs `zip`; if it does, use a zip release with the fixes before turning it back on.
  - **Manifests:** add `linux-x86_64` (and the `-appimage` key) to `latest.json` and `latest-beta.json`, and the merge step in the beta-manifest job.
  - Same updater key and signature check as Windows.
  - Rename the remaining Handy paths (`/usr/lib/Handy`) and the `.desktop` entry to Kusema.
  - `HANDY_DISABLE_UPDATER` stays for Nix.
  - Run the beta channel's "never install a stable over a beta" test again for Linux.
- **Difficulty:** medium.
- **Risks:**
  - AppImage bundles libraries: check what `linuxdeploy` still bundles with the media framework off, and list each LGPL one in the notices file (section 4).
  - Updating an AppImage that sits in a read-only folder.
  - The FUSE requirement for AppImage on Ubuntu 22.04+ (`libfuse2`).
  - Code signing: there's no Linux equivalent of Authenticode. The updater signature covers updates, and downloads rely on HTTPS plus published SHA-256 sums.

### 2.15 Smaller Windows-only pieces

| Piece                          | File and function                                                                                                                                                                              | Linux                                                                                                                                                                                                                                                                                                                           | Difficulty |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- |
| Tray left-click, taskbar theme | `lib.rs` tray builder; `tray.rs` `windows_taskbar_theme`                                                                                                                                       | Left-click opens the menu (existing `not(windows)` branch); theme from the GTK or freedesktop `color-scheme` setting. Stock GNOME needs the AppIndicator extension, so first-run setup should say so and `--no-tray` should stay usable                                                                                         | low        |
| Title bar colour               | `window_chrome.rs` `match_title_bar`                                                                                                                                                           | GTK draws the title bar; nothing to do                                                                                                                                                                                                                                                                                          | low        |
| WebView2 accelerator keys off  | `lib.rs` (`ICoreWebView2Settings3`)                                                                                                                                                            | WebKitGTK: check that F5 and Ctrl+R don't reload the app; block them in the frontend if they do                                                                                                                                                                                                                                 | low        |
| Vulkan implicit layers off     | `main.rs` (`VK_LOADER_LAYERS_DISABLE=~implicit~`)                                                                                                                                              | The same overlay-layer crashes happen on Linux (MangoHud, OBS vkcapture), so apply the same setting and opt-out                                                                                                                                                                                                                 | low        |
| Onboarding model check         | `lib.rs` (Windows block that checks for downloaded models)                                                                                                                                     | Check whether it's needed on Linux; probably not                                                                                                                                                                                                                                                                                | low        |
| Microphone privacy check       | `commands/audio.rs`                                                                                                                                                                            | None outside Flatpak (section 2.5)                                                                                                                                                                                                                                                                                              | low        |
| Send with Kutuma               | `meetings/kutuma.rs`: `WindowsUninstallRegistry` (Kutuma's uninstall key `{2F4B9AB7-37F7-4C43-AF6F-A4A0581E6183}_is1`, `InstallLocation`, HKCU then HKLM) and `ProcessLauncher` (Windows only) | Another `UninstallRegistry`-style lookup: find `kutuma` on `PATH`, or read `Exec=` from its `.desktop` entry (`~/.local/share/applications`, then `/usr/share/applications`). The launcher already passes the file as a separate argument with no shell, so it works unchanged. Until then Linux shows "Kutuma isn't installed" | low        |
| Isolated test runs             | `scripts/dev_isolated.py` (Windows only)                                                                                                                                                       | A Linux version: portable data folder, `HF_HOME`, `XDG_*` folders pointed into the test data, a separate D-Bus session (`dbus-run-session`) so the real Secret Service and notifications aren't touched, PipeWire null sinks as injected sources                                                                                | medium     |

### 2.16 Frontend

Already Windows-only in the UI, to widen once the backend exists:

- Voice editing and the glow settings (`GeneralSettings.tsx`, `isWindows`).
- The reliable-paste debug switch (`ReliablePaste.tsx`).
- The Windows microphone permission step (`usePermissions.ts`).

Linux branches already exist in `DesktopBar.tsx`, `TryIt.tsx`, `Demo.tsx`, `PasteMethod.tsx`, `HistorySettings.tsx` and `KusemaKeySettings.tsx`. New strings (Wayland limits, keyring warnings) go into all 26 languages.

### 2.17 The zbus advisory (release blocker)

- **What:** RUSTSEC-2026-0724, a D-Bus denial of service in zbus. zbus is Linux-only here and comes in through keyring (Secret Service), opener and single-instance. The Linux plan adds more users: ashpd (portals), atspi (voice editing), notify-rust (notifications).
- **State:** Cargo.lock has the fixed zbus 5.19.1, but RustSec lists only 6.9.0 as patched until advisory-db PR #3841 merges. So `src-tauri/.cargo/audit.toml` carries a temporary ignore (see `docs/releasing.md`, "Before the first Linux release").
- **Before any Linux build ships:**
  - Remove the ignore once RustSec lists 5.19.1.
  - Make sure `cargo audit` passes without it.
  - Make sure every new crate above resolves to zbus 5.19.1 or later, or 6.9.0 or later, and that none pulls in an older zbus 4 or 5 alongside (`cargo tree -i zbus --target x86_64-unknown-linux-gnu`).
  - Pick versions of ashpd, atspi and notify-rust that share one zbus.

## 3. SpeakoFlow ideas that apply

From `docs/reference/speakoflow-reuse-report.md`, section 3:

- **GNOME Wayland → XWayland switch** (their `main.rs`, `prefer_xwayland_for_overlay_on_gnome_wayland`). On GNOME Wayland, set `GDK_BACKEND=x11` before GTK starts, so the pill and glow can stay on top as X11 windows. This also brings back the X11 Kusema key, focus return and window screenshots for XWayland. Opt out with `KUSEMA_ALLOW_WAYLAND=1`.
  - **Verdict:** adapt. Decided: on by default on GNOME Wayland (section 4).
  - **Risk:** global keys and screenshots under XWayland only see other XWayland apps, not native Wayland ones, so test what still works.
- **Shortcut reach check** (their `shortcut/environment.rs`). Detects whether keys can reach Kusema at all (`WaylandX11Only`, `NoKeyboardAccess` with the missing group or udev rule). When they can't, it shows how to bind a desktop shortcut to `--toggle-transcription` on GNOME or KDE. Map it onto the Kusema key and the classic shortcut engines, so Settings and first-run setup say honestly what works.
  - **Verdict:** adapt.
- **Learn only:**
  - their evdev engine, as a design reference for the opt-in engine in section 2.1;
  - their packaging notes, especially that `xcap`'s PipeWire libraries don't build on Ubuntu 22.04, another reason to avoid it.
- If any of their code is copied or closely adapted, attribute it as the reuse report's section 1.5 says (file header, NOTICE, README, credits). Nothing on its "Don't take" list is used here (`xcap`, `vad-rs`, LAME, kokoro-js/phonemizer and the rest).

## 4. Decisions for the beta

All decided by the maintainer on 2026-12-29.

1. **LGPL and other copyleft libraries. Decided.**
   - The rule means no GPL or LGPL code copied into Kusema, and none linked statically.
   - Dynamically linking unmodified system libraries is fine: GTK, WebKitGTK, PipeWire, libpulse, ALSA.
   - **The .deb is the main Linux download.** It lists those libraries as dependencies and ships none of them.
   - **The AppImage stays, with `bundleMediaFramework: false`,** so GStreamer isn't bundled.
   - A third-party notices file for Linux lists every LGPL library the AppImage still bundles, with its version, licence and a link to its source. The file ships inside the AppImage and is published with each release.
   - Where there's a choice, prefer the PipeWire crate (MIT) over libpulse.
2. **The Kusema key on Wayland. Decided.**
   - By default, a chord through the GlobalShortcuts portal.
   - The evdev engine is an opt-in under Advanced. Its explanation says plainly that it lets programs running as the user read every keystroke on the computer.
   - The GNOME XWayland switch (section 3) is on by default on GNOME Wayland, with a `KUSEMA_ALLOW_WAYLAND=1` opt-out.
3. **Supported desktops for the beta. Decided.**
   - Supported: Ubuntu 24.04 GNOME (Wayland and X11), Linux Mint Cinnamon (X11) and Fedora KDE Plasma 6 (Wayland).
   - sway and everything else: "may work". Bug reports are welcome, but they don't block a release.
4. **Meetings with no Secret Service. Decided:** Meetings refuses to start and explains why in plain words. For example: "Meetings needs your desktop's keyring to protect recordings, and none is running." A passphrase option is deferred.
5. **System voices. Decided.**
   - The `espeak-ng` path is removed from Linux builds when the Linux work starts. It isn't removed now.
   - Linux offers Kokoro voices only, and Settings says spoken replies are in English only on Linux.

## 5. Recommended build order

Each step ships behind its platform interface and keeps Windows unchanged:

1. **Groundwork:**
   - `dev_isolated.py` for Linux;
   - Kusema names in packaging;
   - Ubuntu 22.04 and 24.04 build jobs in CI;
   - the zbus check;
   - the Linux third-party notices file and `bundleMediaFramework: false`.
     Without the isolated test setup nothing else can be tested.
2. **Admin policy file** (2.5) and **hardware probe** (2.7). Small, and setup depends on both.
3. **Built-in local AI** (2.8): runtime pins and mirror, `PR_SET_PDEATHSIG`, check-downloads entries. Then Smart setup works end to end.
4. **Notifications** (2.9) and **Kokoro-only voices** (2.10).
5. **Shortcut reach check** and the **GNOME XWayland switch** (section 3), then the **Kusema key on X11** and the **portal shortcuts on Wayland** (2.1). Dictation must feel right before the rest.
6. **Typing details** (2.2): focus return and idle time on X11, private clipboard hint, X11 reliable paste.
7. **Meetings:** the Secret Service key (2.4), then **PipeWire system audio** (2.6).
8. **Glow and pill** (2.11), **screenshots through the portal and X11** (2.12), **per-app styles on X11** (2.13).
9. **Voice editing through AT-SPI** (2.2), as a beta inside the beta.
10. **Updater and packaging** (2.14): AppImage updates, manifests, the release workflow. Then a full pass of the release checklist on each test machine.

A first usable beta is steps 1–5 plus step 10: dictation, setup, the built-in AI, voices and updates. Meetings (step 7) can follow in the next beta.

## 6. Test hardware

All tests follow the isolated testing rule: injected audio and test transcripts only, never a real microphone, system audio or personal data.

**For the beta (decided):**

| Machine                                                                                                           | Why                                                                                                                                                     |
| ----------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The maintainer's PC, Ubuntu 24.04 GNOME from a USB SSD or a dual boot, NVIDIA GTX 1650 (4 GB, proprietary driver) | Real hardware: GPU tier, Vulkan llama.cpp and speech models, Wayland and X11 sessions on the same machine, the XWayland switch, NVIDIA + Wayland quirks |
| VM: Linux Mint Cinnamon (X11)                                                                                     | Supported desktop: X11 Kusema key, Cinnamon's tray, X11 glow, screenshots and per-app styles                                                            |
| VM: Fedora KDE Plasma 6 (Wayland)                                                                                 | Supported desktop: portal shortcuts, layer-shell glow and pill, KWallet as Secret Service, KDE notifications                                            |
| VM sized for the low-end tier (8 GB, 4 threads)                                                                   | Basic tier, memory guard, disk-space limits                                                                                                             |
| VM: Ubuntu 22.04                                                                                                  | Oldest supported glibc, AppImage and FUSE, `.deb` install                                                                                               |

The VMs have no real GPU, so they test the CPU paths only. Every GPU result comes from the maintainer's PC.

**Later, from testers:**

- a machine with an AMD GPU (Mesa RADV), as the second GPU vendor;
- an Intel-only laptop on battery: Standard tier, CPU llama.cpp, battery detection, shared memory treated as "no GPU";
- optionally ARM64, if an ARM64 beta is wanted.

sway and other desktops are "may work". Test them when a tester offers.

Devices to test on the maintainer's PC (VMs get injected sources only):

- a USB headset;
- Bluetooth headphones, to test profile switching during meetings;
- built-in speakers, for the echo case.
