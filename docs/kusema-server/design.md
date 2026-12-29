# Kusema Server: design (draft)

**Status:** draft for review, 2026-12-29. Nothing here is built.

Kusema Server is a separate future project, in its own repository (`neulinc/kusema-server`). Work on it starts after the v0.6.0 Windows launch and the Linux beta. The scope comes from the build plan's "Kusema Server" section. The app–server contract is in [api.md](api.md). Decisions still open are in section 15.

## 1. What it is

Kusema Server is one server for a firm. The Kusema apps on the firm's computers use it instead of each computer running large models or reaching cloud AI on its own.

**First version:**

1. **Shared large models.** Every computer gets full meeting notes, questions and the correction pass. The planned default model is **Qwen3.6 35B-A3B**, already pinned and mirrored at `kusema/Qwen3.6-35B-A3B-GGUF`.
2. **Heavy transcription, opt-in.** The meetings accuracy pass runs on the server when the user or IT chooses it. Diarization comes later.
3. **Firm-wide knowledge base** with per-matter permissions: the shared index from KB3.
4. **Private SearXNG** for web searches that stay under the firm's control.
5. **Model and update cache with IT-approved rollout.** Computers download models and app updates from the server, and only versions IT has approved.
6. **Central settings and policies** set on a web page and delivered to the apps as policies.

**Later:**

- encrypted meeting backup;
- central API keys with spending caps;
- a firm-wide privacy report;
- a Clio and MyCase hub;
- a usage dashboard;
- a dictation-review workflow;
- a phone companion app.

**Principles:**

- **The app keeps working without a server.** The server makes Kusema better; it never becomes a requirement.
- **Dictation is always transcribed on the computer.**
- **Nothing goes to the cloud quietly.** The server is an approved destination, not a route around the user's choices: offline fallback never goes to the cloud on its own (section 8).
- **Every request is visible.** It's labelled in the user's privacy ledger, and the server records it in its audit log.
- **No compliance claims.** Notes and answers stay drafts for the professional to review, as in the app.

## 2. Architecture

```
 Firm's computers (Kusema app)                 Kusema Server (one Linux machine)
 ┌──────────────────────────────┐   TLS 1.3   ┌─────────────────────────────────────────────┐
 │ dictation: local, always     │   + device  │  Gateway (API, sign-in, policy, audit)      │
 │ network gate ──────────────────certificate─▶   ├── AI: llama-server, one per model       │
 │ privacy ledger               │   + user    │   ├── Transcription workers (accuracy pass) │
 │ local fallback model         │   token     │   ├── Knowledge base (index + documents)    │
 │ offline queue (encrypted)    │             │   ├── SearXNG (search only)                 │
 └──────────────────────────────┘             │   ├── Model and update cache                │
                                              │   └── Admin web page                         │
                                              │  Storage: encrypted (disk + per-matter keys)│
                                              └─────────────────────────────────────────────┘
```

- **Operating system:** Linux, on Ubuntu Server LTS as the reference. Two ways to ship it (open decision D5):
  - **Docker Compose bundle:** for firms or IT providers who already run a server. It runs the same containers as the appliance.
  - **Appliance image:** a ready-made disk image for a dedicated machine or a VM, with updates handled by Kusema Server itself.
- **Language:** Rust for the gateway and workers, so they can share code with the app: the network policy rules, the ledger categories, the notes pipeline and transcribe-cpp.
- **Processes:** each component is its own process (container), so a crash in one model doesn't take down sign-in or the cache. The gateway supervises the model processes the way the app supervises `llama-server` today.

## 3. Components

| Component                  | What it does                                                                                                                                                                                                                          | Built on                                                                                               |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| **Gateway**                | Ends TLS, checks the device certificate and user token, applies policy, routes requests and writes the audit log. Serves the API and the admin page. Queues work by priority: questions first, then notes, then transcription jobs    | Rust (axum, rustls)                                                                                    |
| **AI service**             | Runs one `llama-server` per approved model with a fixed number of parallel slots. Gives an OpenAI-compatible API to the gateway only. Loads models with `--no-repack`. A memory guard like the app's refuses to load what doesn't fit | llama.cpp (MIT), the same pinned builds as the app                                                     |
| **Transcription workers**  | Run accuracy-pass jobs (Whisper large-v3-turbo, the model the app already uses for the pass) on uploaded meeting audio, on the GPU when there is one                                                                                  | transcribe-cpp                                                                                         |
| **Knowledge base**         | Takes in documents per matter, extracts text, builds the full-text and embedding index, answers searches with citations, and enforces per-matter permissions on every read                                                            | PostgreSQL (PostgreSQL License) with pgvector (PostgreSQL License); extraction as in the app's KB1–KB2 |
| **Search**                 | A private SearXNG instance. The gateway is its only client, so search needs sign-in like everything else                                                                                                                              | SearXNG (AGPL-3.0, run unmodified as its own container; licence question in D2)                        |
| **Model and update cache** | Downloads approved models from Neulinc's mirror and approved app updates from Neulinc's release feed, checks them, and serves them to the apps                                                                                        | Content-addressed file store (by SHA-256)                                                              |
| **Admin web page**         | Enrol devices, manage users and groups, matters and their permissions, policies, model and update approval, audit log viewer, health                                                                                                  | Served by the gateway; the same sign-in as the apps, with an admin role                                |

## 4. Finding the server, enrolling, and signing in

Kusema separates the **device**, which proves which computer this is, from the **user**, who proves which person is at it. Both are needed for every request except discovery and health.

### 4.1 Finding the server

The app looks for the server in this order:

1. **`OrganizationServerUrl` policy:** the name already reserved in the app, read from the registry on Windows or from `/etc/kusema/policy.json` on Linux. This is the main way: Intune or Group Policy delivers the address, an enrollment token and the server's key fingerprint together (`OrganizationServerEnrollToken` and `OrganizationServerKeyPin`, proposed here; reserve them in `web/admin.rs` beside `OrganizationServerUrl` when this design is approved).
2. **Entered by hand** in Settings, with an enrollment code from IT.
3. **Suggested on the office network** through DNS-SD (`_kusema._tcp`). It only suggests. It never connects to a server automatically, because anyone on the network can announce one.

Before enrolling, the app reads `/.well-known/kusema-server`, which gives the name, API versions and key fingerprint. It shows the server's name and fingerprint unless the policy already pins them.

### 4.2 Enrolling a device

1. IT creates an enrollment token on the admin page. It can be one per device, or one for a group that's limited in uses and time.
2. The app creates a key pair that stays on the computer:
   - **Windows:** a non-exportable CNG key, in the TPM through the Platform Crypto Provider when there is one.
   - **Linux:** the Secret Service.
   - **macOS (later):** the Keychain.
3. The app sends the token and a certificate request. The server returns a **device certificate**, signed by the server's own device CA, and the server's key pin.
4. From then on, every connection uses **mutual TLS**: the app presents its device certificate and checks the server's key against the pin. A rogue server on the office network can't pretend to be the firm's.
5. IT can see and revoke devices on the admin page. A revoked device gets `device_revoked` and drops back to local-only mode, with a plain message.

### 4.3 Signing in each user

- **Microsoft accounts (Entra ID) is the preferred method** (open decision D3).
  - OpenID Connect, authorization code with PKCE, in the system browser with a loopback redirect, so the app never sees the password.
  - Most law and healthcare offices already have Microsoft 365, and Entra applies their MFA and conditional-access rules.
  - Entra groups can drive matter permissions (section 10).
- **Local accounts on the server**, for firms without Microsoft 365: username, password and a TOTP second factor, managed on the admin page.
- **Tokens:**
  - The server issues a short-lived access token (15 minutes) and a refresh token (default 30 days, set by policy).
  - Both are bound to the device certificate, so a token copied to another computer doesn't work.
  - The refresh token is kept in the OS keychain, like API keys.
- Signing out, or IT disabling the user, ends the session on the next request.
- **Several users on one computer** (a shared front-desk machine): each Windows or Linux account signs in separately, and the device certificate is per computer.

## 5. Encryption

### 5.1 In transit

- TLS 1.3 only, with mutual TLS (section 4.2).
- **The server's certificate:**
  - From the firm's internal CA, or ACME (Let's Encrypt) when the server has a public DNS name.
  - Or a self-signed certificate: the app trusts it through the key pin from enrollment, not through the system's CA store.
- **Away from the office** (open decision D6), one of:
  - the firm's VPN, which needs no change to the server;
  - a public address with mutual TLS. Unenrolled devices are refused before any API code runs.

### 5.2 At rest

- **Whole disk:** LUKS on the appliance image. The Docker bundle requires an encrypted volume and checks for one at start.
- **Server master key:** unlocked at boot (open decision D7), either:
  - by the TPM (systemd-cryptenroll, unattended reboot); or
  - by a passphrase entered on the admin console (more control, but a reboot needs a person).
- **Per-matter keys:**
  - Each matter's documents, index and extracted text are encrypted with their own data key, wrapped by the master key.
  - Deleting a matter destroys its key, so backups of that matter become unreadable too.
- **Transcription audio:**
  - Encrypted with a key for that one job.
  - Deleted as soon as the app has fetched the result, or after 24 hours (policy), whichever comes first.
  - The audio itself is never kept, never indexed and never backed up.
- **AI requests and answers aren't stored.** The server keeps only the audit record (section 6). Logs never contain prompts, transcripts or documents.

## 6. Audit log

- **One record per request:** when, user, device, endpoint, purpose (the same purpose names as the app's ledger), matter, model, bytes in and out, result and duration.
- **No content.** There's no column for it, the same rule as the app's ledger.
- **Admin actions are recorded too:** policy changes, approvals, user and device changes, matter permission changes, viewing the audit log.
- **Tamper evidence:** records are append-only and hash-chained (each record includes the hash of the one before), and a daily digest is signed. Editing or deleting a record breaks the chain, and the admin page shows that.
- **Retention:** default 1 year, set by policy. Export to syslog or a SIEM, and download as CSV from the admin page.
- **Users can see their own records** in the app, next to their ledger, so they can check what the firm's server recorded about them.

## 7. What goes to the server and what stays local

| Feature                                 | With a server                                                                                                                                          | Notes                                                                                      |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------ |
| **Dictation transcription**             | **Always local**                                                                                                                                       | Speed and privacy. The speech model stays on the computer, and setup still downloads it    |
| Live meeting transcript                 | Local                                                                                                                                                  | Same as dictation                                                                          |
| Meeting accuracy pass                   | **Server, opt-in** (the user, or IT by policy); otherwise local or off as today                                                                        | The only feature that sends **audio**. Labelled as such in the ledger (section 9)          |
| Meeting notes, titles, follow-up emails | Server (full notes with the 35B)                                                                                                                       | Instead of extract-mode notes from a small local model                                     |
| Questions about a meeting               | Server                                                                                                                                                 |                                                                                            |
| Correction pass                         | Server                                                                                                                                                 |                                                                                            |
| AI cleanup of dictation                 | **Local by default.** The server only if policy allows it and the server's measured answer time is within the app's 3-second limit (`FAST_CLEANUP_MS`) | Cleanup runs on every dictation, so a slow or busy server would hold up typing             |
| Ask Kusema, voice editing               | Server (or local, by policy)                                                                                                                           |                                                                                            |
| Ask about my screen                     | Server, only if its model takes images; otherwise as configured today                                                                                  | The 35B reads text only. A vision model on the server is a later option                    |
| Knowledge base                          | Firm matters: server. The user's own local index: local                                                                                                | Firm documents never sync to computers in bulk; only the passages an answer cites are sent |
| Web search                              | Server's SearXNG                                                                                                                                       | Links the user asks Kusema to read are still fetched by the app, as today                  |
| Model and app downloads                 | Server cache                                                                                                                                           | The public mirror only if policy allows it                                                 |
| Spoken replies                          | Local (Windows voices, Kokoro)                                                                                                                         |                                                                                            |

The server becomes one more option in the app's existing provider and routing code: the `kusema_server` provider, plus a setup option ranked first in `setup::smart::recommend`, as `smart-setup-design.md` section 2a already plans.

## 8. Offline and out of the office

The app checks the server with a cheap health call before work that needs it, and caches the result for 30 seconds. When the server can't be reached, each feature behaves like this:

| Feature                              | Fallback                                                                                                                                                                        |
| ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Dictation, live transcript           | Unaffected (local)                                                                                                                                                              |
| AI cleanup                           | Local built-in model if installed and fast enough; otherwise plain dictation, with a one-time note                                                                              |
| Meeting notes, questions, correction | **Queued** in the encrypted meetings database and done when the server is back. Or, if the user asks, done now with the local model, with a label saying they're simpler drafts |
| Accuracy pass (server opt-in)        | Queued; the audio stays encrypted on the computer until it's uploaded                                                                                                           |
| Firm knowledge base                  | Unavailable, with a plain message; the local index still works                                                                                                                  |
| Web search                           | Unavailable, unless policy names another search (the user's Brave key or another SearXNG)                                                                                       |
| Downloads and updates                | Wait for the server, unless policy allows the public mirror                                                                                                                     |

**Never silently to the cloud.**

- If a user has also set up a cloud AI, the app **asks each time** before sending anything there in place of the server: "Your firm's server isn't reachable. Send this to Anthropic instead?"
- Policy can forbid cloud fallback entirely (`ServerCloudFallback = 0`, the default when a server is set).
- Queued work shows on the Meetings page with "Waiting for your firm's server", and can be cancelled.

## 9. The privacy ledger

The ledger in the app (`network/ledger.rs`) gets one new destination type and one new data kind:

- **Destination:** each server request is listed as **"Your firm's server (name)"**, a separate kind from "cloud" and "this computer", with the server's name from enrollment. The Privacy page counts server requests separately from cloud ones.
- **New data kind `audio`:**
  - Today the ledger has no audio kind, and the Privacy page shows 0 bytes of audio sent, because no code path can send audio. Server transcription changes that, so the Privacy page must say so plainly: "Audio sent to the cloud: 0 bytes. Audio sent to your firm's server: 120 MB (accuracy pass, 3 meetings)."
  - Without the opt-in, no code path can send audio. A test checks that only the transcription-job upload can produce `audio`, the same way a test already checks that no HTTP client exists outside `network`.
- **New purposes:**
  - `transcription_job`;
  - `kb_search` and `kb_answer`;
  - `policy_sync`;
  - `enrollment`, with no content.
    The existing purposes (`meeting_notes`, `assistant_question` and the rest) keep their names, so the server's audit log and the app's ledger use the same words.
- **Matching records:** each request carries a request id that both the ledger and the server's audit record store, so the two can be matched.

## 10. The firm knowledge base and permissions

- **Matters** are the unit of permission. A matter has an owner, members (users or groups) and a level for each member: read, or read and add.
- **Groups** come from Entra ID when Microsoft sign-in is used, or are managed on the admin page. A Clio or MyCase source is "later".
- **Enforced on the server, on every request:** search, answer, opening a document. A search never returns, counts or hints at a passage from a matter the user can't read, and answers cite only passages the user can read.
- **The app sends the matter** it's working in (for example, from the meeting's matter field) with each request, and the server checks it. A user can ask across all the matters they can read.
- **Ethical walls:** a matter can exclude named users or groups, which overrides any group that would include them.
- **Every read is audited:** each document opened and each passage returned to an answer.

## 11. Privileged mode and the firm's own server

Today Privileged mode refuses all cloud AI, with an option to allow the local network (`privileged_allow_lan`). With a server:

- **A firm-approved "own server" setting** (`ServerAllowedInPrivileged`, policy only; users can't turn it on) lets Privileged mode use the enrolled server.
  - The server is recognized by its pinned key, not by its address, so it works over a VPN or a public address. Another LAN address isn't allowed just because it's local.
- **Requests made in Privileged mode** carry `Kusema-Privileged: 1`.
  - The server must never pass such a request to anything outside itself (no cloud provider, even when central API keys exist later). If it can't serve the request locally, it refuses with `privileged_refused`, and the audit log records the refusal.
  - The server states in its capabilities whether it can forward to the cloud at all. In the first version it can't.
- **Without the policy,** Privileged mode treats the server like any other non-local destination and refuses it. The user sees why, and that IT can change it.

## 12. Updates and models

- **Models:**
  - IT approves models from Neulinc's catalog on the admin page: the same pinned list as the app, with SHA-256, size and revision.
  - The server downloads them from `huggingface.co/kusema`, checks them, and serves them.
  - The app checks every file against its own pinned hashes, so a server can only serve the files Kusema already trusts, never different ones.
- **App updates:**
  - The server mirrors Neulinc's release feed (`latest.json`, `latest-beta.json`, installers and `.sig` files).
  - It serves only versions IT approved: for everyone, or first to a pilot group (rollout rings).
  - The app still checks the updater signature with the key built into it, so the server can hold an update back but can't change one.
  - The Tauri updater can't go back to an older version, so "roll back" means stopping a rollout, not reverting computers that already updated. The admin page says so before approval.
- **Server updates:** the appliance updates itself from Neulinc's signed repository on a schedule IT sets. Docker users pull new images. Server and app versions move independently (api.md, section 1).
- **IT can refuse old apps:** the minimum app version the server accepts is a policy. Older apps get `app_too_old` with a link to update.

## 13. Hardware tiers

Benchmark finding (`docs/smart-setup-benchmark.md`): Qwen3.6 35B-A3B needs its 20.5 GB file held in memory, so **32 GB of RAM at the very least**. On a CPU it writes about 12 tokens a second, for one request at a time.

| Tier                           | For                                 | Hardware                                                                                                                         | What it gives                                                                                                                                                                             |
| ------------------------------ | ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Minimum (trial)**            | 2–5 people, notes in the background | 32 GB RAM, 8 cores, no GPU, 1 TB SSD                                                                                             | The 35B on the CPU, one request at a time. Notes for a 1-hour meeting in several minutes (it runs at roughly the 4B's speed on a CPU). No server transcription. Questions wait their turn |
| **Recommended (small office)** | 5–20 people                         | **64 GB RAM or more, plus a GPU with 24 GB of memory** (for example, an RTX 4090 or RTX A5000 class card), 8–16 cores, 2 TB NVMe | The 35B on the GPU with a few parallel slots: questions in seconds, notes in about a minute. Accuracy pass on the GPU. Room for the knowledge base index                                  |
| **Larger office**              | 20–50 people                        | 128 GB RAM, 48 GB of GPU memory (one large card or two), 16+ cores, 4 TB NVMe                                                    | More parallel slots, transcription alongside AI without slowing it, a vision model for screen questions                                                                                   |

These figures are estimates until Kusema Server's own benchmark runs on each tier, with the same test transcripts as the app's benchmark. The memory guard and the queue keep a smaller server slow, never failing. Open decision D1 covers which hardware Neulinc recommends or sells.

## 14. Testing

- **Contract tests:** the API in [api.md](api.md) becomes an OpenAPI file in this repository. The app's tests run against a mock server built from it; the server's tests check its own responses against the same file. Neither side can change the contract without the other noticing.
- **Isolation:** the testing rule carries over. Server tests use test transcripts, injected audio and made-up matters only, never real client data.
- **Security tests before the first release:**
  - enrolment with a stolen token;
  - a revoked device;
  - a token copied to another device;
  - a cross-matter search;
  - a Privileged request that the server would have to forward;
  - a rogue server answering DNS-SD;
  - audit chain tampering.

## 15. Open decisions

| #      | Decision                         | Options                                                                                                                                                                      | Notes                                                                                                                                                                                                                                      |
| ------ | -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **D1** | **Hardware**                     | Recommend specifications only; sell a pre-built appliance; or certify a few models (a mini PC for the minimum tier, a workstation with a 24 GB GPU for the recommended tier) | Selling hardware means support, shipping and warranty                                                                                                                                                                                      |
| **D2** | **Licensing**                    | Server licence (proprietary, source-available or open source); pricing (per server, per user or per device)                                                                  | **SearXNG is AGPL-3.0.** Shipping it, even unmodified, in our image or bundle means offering its source. The alternative is to have the firm install it separately with our guide (`docs/searxng-hosting.md`). The models are Apache-2.0   |
| **D3** | **Sign-in method**               | Entra ID only; Entra ID plus local accounts (recommended); also Google Workspace                                                                                             | Local accounts mean we handle passwords and TOTP ourselves                                                                                                                                                                                 |
| **D4** | **Neulinc-hosted or on-site**    | On-site only (recommended for v1); Neulinc-hosted per firm; both                                                                                                             | Hosting changes the privacy story ("your firm's server" becomes "Neulinc's server for your firm") and the ledger label. It also brings data-processing agreements, regions and our own security programme. No compliance claims either way |
| D5     | Packaging                        | Docker Compose bundle, appliance image, or both                                                                                                                              | Both share the same containers                                                                                                                                                                                                             |
| D6     | Access from outside the office   | VPN only; public address with mutual TLS; both                                                                                                                               |                                                                                                                                                                                                                                            |
| D7     | Unlocking the master key at boot | TPM (unattended); passphrase (a person at each reboot)                                                                                                                       |                                                                                                                                                                                                                                            |
| D8     | Audio leaving the computer       | Allow the opt-in server accuracy pass as designed; or keep "audio never leaves the computer" absolute and run the accuracy pass only locally                                 | Changes the Privacy page's wording and the app's privacy promise                                                                                                                                                                           |
| D9     | Policy precedence                | Computer policy (Group Policy, `policy.json`) wins over server policy where both set a value (recommended); or the server wins                                               |                                                                                                                                                                                                                                            |
| D10    | Matter permissions source        | Managed on the admin page; Entra groups; Clio or MyCase later                                                                                                                |                                                                                                                                                                                                                                            |
| D11    | AI cleanup on the server         | Never; or allowed when fast enough (as designed)                                                                                                                             |                                                                                                                                                                                                                                            |
