# Releasing Kusema

Kusema updates itself from GitHub Releases. Installed copies check
`https://github.com/neulinc/kusema/releases/latest/download/latest.json`; pushing
a tag like `v0.2.0` runs [`.github/workflows/release.yml`](../.github/workflows/release.yml),
which builds the Windows x64 installers, signs the update files and publishes
the release. Windows only for now.

## Two different kinds of signing

- **Updater signing (we have this).** A minisign key pair made by
  `bun tauri signer generate`. The public key is in `src-tauri/tauri.conf.json`;
  the app refuses any update not signed by the matching private key. This
  protects users from fake updates. It does nothing for Windows' own warnings.
- **Windows code signing / Authenticode (we don't have this yet).** A
  certificate from a certificate authority (or Azure Trusted Signing) that
  signs the `.exe`/`.msi` themselves. Without it, Windows SmartScreen shows
  "Windows protected your PC" on first install (testers click **More info →
  Run anyway**). Needed before selling; see "Launch gate" in the build plan.

## One-time setup

### 1. Generate the updater key

In PowerShell, outside the repo:

```powershell
bun tauri signer generate -w "$env:USERPROFILE\.tauri\kusema-updater.key"
```

Choose a strong password when asked. This writes
`kusema-updater.key` (private, password-protected) and `kusema-updater.key.pub`
(public).

- **Never commit the private key or the password.** `.tauri` is outside the
  repo, so `git` can't pick it up.
- Save the private key file's contents **and** the password in your password
  manager. If either is lost, existing installs can never be updated again;
  everyone would have to reinstall a build with a new key by hand.
- Put the contents of `kusema-updater.key.pub` in `plugins.updater.pubkey` in
  `src-tauri/tauri.conf.json`. The public key is safe to commit.

### 2. Add the GitHub Actions secrets

On GitHub: **neulinc/kusema → Settings → Secrets and variables → Actions →
New repository secret**:

| Name                                 | Value                                     |
| ------------------------------------ | ----------------------------------------- |
| `TAURI_SIGNING_PRIVATE_KEY`          | the full contents of `kusema-updater.key` |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | the password                              |

### 3. Turn on GitHub Actions for the repo

GitHub disables workflows on forks until you enable them: **Actions tab → "I
understand my workflows, go ahead and enable them"**. Then in **Settings →
Actions → General → Workflow permissions**, choose **Read and write
permissions** so the workflow can create releases.

The repo must stay **public**: the app downloads `latest.json` and the
installers without logging in. If it ever goes private, move releases to a
public host (a releases-only public repo, or Cloudflare R2) and change the
endpoint in `tauri.conf.json`.

## Every release

1. **Pick the version** (e.g. `0.2.1`) and set it in all three files:
   - `src-tauri/tauri.conf.json` → `"version"`
   - `src-tauri/Cargo.toml` → `version` under `[package]` (then run
     `cargo check` in `src-tauri` so `Cargo.lock` updates)
   - `package.json` → `"version"`
2. **Write release notes** in `src/content/release-notes/<version>.md`: a few
   short, user-facing lines. Users see them once in the app after updating
   ("What's new"), and the workflow uses the same file as the GitHub Release
   text. The workflow fails if the file is missing.
3. **Check:** `bun run check` (see [Checks and CI](#checks-and-ci) below). It
   includes `bun run check:release-build`, a compile of the release profile
   with the release build's features (`cargo check --release --features
tauri/custom-protocol`): code that only exists in debug builds (behind
   `#[cfg(debug_assertions)]`) compiles in every test but breaks the release. If
   `credits --check` fails, run `bun run credits` and commit the result.
   **Security advisories:** run `cargo audit` in `src-tauri` (install once
   with `cargo install cargo-audit --locked`); the release workflow runs it too
   and stops on a failure, and the **dependency advisories** workflow runs it
   weekly. Kusema compiles in OpenSSL and SQLCipher (for the encrypted meetings
   database), so an advisory against `openssl`, `openssl-src`, `openssl-sys`,
   `libsqlite3-sys` or `sqlcipher-src` means updating before releasing:
   `cargo update -p openssl-src` (or `-p rusqlite` for SQLCipher), then
   `cargo test`, then `bun run credits` so the notices show the new version
   (OpenSSL's and SQLCipher's versions are in About → Credits). For an
   advisory that doesn't apply, add it to `src-tauri/.cargo/audit.toml` with
   the reason.
4. **Commit and push main, without the tag:**

   ```powershell
   git commit -am "Release 0.2.1"
   git push origin main
   ```

5. **Wait for every workflow on that commit to pass** (test, code quality,
   nix build check and the rest; `gh run list -R neulinc/kusema`), and only
   then **tag and push the tag on its own**:

   ```powershell
   git tag v0.2.1
   git push origin v0.2.1
   ```

   Never push a tag together with main, and never tag a commit whose
   workflows haven't all passed. The tag must be `v` + the version in
   `tauri.conf.json`, or the release workflow stops before building.

6. **Watch the release run** in the Actions tab (~30–40 min). It creates a
   draft release, builds and uploads, and publishes the release only once
   `latest.json`, the installers and their `.sig` files are all there. If it
   fails, the draft stays unpublished and users see nothing. **Don't delete,
   move or re-push the tag without the maintainer's OK**: report the failure
   first, then (once agreed) delete the draft and the tag
   (`git push --delete origin v0.2.1`), fix, and go through steps 4–5 again.
7. **Verify the release** on GitHub: it's marked **Latest**, and has
   `Kusema_<version>_x64-setup.exe`, `Kusema_<version>_x64_en-US.msi`, their
   `.sig` files and `latest.json`. Open
   <https://github.com/neulinc/kusema/releases/latest/download/latest.json> and
   check it shows the new version.
8. **Test the update** on a machine (or VM) with the previous version: the
   footer shows "Update available" (or use **Check for Updates…** in the tray);
   install it; Kusema restarts on the new version with settings, models,
   Kokoro voices and the API key still there, and shows the release notes.

## Betas

Betas are for users who turn on **Get beta updates** (Settings → About). Aim
to ship a beta about a week before the stable release that follows it; nothing
enforces that.

**Versions.** A beta is a semver pre-release of the stable version it leads
to: `0.6.0-beta.1`, `0.6.0-beta.2`, …, then `0.6.0`. Semver puts
`0.6.0-beta.N` after `0.5.x` and before `0.6.0`, so beta users move onto
`0.6.0` when it ships. Use `beta.N` with a number (`beta.10` sorts after
`beta.9`).

**Tagging a beta.** The same steps as [Every release](#every-release), with
the pre-release version in all three files and its own release notes
(`src/content/release-notes/0.6.0-beta.1.md`; start the notes with "Beta"):

```powershell
git commit -am "Release 0.6.0-beta.1"
git push origin main
# wait until every workflow on this commit has passed, then:
git tag v0.6.0-beta.1
git push origin v0.6.0-beta.1
```

**What the workflow publishes for a beta.** It sees the `-` in the version and:

- builds the **NSIS installer only** (`--bundles nsis`, from `build.yml`): MSI
  accepts numeric versions only. Stable releases keep both.
- publishes a GitHub **pre-release**, never marked Latest, so
  `releases/latest/download/latest.json` (what stable users read) is untouched.
- requires `latest.json`, the setup `.exe` and its `.sig` before publishing (no
  MSI).
- signs the update with the same updater key as stable releases.

**How `latest-beta.json` stays current.** Beta users read

<https://github.com/neulinc/kusema/releases/download/updater-beta/latest-beta.json>

an asset on a fixed pre-release called `updater-beta` (the workflow creates it
the first time). After **every** release, beta or stable, the
`update-beta-manifest` job takes that release's `latest.json` and replaces
`latest-beta.json` with it only if its version is newer than the one
`latest-beta.json` names (`scripts/ci/beta-manifest.ts`, tested by
`bun run test:frontend`). So:

- a new beta replaces an older beta or stable;
- a stable release replaces the betas before it, so beta users are never left
  on an old beta;
- a stable patch for an older line (say `0.5.8` while `0.6.0-beta.2` is out)
  leaves it alone, so beta users don't go backwards.

Copied from a stable release, the manifest's plain Windows entry is pointed at
the NSIS installer and the MSI entry dropped: MSI installs can't use the beta
channel (it would install a second copy), so beta users are all on NSIS.

**Promoting to stable.** When the beta is ready, release the plain version
(`0.6.0`) as in [Every release](#every-release). It becomes Latest for stable
users and, being newer than every `0.6.0-beta.N`, also replaces
`latest-beta.json`.

**Checking it.** After a beta release: the release is marked Pre-release (not
Latest), `releases/latest/download/latest.json` still names the last stable,
and `latest-beta.json` names the beta. If the job failed, re-run it from the
Actions tab; it's safe to run twice.

**Turning beta updates off** keeps a beta install where it is (Kusema only
offers newer versions) until a stable release passes it, then updates to that.
The `DisableBetaUpdates` admin policy hides the switch (see
[it-admin.md](it-admin.md)).

## Checks and CI

Every push to `main` runs the workflows in `.github/workflows/`. The local
commands run the same steps, so run them before pushing:

| Workflow                          | Runs on          | Local command                 | What it runs                                                                                                                                                       |
| --------------------------------- | ---------------- | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `code quality` (code-quality.yml) | Ubuntu           | `bun run check:quality`       | `check:translations`, `check:model-languages`, `check:catalog`, `test:keyboard`, `lint`, `format:check`, in the workflow's order                                   |
| `test` (test.yml)                 | **Ubuntu 24.04** | `bun run test:rust`           | `cargo test` in `src-tauri`                                                                                                                                        |
| `test` (test.yml), second step    | **Ubuntu 24.04** | `bun run check:release-build` | `cargo check --release --locked --features tauri/custom-protocol`: the release build's profile and features, so debug-only code fails here, not in the release run |
| (not in CI)                       |                  | `bun run test:frontend`       | every standalone `src/**/*.test.ts`                                                                                                                                |

`bun run check` runs all of them, plus `credits --check`.

**The Rust tests run on Linux in CI, and on Windows here.** A test that passes
here can still fail there, so keep tests independent of the platform:

- Code that only exists on Windows (`windows` crate calls, UI Automation, the
  keyboard hook) goes behind `#[cfg(target_os = "windows")]`, with a stub
  elsewhere, and so do tests that need it.
- Logic that differs by platform takes the platform as a parameter, so both
  sides are tested everywhere (`app_styles::normalize_for(name, windows)`:
  `.exe` on Windows only). A test expecting `notepad.exe` without that is
  Windows-only by accident.
- To run the Linux tests yourself before pushing, use WSL (Ubuntu): install
  the packages listed in `test.yml` and Rust, then run `cargo test` in
  `src-tauri` with `CARGO_TARGET_DIR` inside the Linux file system (building
  from `/mnt/d` is slow). Not needed for every change, but worth it for
  anything touching `cfg(target_os)` code.

**Downloads, before every release.** The release workflow's first job,
`check-downloads`, lists every file the app can download (catalog models at
their pinned revisions, Kusema's mirrors, the language detector, the legacy
Whisper and Breeze files, and Kokoro's ONNX Runtime for every platform, model, voices and
dictionaries) from the code itself (`src-tauri/src/download_manifest.rs`), and
checks that each URL answers 200 with the pinned size and SHA-256 (Hugging Face
files from the Hub's own record of them, the rest downloaded and hashed). If
any doesn't, no release is created. Run it yourself before tagging:

```bash
cd src-tauri && KUSEMA_DOWNLOAD_MANIFEST=../manifest.json cargo test --lib download_manifest::writes_the_manifest -- --ignored
cd .. && python scripts/check_downloads.py manifest.json
```

A file that moved upstream (as ONNX Runtime's GitHub release zips did in
November 2026) is fixed by pinning a new source and mirroring it to the
`kusema` organization on Hugging Face (`scripts/kusema_mirror.py`), never by
resolving "latest".

**When CI fails:** the run's log has the failing test or check
(`gh run view <id> -R neulinc/kusema --log-failed`; `-R` matters, since the
clone also has Handy's repo as a remote). Fix the cause; never weaken a check
to make it pass. The `check:model-languages` script checks only the models
Kusema offers, as the language picker does (`src/lib/models/removed.ts`).

## Pre-release test checklist

Automated tests use fake audio and stand-in AI servers, so run these by hand on
an installed build, with a real microphone, before tagging. Use a clean Windows
account or VM for the first item.

- [ ] **Fresh setup timing:** with a stopwatch, from opening Kusema to the first
      sentence in the practice box. Target: under two minutes, not counting a
      slow model download (note the download time separately).
- [ ] **Microphone meter:** the bar moves when you speak, and "Kusema can hear
      you" appears.
- [ ] **Dictation in Word, normal:** hold the key, speak, let go. The text lands
      at the cursor.
- [ ] **Dictation in Word, continuous:** start, speak several sentences with
      pauses, say "new paragraph" and "scratch that", stop. Check the text and
      the History entry.
- [ ] **Spoken punctuation:** "comma", "period", "question mark", "open quote"
      and "close quote" become marks. "The limitations period expired" keeps its
      words.
- [ ] **AI cleanup with a real model:** dictate something with a correction
      ("Tuesday, no, Wednesday") and a few specifics. It fixes the correction and
      **never adds facts**: no names, dates or figures you didn't say.
- [ ] **Ask Kusema:** ask a question by voice. The answer is shown and spoken, and
      the checklist on the General page ticks.
- [ ] **Ask about my screen:** the card shows only the chosen window. Cancel sends
      nothing; Send gets an answer about that window.
- [ ] **Privileged mode:** with it on, cloud AI is refused and says so, a local
      model still works, and dictation still works.
- [ ] **Privacy ledger:** each request above is listed on the Privacy page with
      the right destination, and blocked ones show as blocked.
- [ ] **Startup entry:** with "Start Kusema when I sign in" on, the Kusema entry
      under Startup apps (or `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`)
      points at the installed app, in `AppData\Local\Kusema`, not a dev build.

### Before the first Linux release (blockers)

Kusema ships for Windows only today; a Linux beta is planned right after
v0.6.0 (plan and decisions: `docs/portability-report.md`). Before any Linux
build ships:

- [ ] **zbus, RUSTSEC-2026-0724** (D-Bus denial of service; zbus comes in
      through keyring, opener and single-instance). Cargo.lock has the fixed
      5.19.1. Remove the temporary ignore in `src-tauri/.cargo/audit.toml`
      once RustSec lists 5.19.1 as patched, and make sure `cargo audit` passes
      without it and that zbus in Cargo.lock is still 5.19.1 or later (or
      6.9.0 or later).
- [ ] **Licences:** no GPL or LGPL code copied into Kusema or linked
      statically; system libraries (GTK, WebKitGTK, PipeWire, libpulse, ALSA)
      only linked dynamically and unmodified.
- [ ] **Packages:** the .deb is the main download. The AppImage is built with
      `bundleMediaFramework: false`, and its third-party notices file lists
      every LGPL library it bundles, with version, licence and source link.
- [ ] **No espeak-ng:** the `espeak-ng` voice path is gone from Linux builds;
      Settings says spoken replies are English only on Linux.
- [ ] **Meetings without a Secret Service** refuses to start with a plain
      explanation, and never stores the key unprotected.
- [ ] **Supported desktops pass the checklist:** Ubuntu 24.04 GNOME (Wayland
      and X11), Linux Mint Cinnamon (X11), Fedora KDE Plasma 6 (Wayland).

## Testers on 0.1.0

0.1.0 shipped with the updater turned off, so testers on it must install 0.2.0
(or later) **once** by hand from the Releases page. Every version after that
updates itself.

## Building locally

`bun run tauri build` makes updater files too, so it needs the private key.
`TAURI_SIGNING_PRIVATE_KEY` takes either the key's contents or its path
(`TAURI_SIGNING_PRIVATE_KEY_PATH` is ignored by this Tauri CLI):

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = "$env:USERPROFILE\.tauri\kusema-updater.key"
$p = Read-Host "Updater key password" -AsSecureString
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = [Runtime.InteropServices.Marshal]::PtrToStringAuto([Runtime.InteropServices.Marshal]::SecureStringToBSTR($p))
bun run tauri build
```

The installers and `.sig` files land in `src-tauri/target/release/bundle/nsis`
and `…/msi`. Close the PowerShell window afterwards so the password doesn't stay
in the session.

For a quick local build without the key, skip signing:

```powershell
bun run tauri build --no-sign
```

This makes the installers without `.sig` files; the app still checks for
updates normally.

## Notes

- Portable installs (`/PORTABLE`) still detect updates but can't install them
  in place; they open the matching installer from the release instead.
- Setting `HANDY_DISABLE_UPDATER=1` turns update checks off entirely (inherited
  from Handy).
- Handy's other build workflows (`main-build.yml`, `build-test.yml`,
  `pr-test-build.yml`) are manual only and build every platform; their macOS
  legs need Apple secrets we don't have. `release.yml` is ours: keep it when
  merging from upstream.
