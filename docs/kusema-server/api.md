# Kusema Server: app–server API (draft)

**Status:** draft for review, 2026-12-29. Not built. Design and reasons are in [design.md](design.md).

This is the contract between the Kusema app and Kusema Server. It's specified in the Kusema repository first, so the app and the server are built and tested against the same document. Once agreed, it becomes `docs/kusema-server/openapi.yaml` and a mock server for the app's tests.

## 1. Versioning

The app and the server are released separately, so a firm can run, for example, server 1.4 with apps from 0.7 to 0.9. The rules:

- **Major version in the path:** `/api/v1/…`.
  - Within v1, changes are only additive: new endpoints, new optional fields, new values the client must tolerate.
  - Removing or renaming anything, or changing what a field means, needs `/api/v2/`.
  - A server supports at least the previous major version for 12 months after a new one ships.
- **Capabilities, not version numbers, decide features.**
  - `GET /.well-known/kusema-server` and `GET /api/v1/capabilities` list what this server can do (`transcription`, `kb`, `search`, `model_cache`, `update_cache`, `vision`, `cloud_forwarding` …).
  - The app turns features on from this list, never from the server's version number.
- **The app says who it is:** every request carries `Kusema-App-Version: 0.7.2` and `Kusema-Api: 1`. A server that needs a newer app answers `426` with `app_too_old` and the minimum version.
- **Clients ignore unknown fields** and treat unknown enum values as "other". Servers ignore unknown request fields.
- **Deprecation:** a deprecated endpoint answers with `Deprecation` and `Sunset` headers (RFC 8594). The app logs them, and the admin page lists the apps still using them.
- **The OpenAI-compatible endpoints** (section 6) follow OpenAI's shape and live under their own path, `/ai/v1/`, which isn't tied to the Kusema API's major version.

## 2. Conventions

| Item            | Rule                                                                                                                                                                                                                                              |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Transport       | HTTPS only, TLS 1.3, mutual TLS with the device certificate after enrolment; the app pins the server key from enrolment                                                                                                                           |
| User            | `Authorization: Bearer <access token>` on every request except discovery, health, enrolment and sign-in                                                                                                                                           |
| Content         | JSON (`application/json`, UTF-8). Times are RFC 3339 in UTC. Sizes are in bytes. IDs are opaque strings                                                                                                                                           |
| Request headers | `Kusema-Request-Id` (a UUID, also stored in the app's ledger and the server's audit log); `Kusema-Purpose` (a ledger purpose, such as `meeting_notes`); `Kusema-Matter` (when the work belongs to a matter); `Kusema-Privileged: 1` (section 6.2) |
| Errors          | `application/problem+json` (RFC 9457) with a stable `code` (section 11)                                                                                                                                                                           |
| Retries         | `Idempotency-Key` on every `POST` that creates something; `Retry-After` on `429` and `503`                                                                                                                                                        |
| Caching         | `ETag` and `If-None-Match` on policy, catalog and update manifests                                                                                                                                                                                |
| Paging          | `?limit=` (default 50, max 200) and `?cursor=`; responses carry `next_cursor` or `null`                                                                                                                                                           |
| Content in logs | Never. Bodies with user content aren't logged on either side                                                                                                                                                                                      |

## 3. Discovery and health (no sign-in)

### `GET /.well-known/kusema-server`

```json
{
  "name": "Smith & Partners Kusema Server",
  "server_version": "1.0.0",
  "api_versions": [1],
  "ai_api": "/ai/v1",
  "key_pin": "sha256/9f2c…",
  "enrollment": { "url": "/api/v1/enroll", "methods": ["token"] },
  "sign_in": ["oidc", "local"]
}
```

The app shows `name` and `key_pin` before enrolling, unless policy already pinned them (`OrganizationServerKeyPin`).

### `GET /api/v1/health`

Returns `{ "status": "ok" | "degraded" | "down" }` and nothing else. The app calls it before server work and caches the answer for 30 seconds.

## 4. Enrolment and devices

### `POST /api/v1/enroll`

Uses plain TLS (there's no device certificate yet), and the server key must match the pin.

```json
{
  "token": "ENR-7Q4M-…",
  "csr": "-----BEGIN CERTIFICATE REQUEST-----…",
  "device": {
    "name": "FRONTDESK-02",
    "os": "windows",
    "os_version": "10.0.26100",
    "app_version": "0.7.2"
  }
}
```

`201`:

```json
{
  "device_id": "dev_01J…",
  "certificate": "-----BEGIN CERTIFICATE-----…",
  "ca_chain": ["…"],
  "key_pin": "sha256/9f2c…",
  "certificate_expires": "2027-12-29T00:00:00Z"
}
```

Errors: `enrollment_token_invalid`, `enrollment_token_used_up`, `enrollment_token_expired`.

| Endpoint                          | Purpose                                                                                      |
| --------------------------------- | -------------------------------------------------------------------------------------------- |
| `POST /api/v1/devices/self/renew` | New certificate from a new CSR, before expiry (the app renews at two thirds of its lifetime) |
| `GET /api/v1/devices/self`        | Name, enrolment date, status, and whether IT has flagged it                                  |
| `DELETE /api/v1/devices/self`     | Unenrol (Settings → "Leave the firm's server"); the app then deletes its key                 |

## 5. Sign-in

| Endpoint                          | Purpose                                                                                                                                             |
| --------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /api/v1/auth/methods`        | The sign-in methods on. For each OIDC provider: `{ provider_id, display_name, issuer, authorization_endpoint, client_id, scopes }` (section 5.1)    |
| `POST /api/v1/auth/oidc/exchange` | `{ provider_id, code, code_verifier, redirect_uri }` from the system-browser flow (authorization code with PKCE, loopback redirect). Returns tokens |
| `POST /api/v1/auth/password`      | Local accounts: `{ username, password, totp }`. Returns tokens. Rate-limited per device and per user                                                |
| `POST /api/v1/auth/refresh`       | `{ refresh_token }` returns new tokens; the old refresh token stops working                                                                         |
| `POST /api/v1/auth/logout`        | Ends this session                                                                                                                                   |
| `GET /api/v1/me`                  | `{ user_id, display_name, email, roles, groups }`                                                                                                   |

### 5.1 OIDC providers

Sign-in uses generic OpenID Connect, so the API names no particular provider:

- **Microsoft Entra ID** is the first one Kusema Server supports and tests.
- **Google Workspace** may be added later with no API change: one more entry in `auth/methods`.
- The server validates the ID token (issuer, audience, signature, nonce) and maps the provider's user and group claims to its own users and groups.
- The app never sees a password or the provider's tokens, only Kusema Server's own tokens.

Local accounts (`auth/password`) are for firms without an OIDC provider.

Tokens response:

```json
{
  "access_token": "…",
  "expires_in": 900,
  "refresh_token": "…",
  "refresh_expires_in": 2592000
}
```

Both tokens only work from the device certificate they were issued to.

## 6. AI (OpenAI-compatible)

Under `/ai/v1/`, so the app's existing OpenAI-format client can call it with only a different base URL and credentials. Kusema's extras travel in headers, never in the body, so a stock OpenAI client still works.

| Endpoint                       | Notes                                                                                                                                                                                                       |
| ------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /ai/v1/models`            | Models this user may use. Each has OpenAI's fields plus `kusema`: `{ "notes": "full" \| "extract", "vision": false, "context_tokens": 32768, "est_wait_seconds": 4 }`                                       |
| `POST /ai/v1/chat/completions` | OpenAI request and response, including `stream: true` (server-sent events) and `response_format` with a JSON schema. Requests queue by purpose: questions first, then notes and correction, then batch work |
| `POST /ai/v1/embeddings`       | For the app's local knowledge base, if policy lets it use the server's embedding model                                                                                                                      |

- **Model aliases:** besides real model IDs, the server offers stable aliases that IT points at a model on the admin page:
  - `kusema-notes`: notes, questions, correction;
  - `kusema-fast`: cleanup, voice editing;
  - `kusema-vision`: screen questions, only when there is one.
    The app uses the aliases, so changing the firm's model needs no change on any computer.
- **Busy server:** `429 queue_full` with `Retry-After`, or `503 model_loading`. The app then applies its offline rules (design.md, section 8).

### 6.1 Purpose and matter

Every chat request sends `Kusema-Purpose`, and `Kusema-Matter` when there is one. The server records both in the audit log, and can refuse a purpose that policy doesn't allow on the server (`policy_forbids`). An example: `post_processing` when IT keeps cleanup local.

### 6.2 Privileged mode

- A request sent while the user is in Privileged mode carries `Kusema-Privileged: 1`. The app only sends it if the `ServerAllowedInPrivileged` policy is on; otherwise the app's network gate refuses the request before it leaves the computer.
- The server must serve the request without passing it to anything outside the server, or refuse it with `403 privileged_refused`.
- `capabilities.cloud_forwarding` says whether this server can forward to the cloud at all. It's `false` in the first version.

## 7. Policies and settings

### `GET /api/v1/policy`

Uses `ETag`. The app fetches it at start, after sign-in, and every 15 minutes.

```json
{
  "etag": "\"p-42\"",
  "enforced": {
    "DisableWebAccess": 0,
    "SetupRole": "law",
    "MeetingsLocalAIOnly": 0,
    "MaxAudioRetentionDays": 30,
    "ServerAllowedInPrivileged": 1,
    "ServerCloudFallback": 0,
    "ServerAccuracyPass": 0,
    "ServerCleanup": 0,
    "MinimumAppVersion": "0.7.0"
  },
  "defaults": {
    "SettingsMode": "simple",
    "DefaultTemplate": "client_intake"
  }
}
```

- **Same names as the computer policies** (registry and `policy.json`, see `docs/it-admin.md`), plus server-only ones (`Server…`).
  - `enforced` values can't be changed by the user.
  - `defaults` apply only until the user changes the setting.
- **Precedence (open decision D9; recommended):** a value set on the computer by Group Policy or `policy.json` wins over the same value from the server. The app's Settings shows where each locked value came from.
- **The app keeps the last policy** (signed by the server, checked against the pinned key) so the rules still apply offline. Expiry is set by `PolicyMaxAgeDays` (default 30). After it expires, server-only features stop until the app can fetch a fresh policy.

### `GET /api/v1/capabilities`

```json
{
  "transcription": { "models": ["turbo"], "max_audio_seconds": 14400 },
  "kb": { "answer": true, "upload": true },
  "search": true,
  "model_cache": true,
  "update_cache": { "channels": ["stable", "beta"] },
  "vision": false,
  "cloud_forwarding": false
}
```

## 8. Model and update cache

### `GET /api/v1/models/catalog`

Only the models IT approved, with the same pins the app has built in (sizes and hashes elided here):

```json
{
  "models": [
    {
      "id": "qwen3.6-35b-a3b",
      "kind": "local_ai",
      "revision": "…",
      "files": [
        { "name": "Qwen3.6-35B-A3B-Q4_K_M.gguf", "size": 0, "sha256": "…" }
      ]
    },
    {
      "id": "turbo",
      "kind": "speech",
      "files": [{ "name": "ggml-large-v3-turbo.bin", "size": 0, "sha256": "…" }]
    }
  ]
}
```

| Endpoint                                    | Notes                                                                                                                                                                            |
| ------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /api/v1/models/{id}/files/{name}`      | The file. Supports `Range` for resumed downloads. The app checks size and SHA-256 against its own built-in pins; a file that doesn't match is rejected, whatever the server says |
| `GET /api/v1/updates/{channel}/latest.json` | Tauri updater manifest (`stable` or `beta`) with only the versions IT approved for this user's rollout ring. `204` when there's nothing approved and newer                       |
| `GET /api/v1/updates/files/{name}`          | Installer and `.sig`. The app checks the updater signature with its built-in key                                                                                                 |

The app's updater uses the server's manifest instead of GitHub's when the server is set and `update_cache` is offered. The public mirror and GitHub are used only if policy allows it (`ServerPublicDownloads`).

## 9. Transcription jobs (accuracy pass)

These are the only endpoints that receive audio. The app sends audio only when IT has turned on the server accuracy pass by policy (`ServerAccuracyPass`, off by default). It records each upload in the ledger with data kind `audio`.

**Deletion:**

- The server deletes the uploaded audio **as soon as transcription finishes**, whether it succeeded or failed, and also when a job is cancelled or expires before it runs.
- The result is deleted **when the app confirms it has it** (`DELETE /api/v1/transcription/jobs/{id}`), or **24 hours after it's ready**, whichever comes first.

### `POST /api/v1/transcription/jobs`

Needs an `Idempotency-Key`.

```json
{
  "purpose": "accuracy_pass",
  "model": "turbo",
  "language": "en",
  "matter": "mat_01J…",
  "audio": {
    "format": "flac",
    "sample_rate": 16000,
    "channels": 1,
    "duration_seconds": 3540.2,
    "size": 61234567,
    "sha256": "…"
  },
  "streams": ["you", "others"]
}
```

The two streams of a meeting (microphone and system audio) are uploaded separately, never mixed, as in the app.

`201`:

```json
{
  "job_id": "tj_01J…",
  "upload": {
    "you": "/api/v1/transcription/jobs/tj_01J…/audio/you",
    "others": "…/audio/others"
  },
  "expires": "2026-12-30T15:00:00Z"
}
```

| Endpoint                                             | Notes                                                                                                                                                              |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `PUT /api/v1/transcription/jobs/{id}/audio/{stream}` | Upload in pieces with `Content-Range`. `HEAD` returns `Upload-Offset` to resume after a lost connection. The server checks the SHA-256 when the upload is complete |
| `GET /api/v1/transcription/jobs/{id}`                | `{ status: "uploading" \| "queued" \| "running" \| "done" \| "failed" \| "cancelled", position, progress, est_seconds, error }`                                    |
| `GET /api/v1/transcription/jobs/{id}/result`         | Segments for each stream: `{ stream, start, end, text, words: [{ start, end, text, p }] }`. The audio is already gone by now. `410 result_expired` after 24 hours  |
| `DELETE /api/v1/transcription/jobs/{id}`             | Confirms receipt once the app has saved the result: the server deletes the result. Before that, it cancels the job and deletes any audio. Idempotent               |

The app polls status with growing gaps (2 s, up to 30 s). A push channel can come later as a capability (`events`).

## 10. Knowledge base and search

### Matters

| Endpoint                      | Notes                                                                                   |
| ----------------------------- | --------------------------------------------------------------------------------------- |
| `GET /api/v1/kb/matters`      | Only the matters this user can read: `{ id, name, client, my_access: "read" \| "add" }` |
| `GET /api/v1/kb/matters/{id}` | Details and document count                                                              |

### Matter privacy

**Any request that names a matter the user can't read gets `404 matter_not_found`, never `403`.** That covers:

- matter details;
- search and answer (a matter in `matters`);
- uploads;
- documents and their content (a document in such a matter);
- transcription jobs (`matter`);
- any request with `Kusema-Matter`.

So a user can't tell an existing matter they're walled off from one that doesn't exist. The response, its timing and the audit record (which does note the real reason) are the same in both cases.

The only `403` about a matter is `matter_forbidden`, for a user who can read the matter but tries to add or delete in it.

### Search

`POST /api/v1/kb/search`:

```json
{
  "query": "termination date in the Hale employment agreement",
  "matters": ["mat_01J…"],
  "limit": 8,
  "mode": "hybrid"
}
```

```json
{
  "results": [
    {
      "document_id": "doc_…",
      "title": "Hale – Employment Agreement (2024).pdf",
      "matter": "mat_01J…",
      "page": 4,
      "snippet": "…employment shall terminate on 31 March 2027 unless…",
      "offsets": [1820, 1975],
      "score": 0.82
    }
  ]
}
```

- Leaving out `matters` searches all matters the user can read.
- Results never include, count or hint at passages from other matters.

### Answers

`POST /api/v1/kb/answer` takes the same body plus `question`. The response is streamed as server-sent events: `delta` events with text, then one `citations` event with the passages used (shaped like the search results), then `done`.

- The server runs retrieval and the model itself, so firm documents don't need to leave the server for an answer.
- Answers are drafts with citations, as in the app.

### Documents

| Endpoint                                 | Notes                                                                                                                                                         |
| ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `POST /api/v1/kb/matters/{id}/documents` | Upload (needs `add` access; read-only access gets `403 matter_forbidden`): multipart, with `Idempotency-Key`. Returns `{ document_id, status: "processing" }` |
| `GET /api/v1/kb/documents/{id}`          | Metadata and processing status                                                                                                                                |
| `GET /api/v1/kb/documents/{id}/content`  | The original file, for "open the source". Each open is audited                                                                                                |
| `DELETE /api/v1/kb/documents/{id}`       | Needs `add` access and the matter's delete rule                                                                                                               |

### Web search

`GET /api/v1/search?q=…&lang=en&limit=10`:

- Passes the search to the firm's SearXNG.
- Returns `{ results: [{ title, url, snippet, engine }] }`, the shape the app's web-search code already uses for SearXNG.
- The search text is recorded in the app's web ledger as today, and in the server's audit log.

## 11. Errors

```json
{
  "type": "https://neulinc.com/kusema/errors/matter_not_found",
  "title": "No such matter.",
  "status": 404,
  "code": "matter_not_found",
  "request_id": "6f1c…"
}
```

`type` is always `https://neulinc.com/kusema/errors/{code}`. `title` is plain English for logs. The app shows its own translated message for each `code`.

| `code`                                                  | Status | App behaviour                                                                                                |
| ------------------------------------------------------- | ------ | ------------------------------------------------------------------------------------------------------------ |
| `device_not_enrolled`                                   | 401    | Offer to enrol                                                                                               |
| `device_revoked`                                        | 403    | Drop to local-only; tell the user IT removed this computer                                                   |
| `sign_in_required`                                      | 401    | Refresh the token, or ask the user to sign in                                                                |
| `user_disabled`                                         | 403    | Sign out; local features keep working                                                                        |
| `policy_forbids`                                        | 403    | Use the local path if there is one; say IT keeps this on the computer                                        |
| `matter_not_found`                                      | 404    | "This matter isn't available to you" (the same words whether it doesn't exist or is walled off); never retry |
| `matter_forbidden`                                      | 403    | Only when the user can read the matter but not add or delete in it: say so                                   |
| `privileged_refused`                                    | 403    | Privileged mode message; never fall back to the cloud                                                        |
| `app_too_old`                                           | 426    | Offer the update                                                                                             |
| `queue_full`                                            | 429    | Wait `Retry-After`, or apply the offline rules                                                               |
| `model_loading`                                         | 503    | Same                                                                                                         |
| `model_unavailable`                                     | 404    | Ask for the model list again                                                                                 |
| `upload_incomplete`, `checksum_mismatch`                | 409    | Resume or start the upload again                                                                             |
| `result_expired`                                        | 410    | The transcription result was deleted after 24 hours; offer to run the pass again                             |
| `enrollment_token_invalid` (and `_used_up`, `_expired`) | 400    | Ask for a new code                                                                                           |

## 12. Contract tests

- **The OpenAPI file** (`docs/kusema-server/openapi.yaml`) is written from this document once it's agreed. It's the source for:
  - a mock server, run in the app's tests (Rust, through the network gate as in production);
  - response checks in the server's tests.
- **A change to the contract** goes in one pull request to the Kusema repository that updates this document, the OpenAPI file and the mock. The server repository pins the contract version it implements.
- **Compatibility tests:** the app is tested against the mock in "oldest supported server" mode, and the server against recorded requests from the oldest supported app.
