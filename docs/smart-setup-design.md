# Smart setup, Simple settings and a shorter provider list: design proposal

Status: **approved, being built.** Drafted 2026-12-28; decisions of 2026-12-29 (after the [benchmark](smart-setup-benchmark.md)) are folded in below and listed in section 0.

Speech-model numbers come from the bundled catalog (`src-tauri/src/catalog/catalog.json`): word error rates on FLEURS, and speed as "times faster than real time" on our reference laptop (Ryzen 7 4750U, 8 cores, integrated Radeon over Vulkan). Local-AI file sizes and licenses were read from Hugging Face on 2026-12-28. **Local-AI speeds are estimates**: build step 1 measures them on the reference laptop before any number goes into the app.

---

## 0. Decisions of 2026-12-29

1. **Notes on small local models stay available, in extract mode.** A model below a 30B-class doesn't summarize: it picks the transcript's key lines word for word, with time and speaker, under the template's headings. Kusema checks every line against the transcript and drops any that isn't there. Full summarized notes need a 30B-class model, a future Kusema Server, or cloud AI (with the usual confirmation). All notes carry "Draft, check against the transcript" (section 3).
2. **Built-in model for 16–31 GB of RAM:** Qwen3.5 4B by default; the 9B under Customize.
3. **US/EU model option:** Ministral 3 8B under Customize, for notes (extract mode) and questions, never the correction pass. With it selected, the correction pass uses the 4B if allowed and downloaded, and otherwise is unavailable, and the screen says why.
4. **Correction pass:** shows every change for review; rejects replies that drop, merge or reorder lines, change times or speakers, or insert words; regression tests from the benchmark (section 3).
5. **Dictation cleanup speed:** the instructions go before the transcript (section 2).
6. **Room for "Your organization's Kusema Server"** in setup, not built yet; policy name `OrganizationServerUrl` reserved (section 2a).
7. **Kusema Server** is a separate future project, recorded in `docs/kusema-build-plan.md`.
8. **Storage:** models and test files stay on D:. Qwen's original 9B weights were deleted after our 9B was published.
9. **Qwen3.6 35B-A3B** is the full-notes model for computers with ≥ 32 GB RAM: under Customize there, recommended when it fits with the memory safeguard. Planned default model for Kusema Server. Runs with `--no-repack`.
10. **Avoid splitting:** for Qwen3.5/3.6, the context is sized to fit the whole meeting in one pass (up to 64k) when the memory safeguard allows; splitting is the last resort. Context memory per model is in the model list (section 3a).
11. **`--no-repack` for every built-in model**, included in the memory calculation.
12. **Facts check for all notes** (any model): every date, year, number, amount, phone number, email address and person's name must appear in the transcript, or be a normal written form of something said ("Thursday" stays "Thursday"). Anything else is marked "not in transcript". Relative dates are never turned into exact dates.
13. **Correction sound-alike rule:** each change must sound like what it replaces, or like a vocabulary term. Meaning changes ("days" → "Ferris Road", "pencil in" → "monofilament") are rejected; ordinary mishearings stay fixable.

---

## 1. Hardware check and tiers

### What we read (Windows, all without WMI, under 1 s)

| What               | How                                                                  | Used for                     |
| ------------------ | -------------------------------------------------------------------- | ---------------------------- |
| RAM                | `GlobalMemoryStatusEx` (already in `meetings/settings.rs`)           | tier                         |
| CPU threads, AVX2  | `GetSystemInfo`, `IsProcessorFeaturePresent(PF_AVX2_...)`            | tier                         |
| CPU name           | registry `HARDWARE\DESCRIPTION\System\CentralProcessor\0`            | the summary only             |
| GPU, VRAM          | DXGI `EnumAdapters1`: `DedicatedVideoMemory`, skipping software ones | GPU tier                     |
| GPU usable?        | the transcribe-cpp Vulkan device list (already used for meetings)    | GPU tier needs both to agree |
| Free disk          | `GetDiskFreeSpaceExW` on the models folder                           | what fits                    |
| Laptop and battery | `GetSystemPowerStatus` (battery present, on battery)                 | a note on the recommendation |

Behind a platform interface, `HardwareProbe` (`src-tauri/src/hardware/`), with the Windows version now and Linux (`/proc/meminfo`, `/proc/cpuinfo`, Vulkan, `statvfs`, `/sys/class/power_supply`) when the Linux beta starts. The existing accuracy-pass rule moves onto the same probe.

### Tiers

| Tier         | Rule (first match wins)                                                           | In plain words, as the screen says it                                           |
| ------------ | --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| **GPU**      | A dedicated GPU with ≥ 8 GB of its own memory that Vulkan can use, and ≥ 8 GB RAM | "Your computer has a graphics card that can run AI quickly."                    |
| **Strong**   | ≥ 16 GB RAM and ≥ 8 CPU threads, with AVX2                                        | "Your computer is powerful enough to run AI on its own, a little slowly."       |
| **Standard** | ≥ 12 GB RAM and ≥ 4 threads, with AVX2                                            | "Your computer handles dictation and meetings well, and can run a small AI."    |
| **Basic**    | Anything else (under 12 GB RAM, under 4 threads, or no AVX2)                      | "Your computer handles dictation well. For AI features, a cloud AI works best." |

- An integrated GPU, or a dedicated GPU with less than 8 GB, doesn't make the GPU tier. A 6–7 GB GPU still speeds up Strong or Standard through partial offload, but the screen doesn't promise it.
- **Laptop on battery:** no change of tier. The recommendation adds "Long meeting notes run best plugged in."
- **Disk:** everything recommended must fit with 2 GB to spare. If it doesn't, optional items drop off in this order (local AI model, then the accuracy model) and the screen says what was left out and why.
- The check never sends anything anywhere. The summary is shown once, and can be seen again in Settings → About ("This computer").

---

## 2. What each tier gets

### Speech model (dictation and live meetings)

All already in the app and mirrored at huggingface.co/kusema (`KUSEMA_MIRRORS`), pinned, in `check-downloads`. **No new speech downloads.**

| Tier                    | English                                                  | 25 European languages                             | Other languages                        |
| ----------------------- | -------------------------------------------------------- | ------------------------------------------------- | -------------------------------------- |
| GPU / Strong / Standard | **Parakeet Unified English 0.6B**                        | **Parakeet TDT 0.6B v3**                          | today's per-language choice, unchanged |
| Basic                   | **Canary 180M Flash** (English, German, Spanish, French) | Parakeet TDT 0.6B v3 (Canary only covers those 4) | today's per-language choice, unchanged |

| Model                         | License   | Download | English error (FLEURS) | Speed on the reference laptop, CPU / GPU |
| ----------------------------- | --------- | -------- | ---------------------- | ---------------------------------------- |
| Parakeet Unified English 0.6B | CC-BY-4.0 | 731 MB   | 4.0%                   | 14× / 25× real time, streams as you talk |
| Parakeet TDT 0.6B v3          | CC-BY-4.0 | 740 MB   | 4.8% (German 5.2%)     | 14× / 25×                                |
| Canary 180M Flash             | CC-BY-4.0 | 218 MB   | 6.0% (German 7.3%)     | 22× / 33×                                |

Basic trades accuracy for speed (4.0% → 6.0% errors in English) so live meetings don't fall behind on a slow CPU. **Open question 1** below asks whether you'd rather keep Parakeet on Basic too.

### Meetings accuracy model (optional)

Whisper large-v3-turbo (`turbo`, Apache-2.0, **1549 MB**, already mirrored and pinned; 4.4% English error, about 3× real time with a GPU and 1.4× on CPU on the reference laptop; it runs after the meeting).

- GPU and Strong: recommended, ticked.
- Standard: shown, unticked ("makes meeting transcripts more accurate, takes a while after each meeting").
- Basic: not shown (Customize still has it).
- Ticking it in setup counts as the "Download the accuracy model?" answer (`accuracy_download_approved`), so the meeting never asks again.

### Built-in local AI

**Runtime:** llama.cpp `llama-server`, the official **Windows Vulkan x64** build (MIT, **31 MB** zip, e.g. `llama-b13759-bin-win-vulkan-x64.zip`). One build covers every computer: it uses the GPU through Vulkan when there is one, and the CPU otherwise. Pinned to one build number, mirrored at `huggingface.co/kusema/llama-cpp-runtime` with the SHA-256 of the zip, and of each file in it, in `check-downloads`. The CUDA builds (230–430 MB plus NVIDIA's runtime under NVIDIA's license) aren't used.

**Models (as decided 2026-12-29; the table below this one is the original proposal, kept for the record):**

| Computer                      | Default                       | Under Customize                                               | Notes style |
| ----------------------------- | ----------------------------- | ------------------------------------------------------------- | ----------- |
| GPU, Strong, Standard (fits)  | **Qwen3.5 4B** (3.0 GB)       | Qwen3.5 9B (5.8 GB); Ministral 3 8B (5.2 GB, US/EU developer) | extract     |
| ≥ 32 GB RAM, and the 35B fits | **Qwen3.6 35B-A3B** (20.5 GB) | the 4B, 9B and Ministral                                      | full        |
| Basic                         | none: cloud AI or skip        | the 4B, if it fits                                            | extract     |

- "Fits" is the memory safeguard's rule (section 3a), checked against free memory, not total RAM.
- Ministral 3 8B is offered "from a US/EU developer, for organizations with model-origin policies". It writes notes (extract mode) and answers questions; it is never used for the correction pass.
- All built-in models are pinned (SHA-256 and a fixed revision) and mirrored at huggingface.co/kusema: `kusema/llama-cpp-runtime`, `kusema/Qwen3.5-4B-GGUF`, `kusema/Qwen3.5-9B-GGUF` (quantized by us from Qwen's weights; recipe in its model card), `kusema/Qwen3.6-35B-A3B-GGUF`, `kusema/Ministral-3-8B-Instruct-2512-GGUF`. The list is `src-tauri/src/local_ai/catalog.rs`.

Original proposal: all Apache-2.0, text-only GGUF files (Qwen3.5 can also read images; we don't download its image part).

| Tier                   | Model                                                                                                                                               | License    | Download    | Meets the notes minimum? | Expected speed (estimate, to be measured)                                                              |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- | ---------- | ----------- | ------------------------ | ------------------------------------------------------------------------------------------------------ |
| GPU                    | **Qwen3.5 9B**, Q4_K_M, all on the GPU                                                                                                              | Apache-2.0 | **5.68 GB** | Yes                      | 40–60 words written per second; cleanup of a dictation about 1–2 s; notes for a 1-hour meeting 1–2 min |
| Strong                 | **Qwen3.5 9B**, Q4_K_M, on the CPU                                                                                                                  | Apache-2.0 | **5.68 GB** | Yes                      | 5–8 words/s; cleanup about 8–12 s; notes for a 1-hour meeting 8–12 min (runs in the background)        |
| Standard               | **Qwen3.5 4B**, Q4_K_M, on the CPU                                                                                                                  | Apache-2.0 | **3.03 GB** | **No** (see section 3)   | 10–15 words/s; cleanup about 4–6 s; notes for a 1-hour meeting 4–6 min                                 |
| Basic                  | None. "Choose a cloud AI" or "Skip for now"                                                                                                         |            |             |                          |                                                                                                        |
| Customize, ≥ 32 GB RAM | Qwen3.6 35B-A3B, Q4_K_M (a mixture-of-experts model; only 3B of its weights work per word, so it runs at roughly 4B speed with much better quality) | Apache-2.0 | 20.5 GB     | Yes                      | Similar to the 4B on CPU; best quality that runs locally                                               |

Sources: `ggml-org/Qwen3.5-4B-GGUF` and `ggml-org/Qwen3.6-35B-A3B-GGUF` (llama.cpp's own organisation). The 9B has no `ggml-org` GGUF; **open question 3** asks whether to mirror `unsloth/Qwen3.5-9B-GGUF` or quantize it ourselves from Qwen's own weights (reproducible, and our hash from the start). Each is mirrored as `huggingface.co/kusema/<model>-gguf`, holding only the one file with the license and a model card crediting Qwen and the quantizer.

**How it runs** (learned from SpeakoFlow's `local_llm.rs`, report section 4; our own code, so no attribution needed):

- A new provider, **Built-in (on this computer)**, id `kusema_local`, behind the existing OpenAI-compatible client. It counts as "on this computer", so Privileged mode allows it, and the ledger doesn't record it.
- `llama-server` starts on demand as a child process, with no window, bound to `127.0.0.1` on a free port, with a **random key for each launch** (`--api-key`), so other programs on the computer can't use it.
- On Windows it's put in a **Job Object** that kills it if Kusema exits or crashes. It's stopped after the existing model-unload timeout. All of this sits behind a `LocalAiRuntime` platform interface (Linux later: `PR_SET_PDEATHSIG`).
- The zip is checked against its pinned hash on download, and `llama-server.exe` is checked against its own hash before every start. A file that fails the check is deleted and fetched again; it never runs.
- Context: sized for each request so the whole meeting fits in one pass, up to 64k (32k for Ministral), when the memory safeguard allows; otherwise the largest that fits (at least 8k), and notes are split only then.
- Always `--no-repack`, `--no-webui`, `--parallel 1`; the key goes in through the `LLAMA_API_KEY` environment variable, never the command line.
- Qwen3.5's "thinking" mode is turned off for our requests (to be confirmed in build step 1: `enable_thinking: false` through `chat_template_kwargs`).

**Ollama and LM Studio:** if either is running with a model that meets the notes minimum, the recommendation offers it instead ("Use Ollama, already on this computer: no download"). Both stay in the provider list as today. Their notes style follows the size in the model's name (`qwen3:32b` → full); a model whose size can't be told gets extract mode.

**Dictation cleanup prompt order:** the built-in prompts open with `<transcript>${output}</transcript>`. When Kusema sends such a prompt as one message, it now moves the transcript to the end, so the instructions are identical from one dictation to the next and a local server reuses them from its prompt cache (`actions::instructions_first`). A prompt the user wrote differently is sent as written.

---

## 2a. Your organization's Kusema Server (planned, not built)

Kusema Server is a separate future project (see `docs/kusema-build-plan.md`). Setup leaves room for it now:

- **Policy name reserved:** `OrganizationServerUrl` (`REG_SZ`, the server's address). Kusema doesn't read it yet; the constant is `ORGANIZATION_SERVER_URL` in `src-tauri/src/web/admin.rs` so the name can't be taken by anything else.
- **When it exists**, the recommendation screen shows "Your organization's Kusema Server" first. It's preferred over large local downloads: only the speech model stays on the computer, and notes, questions and the correction pass go to the server (full notes, with the server's 30B-class model).
- The recommendation code already has one place where options are ranked (`setup::smart::recommend`); the server becomes one more option there.

---

## 3. Notes and the correction pass on small models (as decided 2026-12-29)

**Extract mode** (`src-tauri/src/meetings/extract.rs`), used automatically for any model below a 30B-class:

- The model is asked to copy the transcript's key lines word for word, with time and speaker, under the template's headings (`Template::headings()`), and nothing else.
- Kusema checks every line: the words must appear in that turn of the transcript (or, if the time is wrong, in exactly one turn). The notes carry the transcript's own words. Lines that aren't in the transcript, prose of the model's own, and quotes under 3 words that aren't a whole line are dropped.
- A long meeting is read in parts; Kusema merges the parts itself, in time order under each heading, with no second request.
- The notes open with "_Key lines quoted word for word from the transcript…_".

**Facts check** (`src-tauri/src/meetings/facts.rs`), for full notes from any model: every date, year, number, amount, phone number, email, citation and person's name must appear in the transcript, the user's notes or the speaker names, or be a written form of something said ("twenty-third" → "23rd"). Anything else is marked `_(not in transcript)_`, and a line at the top says how many. The notes prompt also says never to turn "Thursday" or "next week" into a calendar date.

**Every set of notes** starts with "_Draft, check against the transcript._" (after the clinical or legal draft line where the template has one).

**Correction pass rules** (`src-tauri/src/meetings/correction.rs`; the review screen is Stage 3):

- A reply with a different number of lines is rejected whole; so is one where most lines lost their time or speaker (reordered).
- A line whose time or speaker changed is rejected.
- Inserted words and deleted words are rejected.
- A replacement must sound like what it replaces (a rough English sound key, similarity ≥ 0.75), or like a vocabulary term (≥ 0.6), and may not be much longer than the original (no surnames nobody said).
- Every change, passed or rejected, is listed for the user to review.
- Regression tests use the real benchmark replies: Granite's "pencil in" → "monofilament", Ministral's reply that lost 12 of 57 lines, Granite's changed time and added "Reyes".
- Eligible models: the 4B, 9B and 35B (`correction_ok` in the model list). With Ministral selected, the correction pass uses the 4B if allowed and downloaded; otherwise it's unavailable, and the screen says "The selected model isn't used for transcript correction."

The original proposal follows, for the record.

### Original proposal: minimum model size

**Proposed minimum:** a dense model of **at least 8B parameters at Q4_K_M or better**, or a mixture-of-experts model with **at least 3B active and 30B total**, with **at least a 16k context**.

- Meets it: Qwen3.5 9B, Qwen3.6 35B-A3B, any cloud model.
- Doesn't: Qwen3.5 4B, and the 1.5B tried on 2026-12-27, which invented action items and skipped timestamps.
- The same minimum applies to the Stage 3 transcript correction pass. Dictation cleanup and questions have no minimum.

**How we know a model's size:** for built-in models, from our own list. For Ollama, from `/api/show` (`parameter_size`). For LM Studio, from the model's GGUF metadata. If we can't tell, the notice says "Kusema can't tell how large this model is" instead of guessing.

**Below the minimum,** the meeting's notes panel shows this before generating:

> This AI model is smaller than Kusema recommends for meeting notes. Notes from it may miss things or include items nobody said, so check them against the transcript.
> [Use a larger model] [Use your firm's cloud AI] [Write notes anyway]

- **Use a larger model** appears only if this computer can run one.
- **Use your firm's cloud AI** opens the existing cloud confirmation, showing provider (Amazon Bedrock if set up), host, meeting and size, and needs a click. It's never switched on silently. It's hidden under Privileged mode and `MeetingsLocalAIOnly`.

**This number needs a test before you approve it.** Build step 1 runs our notes test transcripts (the demo seed plus three longer ones) through 4B, 9B and 35B-A3B, and counts invented items and missing timestamps. If 9B also invents items, the minimum moves to 35B-A3B or cloud, and I'll come back to you with the numbers. (Results: [smart-setup-benchmark.md](smart-setup-benchmark.md).)

---

## 3a. Memory safeguard (required)

Added 2026-12-29, after a benchmark run froze the test computer by loading a model that didn't fit in its free memory. The built-in local AI must never do that to a user.

**Before every load** (not only at setup, because free memory changes with what else is open):

1. Read the memory free right now: `ullAvailPhys` and `ullAvailPageFile` from `GlobalMemoryStatusEx` on Windows (`MemAvailable` and commit headroom on Linux, through the `HardwareProbe` interface).
2. Work out what the model needs at the chosen context: the model file size, plus the context memory, plus llama.cpp's working buffers. The context memory comes from the GGUF metadata (layers, KV heads, head size), or from a measured figure for each built-in model and context size. Measured on 2026-12-28:

   | Model                   | 16k     | 32k     | 64k        |
   | ----------------------- | ------- | ------- | ---------- |
   | Qwen3.5 4B (3.0 GB)     | 5.3 GB  | 5.8 GB  | 6.8 GB     |
   | Qwen3.5 9B (5.8 GB)     | 8.7 GB  | 9.2 GB  | 10.2 GB    |
   | Ministral 3 8B (5.2 GB) | 10.4 GB | 12.5 GB | 16.9 GB    |
   | Granite 4.2 8B (5.3 GB) | 11.2 GB | 13.7 GB | won't load |

   These are working-set figures on this computer. The model list (`local_ai/catalog.rs`, `memory_mb`) carries them for every built-in model at 8k, 16k, 32k and 64k, so the safeguard uses real numbers. Qwen3.6 35B-A3B's figures (22.0 / 22.3 / 22.8 / 23.8 GB) are estimates from its file size and layer shape: it wasn't loaded on this 28 GB computer, and is marked "estimated" until measured on a 32 GB+ one.

3. The model loads only if it fits with **4 GB to spare**, in both free RAM and commit headroom. If it doesn't fit at the chosen context, Kusema first tries a smaller context (down to 8k); if it still doesn't fit, it refuses.
4. llama.cpp's weight "repacking" copies the whole model into private memory: 15–18 GB for the larger models. Kusema always passes `--no-repack`, so the weights are read from the file and Windows can drop them under pressure instead of running out of commit.

**While it runs:** a watchdog checks free memory every 5 s. If free RAM stays under 2 GB for 15 s, Kusema stops the model and says so. Any request in progress fails with that message, and nothing is half-saved.

**Messages** (all 26 languages):

- Refused: "This AI model needs about 9 GB of free memory, and this computer has 6 GB free right now. Close some programs and try again, or choose a smaller model in Settings → AI."
- Stopped: "Kusema stopped the AI model because this computer was running low on memory. Your work is safe. Close some programs and try again, or choose a smaller model."

**Setup** uses the same numbers. A model is only recommended if it would fit with 4 GB to spare alongside what's typically open, not just in total RAM. That's stricter than the tier table in section 1, which will be revised with these figures.

**Ollama and LM Studio** load models themselves, so Kusema can't stop them. Before using one, Kusema compares the model's size (from `/api/show` or the GGUF file) with free memory, and shows the same "needs about N GB" warning with a choice to continue.

**Tests:** pure tests for the fit rule, at the edges, and with the context fallback. A test that fakes low free memory and checks that the load is refused with the message. A test that the watchdog stops a fake server. All of it goes in step 3 with `LocalAiRuntime`.

---

## 4. The setup flow

Today: Welcome (languages) → Permissions (if needed) → Microphone → Practice → AI assistant → Done.

**Proposed:** Welcome (languages, unchanged) → **What do you mostly do?** → **Checking your computer** (automatic, about 1 s) → **Recommendation** → Permissions (if needed) → Microphone → Practice → Done.

- The old AI assistant screen becomes part of the recommendation. Its cloud and Ollama choices move under Customize.
- **Downloads start when the user accepts the recommendation**, in order: speech model, local AI runtime and model, accuracy model. Dictation works as soon as the speech model is in. Done says what's still downloading, and Settings shows progress.
- **Nothing downloads without its size shown first.** The Recommendation screen is where the sizes are shown and accepted.
- The installer doesn't change.

### Role defaults

| Role       | Vocabulary   | Default meeting template | Also                                   |
| ---------- | ------------ | ------------------------ | -------------------------------------- |
| Law        | Legal pack   | Client intake            | Billable time template, 0.1 h rounding |
| Healthcare | Medical pack | SOAP                     | DAP template                           |
| Student    | none         | Lecture notes            | Tutor style for the Assistant          |
| General    | none         | General                  |                                        |

Setup doesn't change the cleanup style.

**AI cleanup on or off, by measured speed.** With a cloud AI (chosen on the Assistant screen, or the administrator's DefaultAIProvider under SkipSetup), AI cleanup of dictation is on. With the built-in AI, the tier is only a first guess (on for the GPU tier, off for the CPU tiers): once the model has downloaded, Kusema times one cleanup of a made-up dictation and decides. At 3 seconds or less (`local_ai::FAST_CLEANUP_MS`) cleanup is turned on, otherwise off. Example: on a GTX 1650 the 4B takes about 1.4–1.8 s, so cleanup is on even though the tier is Strong (CPU). The decision is made once (`cleanup_auto_pending`). If the user flips the switch first, or turns cleanup off in Re-run setup, their choice stands. Real cleanups keep the figure current, and next to the switch Settings shows "Adds about N seconds per dictation on this computer". With no prompt ever picked, cleanup uses the default prompt (the role's), since the prompt list isn't on the Simple page.

**Download sizes.** Every line that downloads something shows its size, and the Accept button (first run) or a "Total download" line (Re-run setup) shows the total before anything starts.

**Failed downloads.** A background download that fails shows "Download failed" with **Try again** on the Done screen and in Settings, plus a Windows notification if the window isn't in front. The failure is kept by the backend, so a window that opens later still shows it. Downloads that were approved but cut short by quitting start again at the next launch. If nothing is downloading for 5 seconds, a row still marked "waiting" shows "Not downloading" with Try again, so it never waits on nothing.

**Privileged mode** (Law and Healthcare only) is turned on only when the chosen local AI writes full notes (Qwen3.6 35B-A3B, or a 30B-class Ollama or LM Studio model). Otherwise it stays off, and the recommendation says why (mockup 4c). Role copy makes no compliance claims; templates still say "Draft for review".

### Existing users

- Never shown setup again.
- **Settings → General → Re-run setup** runs the same screens, then shows a **"Current → Suggested"** list of changes, each with its own tick box, and changes nothing until **Apply**. Meetings, history, vocabulary and keys are never touched.
- If the user already has a working AI they chose (a cloud AI with a key, or a local server with a model), switching to the built-in AI starts **unticked**, with the trade-off spelled out: "More private (nothing leaves this computer). Notes will be simpler drafts than with your current AI. 2.8 GB download." The template change also starts unticked.
- If the switch would make dictation cleanup slower than 3 seconds (measured on this computer), the dialog says "Dictation cleanup will take about N seconds on this computer" and offers "Turn dictation cleanup off" (ticked). Not measured yet: cleanup stays on, and the timing after the download decides.

---

## 5. Mockups

### 4a. What do you mostly do?

```
┌──────────────────────────────────────────────────────────────┐
│  ● ● ○ ○ ○ ○                                                  │
│                                                              │
│  What do you mostly do?                                      │
│  Kusema sets itself up for your work. You can change any of  │
│  this later.                                                 │
│                                                              │
│  ┌───────────────────────┐  ┌───────────────────────┐        │
│  │ ⚖  Law                 │  │ ✚  Healthcare          │        │
│  │ Legal terms, client    │  │ Medical terms, SOAP    │        │
│  │ intake and billable    │  │ and DAP notes          │        │
│  │ time notes             │  │                        │        │
│  └───────────────────────┘  └───────────────────────┘        │
│  ┌───────────────────────┐  ┌───────────────────────┐        │
│  │ 🎓 Student             │  │ ✎  Something else      │        │
│  │ Lecture notes and a    │  │ General dictation and  │        │
│  │ tutor for questions    │  │ meeting notes          │        │
│  └───────────────────────┘  └───────────────────────┘        │
│                                                              │
│  [ Back ]                                                    │
└──────────────────────────────────────────────────────────────┘
```

Picking a card moves on. No Continue button.

### 4b. Checking your computer

```
┌──────────────────────────────────────────────────────────────┐
│  ● ● ● ○ ○ ○                                                  │
│                                                              │
│  Checking what your computer can do…                         │
│                                                              │
│    ✓ Memory          32 GB                                   │
│    ✓ Processor       8 cores                                 │
│    ✓ Graphics        NVIDIA GeForce RTX 4060 (8 GB)          │
│    ✓ Free space      212 GB                                  │
│                                                              │
│  Nothing is sent anywhere. This stays on your computer.      │
└──────────────────────────────────────────────────────────────┘
```

Moves on by itself after the check, held for at least 1 s so it can be read.

### 4c. Recommendation (GPU tier, Law)

```
┌──────────────────────────────────────────────────────────────┐
│  ● ● ● ● ○ ○                                                  │
│                                                              │
│  Your computer has a graphics card that can run AI quickly.  │
│  Here's what we suggest:                                     │
│                                                              │
│  ☑ Speech recognition                              0.7 GB    │
│    Parakeet English: accurate, works as you speak.           │
│                                                              │
│  ☑ More accurate meeting transcripts               1.5 GB    │
│    Checks each meeting again once it ends.                   │
│                                                              │
│  ☑ AI on this computer                             5.7 GB    │
│    Cleans up dictation, writes meeting notes and answers     │
│    questions. Nothing leaves your computer.                  │
│                                                              │
│  ☑ Privileged mode                                           │
│    Blocks cloud AI, so client work stays on this computer.   │
│                                                              │
│  For law: legal vocabulary, Client intake and Billable time  │
│  notes.                                                      │
│                                                              │
│  Total download: 8.0 GB. You can start dictating as soon as  │
│  speech recognition is in (about 0.7 GB).                    │
│                                                              │
│  Customize                        [ Back ]  [ Download ]     │
└──────────────────────────────────────────────────────────────┘
```

### 4c. Recommendation (Standard tier, Law)

```
│  Your computer handles dictation and meetings well, and can  │
│  run a small AI.                                             │
│                                                              │
│  ☑ Speech recognition                              0.7 GB    │
│  ☐ More accurate meeting transcripts               1.5 GB    │
│    Takes a while after each meeting on this computer.        │
│  ☑ AI on this computer (small)                     3.0 GB    │
│    Good for cleaning up dictation and quick questions. For   │
│    meeting notes it's below what we recommend, so check its  │
│    notes against the transcript, or use your firm's cloud AI.│
│                                                              │
│  ⓘ Privileged mode is off. It blocks cloud AI, and the AI    │
│    this computer can run is too small for reliable meeting   │
│    notes. You can turn it on in Settings → Privacy.          │
│                                                              │
│  Total download: 3.8 GB.                                     │
│  Customize                        [ Back ]  [ Download ]     │
```

### 4c. Recommendation (Basic tier, Student)

```
│  Your computer handles dictation well. For AI features, a    │
│  cloud AI works best.                                        │
│                                                              │
│  ☑ Speech recognition                              0.2 GB    │
│    Canary: fast on this computer.                            │
│                                                              │
│  AI features (cleanup, notes, questions)                     │
│    ( ) Choose a cloud AI…   Anthropic, OpenAI, Gemini, …     │
│    (•) Skip for now         Set it up later in Settings.     │
│                                                              │
│  For students: Lecture notes and a tutor for questions.      │
│                                                              │
│  Total download: 0.2 GB.                                     │
│  Customize                        [ Back ]  [ Download ]     │
```

### 4d. Customize (opens in place of the list)

```
│  Speech recognition   [ Parakeet English (0.7 GB, best)   ▾ ] │
│  Meeting accuracy     [ On: Whisper turbo (1.5 GB)        ▾ ] │
│  AI                   [ On this computer: Qwen3.5 9B      ▾ ] │
│                         · On this computer: Qwen3.5 4B (3.0 GB)
│                         · On this computer: Qwen3.6 35B (20.5 GB)
│                         · Ollama (found: llama3.1:8b)        │
│                         · A cloud AI…                        │
│                         · None for now                       │
│  Role                 [ Law                               ▾ ] │
│                                                              │
│  Total download: 8.0 GB                    [ Done ]          │
```

### 4e. Done

```
┌──────────────────────────────────────────────────────────────┐
│  ● ● ● ● ● ●                                                  │
│                                                              │
│  You're all set                                              │
│  Hold your dictation key and speak, in any app.              │
│                                                              │
│  Still downloading in the background:                        │
│    AI on this computer           ███████░░░░░  2.1 / 5.7 GB  │
│    Meeting accuracy model        waiting                     │
│  You can use Kusema now. Notes and cleanup start working     │
│  when the AI has finished downloading.                       │
│                                                              │
│  (failed) Meeting accuracy model  Download failed [Try again]│
│                                                              │
│  ☐ Start Kusema when I sign in                               │
│                                     [ Open Kusema ]          │
└──────────────────────────────────────────────────────────────┘
```

### 4f. Re-run setup: proposed changes

```
│  Here's what would change                                    │
│                                                              │
│  ☑ Speech recognition   Whisper small → Parakeet English     │
│                         · 697 MB download                    │
│  ☐ AI   Anthropic claude-haiku-5-5 → On this computer: 4B    │
│         More private (nothing leaves this computer). Notes   │
│         will be simpler drafts than with your current AI.    │
│         2.8 GB download.                                     │
│  ☐ Meeting template     General → Client intake              │
│                                                              │
│  Total download: 697 MB                                      │
│  Your meetings, history, words and keys aren't affected.     │
│                                    [ Cancel ]  [ Apply ]     │
```

---

## 6. Simple and Advanced settings

A **Simple / Advanced** switch at the top of the sidebar.

- **Default:** Simple for new users. **Advanced for everyone who already uses Kusema**, so nothing they use disappears.
- Searching Settings finds Advanced items in Simple too, and offers "Show in Advanced".
- A setting the user has changed from its default stays visible in Simple, so nothing changes silently.

**Simple shows:**

| Section    | In Simple                                                                                                                                                                                                |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| General    | Microphone; dictation key (Kusema key); spoken languages; speech model (one line with "Change", from the short list); AI cleanup on/off and style; continuous dictation key; mic check; **Re-run setup** |
| Assistant  | AI provider and model; Assistant key; voice answers on/off                                                                                                                                               |
| Meetings   | Default template; accuracy pass on/off; keep audio for (retention); consent sentence                                                                                                                     |
| Privacy    | Privileged mode; what was sent (ledger); delete history                                                                                                                                                  |
| Vocabulary | Vocabulary packs; custom words                                                                                                                                                                           |
| History    | all (it's a list, not settings)                                                                                                                                                                          |
| About      | Version and updates; beta updates; "This computer" (the hardware summary); credits                                                                                                                       |

**Advanced only:**

- The **Models**, **Advanced** and **Debug** sections. The **AI Provider** page stays in Simple, always listed, because the provider choice, the built-in AI and the memory notices live there; only its prompts are Advanced.
- In General: output device, volume, feedback sounds, channel, mute while recording, recording glow, voice editing details, Chinese script.
- In the Assistant: screen questions, web search, app styles and voice choice.
- In Meetings: the meeting speech model, translate to English, the AI override and the local context size.

---

## 7. Shorter provider list

**Shown by default,** in this order:

- **On this computer:** Built-in, Ollama, LM Studio.
- **Cloud:** Anthropic, OpenAI, Google Gemini, DeepSeek, Amazon Bedrock, OpenRouter.

(This changes today's cloud order, Anthropic, DeepSeek, Gemini, OpenAI, to the order you listed.)

**Under "More providers":** Groq, Cerebras, Z.AI, Custom.

**Existing users:**

- A hidden provider that is selected, or has a key saved, shows in the main list with its normal label and keeps working. Nothing is reset.
- The `HiddenProviders` policy still applies on top, and gains the id `kusema_local`.

Mockup:

```
│  AI provider                                                 │
│   On this computer                                           │
│     (•) Built-in            Qwen3.5 9B · ready               │
│     ( ) Ollama              not running                      │
│     ( ) LM Studio           not running                      │
│   Cloud                                                      │
│     ( ) Anthropic  ( ) OpenAI  ( ) Google Gemini             │
│     ( ) DeepSeek   ( ) Amazon Bedrock  ( ) OpenRouter        │
│   More providers ▸                                           │
```

---

## 8. Admin policies

Same place as today (`HKLM\SOFTWARE\Policies\Neulinc\Kusema`; a policy file on Linux later), documented in `docs/it-admin.md`.

| Name                   | Type        | Values and effect                                                                                                                                                                                                              |
| ---------------------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `SkipSetup`            | `REG_DWORD` | `1`: no setup screens. Kusema applies the policies below (or the hardware recommendation for anything they don't set) and opens ready to use. Setup's mic check and practice are skipped; the user can run them from Settings. |
| `SetupRole`            | `REG_SZ`    | `law`, `healthcare`, `student` or `general`. Preselects the role (or applies it under `SkipSetup`).                                                                                                                            |
| `SpeechModel`          | `REG_SZ`    | A speech model id, e.g. `parakeet-unified-en-0.6b`. Used instead of the recommendation.                                                                                                                                        |
| `MeetingsAccuracyPass` | `REG_DWORD` | `0` off, `1` on. `1` also approves its download, so meetings never ask.                                                                                                                                                        |
| `LocalAIModel`         | `REG_SZ`    | `qwen3.5-4b`, `qwen3.5-9b`, `qwen3.6-35b-a3b`, `ministral-3-8b` or `none`. The built-in local AI model, used instead of the recommendation (still subject to the memory safeguard).                                            |
| `DefaultAIProvider`    | `REG_SZ`    | A provider id from `HiddenProviders`' list (plus `kusema_local`). The AI provider new users start with. Keys are never set by policy: the user enters their own (for Bedrock, see "Using Kusema with Amazon Bedrock").         |
| `DefaultAIModel`       | `REG_SZ`    | The model for `DefaultAIProvider`.                                                                                                                                                                                             |
| `ApproveDownloads`     | `REG_DWORD` | `1`: models named by these policies download without asking. Without it, under `SkipSetup`, Kusema shows one "Download 6.4 GB of models?" prompt on first start.                                                               |
| `SettingsMode`         | `REG_SZ`    | `simple` or `advanced`: the view new users start with. `simple-locked` keeps it on Simple.                                                                                                                                     |

| `OrganizationServerUrl` | `REG_SZ` | **Reserved, not read yet.** The address of your organization's Kusema Server, once that exists (section 2a). |

Existing policies (`MeetingsLocalAIOnly`, `HiddenProviders` and the rest) still win over a setup choice. For example, a `DefaultAIProvider` that `HiddenProviders` hides is ignored, and the log says so.

---

## 9. Build plan, once approved

1. **Measure:** local-AI speeds on the reference laptop, and the notes-minimum test (section 3). I'll report the results before going further.
2. **Pin and mirror:** the llama.cpp runtime and models, mirrored at huggingface.co/kusema, pinned, added to `check-downloads` and the credits.
3. **Backend:** `HardwareProbe`, the tier rules (pure and tested), `LocalAiRuntime` with the Job Object, the `kusema_local` provider, the model-size check, and the policies.
4. **Setup screens, Re-run setup, Simple/Advanced, provider list:** strings in all 26 languages.
5. **Isolated hand run** of each tier, using a debug override for the hardware probe (`KUSEMA_DEBUG_HARDWARE=basic|standard|strong|gpu`), since this computer is only one tier.

---

## Open questions for you

1. **Basic speech model:** Canary 180M (faster, 6.0% errors in English) or Parakeet as on the other tiers (4.0%, slower on weak CPUs)? I suggest Canary, so live meetings keep up.
2. **Privileged mode on Standard** (Law and Healthcare): leave it off and explain (proposed), or turn it on anyway and send notes through the "below minimum" notice?
3. **The 9B file:** mirror unsloth's Q4_K_M, or quantize it ourselves from Qwen's own weights (proposed: reproducible, our own hash)?
4. **Settings switch default for existing users:** Advanced (proposed), or Simple with a one-time "Some settings moved to Advanced" notice?
