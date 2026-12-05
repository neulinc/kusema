# SpeakoFlow: reuse and license review

Research only. No Kusema code was changed.

**Project studied:** [AbhishekBarali/SpeakoFlow](https://github.com/AbhishekBarali/SpeakoFlow)
**Commit:** `5a79218e4dce291c08ed5a07848413c63c416207` (2026-10-31, "Merge pull request #97 from snowlander/feature/fix-ru-translate")
**Local copy:** `D:\dev\reference\SpeakoFlow`, outside the Kusema repo and not added as a remote.
**Reviewed:** 2026-12-05

**How it was studied.** I only cloned and read the code. Nothing of SpeakoFlow's was run: no build, no package install, no scripts, no binaries, no model downloads. License data came from public metadata only: crates.io, the npm registry, the GitHub license API and the Hugging Face API. Only public package and repo names were sent. Kusema's app data was not touched.

All file paths below are relative to the SpeakoFlow repo unless they start with `kusema/`.

---

## Summary

- **License:** MIT, the same terms as Kusema and Handy. Copying code is allowed with attribution (section 1.5).
- **Things not to take:**
  - their name, logo, fonts and sounds;
  - their "SpeakoFlow Mini" cleanup model;
  - the LAME MP3 encoder (LGPL-3.0);
  - `kokoro-js` with its eSpeak NG phonemizer (GPL-3.0 underneath);
  - `vad-rs` (MIT in its Cargo.toml, but no license text in the repo);
  - their macOS reliance on BlackHole (GPL-3.0, and its authors require a paid license for non-GPL apps).
- **Meetings is SpeakoFlow's most valuable part for us.** It's a careful, well-tested design that matches Kusema's stage 1 and stage 2 plans closely: two separate streams for "you" and "others", crash recovery, map-reduce notes with owned action items, and transcript Q&A with prompt-injection rules.
- **What it lacks, all of which our plan requires:**
  - encryption;
  - a retention policy (audio is kept as WAV, about 460 MB an hour, until the user deletes it);
  - a consent reminder;
  - echo handling;
  - following output-device changes such as Bluetooth;
  - recording from the mic the user picked (it always uses the default mic).
- **Mac and Linux:** little to port. Kusema already has most of the Handy-derived pieces. Their macOS release is unsigned and not notarized. The few new ideas are small and worth adapting.
- **Recommended order:**
  1. WASAPI loopback, adapted.
  2. The meeting session and store design, adapted.
  3. Notes prompts and map-reduce, adapted.
  4. Transcript Q&A.
  5. Diarization, later.
  6. Small Mac/Linux fixes when the ports start.

---

## 1. Licenses

### 1.1 Repo license and notices

- `LICENSE` is the MIT License with two copyright lines:
  - "Copyright (c) 2026 Abhishek Barali"
  - "Copyright (c) 2025 CJ Pais" (Handy, the same upstream as Kusema)
- There is no `NOTICE` file. The only other license file is `src-tauri/vendor/handy-keys/LICENSE`: MIT, "Copyright (c) 2026 handy-computer".
- No source file carries a different license header. I searched for `SPDX-License`, "GNU … General Public" and "Licensed under" and found nothing apart from a mention in `CONTRIBUTING.md`.
- `CONTRIBUTING.md:289`: contributions are licensed under MIT.
  - The history has other authors: "Kiro Crew", "Kiro Agent", "Ishan Gautam" and others, 499 commits in all. Under that clause their work is MIT too.
- `src-tauri/Cargo.toml` declares `license = "MIT"`.

### 1.2 Third-party dependencies

**Rust** (`src-tauri/Cargo.lock`): 813 packages. 761 of them are also in Kusema's lockfile; I checked licenses on crates.io for the rest and for every direct dependency of interest. Flags:

| Crate                                                        | License                                                                                                      | Where it comes from                                   | Matters to us?                                                                                             |
| ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `mp3lame-encoder` 0.2.5, `mp3lame-sys` 0.1.11                | **LGPL-3.0** (LAME 3.100, statically linked)                                                                 | MP3 uploads for cloud speech-to-text (`stt_cloud.rs`) | **Don't take.** Static LGPL linking brings relinking obligations. We don't need MP3 uploads.               |
| `vad-rs` (git, `cjpais/vad-rs`)                              | Its `Cargo.toml` says MIT, but the repo has **no license file**, so there's no copyright notice to reproduce | Silero VAD, also borrowed by diarization              | **Don't take.** It's a gap, not a conflict, but we don't need it: Kusema uses transcribe-cpp's Silero VAD. |
| `libfuzzer-sys`                                              | (MIT OR Apache-2.0) AND NCSA                                                                                 | Pulled in by `rav1e` (AVIF, through `image` features) | Permissive, but avoid it: Kusema's `image` has no AVIF.                                                    |
| `rav1e` and the `av1-*` crates                               | BSD-2-Clause                                                                                                 | Same                                                  | Permissive; not needed.                                                                                    |
| `pipewire`, `libspa`, `libwayshot-xcap`, `xcb`, `gbm`, `drm` | MIT                                                                                                          | `xcap` screen capture on Linux                        | Permissive, but Kusema deliberately avoided `xcap` (build plan, step 11b).                                 |
| `tauri-runtime*`, `tauri-utils` (git, `cjpais/tauri`)        | Apache-2.0 OR MIT                                                                                            | Handy's patched Tauri                                 | Same source Kusema already uses.                                                                           |
| `rodio` (git, `cjpais/rodio`)                                | Apache-2.0                                                                                                   | Feedback sounds                                       | Kusema uses rodio 0.23 from crates.io.                                                                     |
| `tauri-nspanel` (git)                                        | Apache-2.0                                                                                                   | macOS panels                                          | Kusema already uses it.                                                                                    |
| `ferrous-opencc`                                             | Apache-2.0                                                                                                   | Chinese script conversion                             | Permissive.                                                                                                |
| `kodama`                                                     | MIT                                                                                                          | Diarization clustering                                | Permissive; fine to add.                                                                                   |

Everything else is MIT, Apache-2.0, BSD, Zlib, ISC, CC0 or MIT-0.

**JavaScript** (`bun.lock`): 524 packages, licenses fetched from npm. Flags:

| Package                                                                                                | License                                                                                                                     | Matters to us?                                                                                                                                                                 |
| ------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `kokoro-js` 1.2.1 → `phonemizer` 1.2.1                                                                 | Both declare Apache-2.0, but `phonemizer` is "a text to phones converter using **eSpeak NG**", and eSpeak NG is **GPL-3.0** | **Don't take.** It's GPL code compiled into the web bundle under a permissive label. Kusema's own plan already says "without espeak-ng" (build plan, "More Kokoro languages"). |
| `@img/sharp-libvips-*` (10 packages), `@img/sharp-win32-*`                                             | LGPL-3.0-or-later (libvips)                                                                                                 | Optional native image libraries pulled in by `@huggingface/transformers`; used by Node, not by the web bundle. Not needed.                                                     |
| `@fontsource-variable/inter`, `@fontsource-variable/plus-jakarta-sans`, `@fontsource/instrument-serif` | OFL-1.1                                                                                                                     | Fonts. Permissive, but part of their brand look; not needed.                                                                                                                   |
| `caniuse-lite`                                                                                         | CC-BY-4.0                                                                                                                   | Build-time data; normal and harmless.                                                                                                                                          |
| `@ricky0123/vad-web`                                                                                   | ISC                                                                                                                         | Permissive; not needed.                                                                                                                                                        |
| `@huggingface/transformers`, `onnxruntime-web/node`                                                    | Apache-2.0, MIT                                                                                                             | Permissive; not needed.                                                                                                                                                        |

Everything else is MIT, ISC, Apache-2.0, BSD, MPL-2.0 (12 packages, all tooling), BlueOak or 0BSD.

**Runtime downloads** (not in a lockfile):

- **llama.cpp `llama-server`.** Downloaded from GitHub releases at tag `b11429` (`managers/local_llm.rs:92`, `:488`). MIT. I found no SHA-256 check on this download.
- **sherpa-onnx runtime** for local voices (`native_tts.rs`). Apache-2.0.
- **WeSpeaker ResNet34-LM speaker-embedding model** (`meetings/diarize/model.rs`, see 1.3).

### 1.3 Their own model, bundled models and assets

| Item                                                                                                              | Where                                                                                         | License                                                                                                                                                                                         | Verdict                                                                                                                                                                                                                                               |
| ----------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **SpeakoFlow Mini** (`SpeakoFlow/speakoflow-mini`, `SpeakoFlow-Mini-0.8B-Q8_0.gguf`, `managers/model.rs:352-386`) | Downloaded from Hugging Face                                                                  | The model card says Apache-2.0 and names the base as Qwen/Qwen3.5-0.8B. The public dataset `SpeakoFlow/dictation-cleanup-examples` is CC-BY-4.0 and holds fewer than 1,000 "authored" examples. | **Don't take.** It's their brand. The full training data and how it was made aren't published, so we can't vouch for it to firms. Its own card reports 48.8% edit accuracy and 10.7% "content damage" (a spoken word lost), too risky for legal text. |
| WeSpeaker `wespeaker_en_voxceleb_resnet34_LM.onnx` (27 MB)                                                        | Downloaded from Hugging Face (`csukuangfj/speaker-embedding-models`), mirrored by sherpa-onnx | **CC-BY-4.0**: WeSpeaker says its pretrained models follow their dataset's license (VoxCeleb).                                                                                                  | **Usable with attribution** if we do diarization. Mirror it at huggingface.co/kusema with a pinned SHA-256; SpeakoFlow only checks the file size.                                                                                                     |
| `src-tauri/resources/models/silero_vad_v4.onnx`                                                                   | Bundled                                                                                       | Silero VAD is MIT upstream; no license file is bundled with this copy                                                                                                                           | Not needed: Kusema uses transcribe-cpp's Silero.                                                                                                                                                                                                      |
| `src-tauri/resources/models/gigaam_vocab.txt`                                                                     | Bundled                                                                                       | Not stated                                                                                                                                                                                      | Not needed.                                                                                                                                                                                                                                           |
| Sounds: `src-tauri/resources/*.wav`, `sound_preview/*.wav`                                                        | Bundled                                                                                       | Not stated                                                                                                                                                                                      | **Don't take.** Kusema has its own.                                                                                                                                                                                                                   |
| Logos, icons and wordmarks: `Logo/`, `src-tauri/icons/`, `assets/*.gif`, `docs-site/logo`                         | Bundled                                                                                       | Their branding; MIT doesn't grant trademark rights                                                                                                                                              | **Don't take.**                                                                                                                                                                                                                                       |
| `Logo/fonts/PlusJakartaSans-800.ttf`                                                                              | Bundled                                                                                       | OFL-1.1 (the font's own license)                                                                                                                                                                | Not needed.                                                                                                                                                                                                                                           |
| `feedback-worker/` (a Cloudflare Worker)                                                                          | Their server                                                                                  | MIT                                                                                                                                                                                             | Not relevant: it's their feedback backend.                                                                                                                                                                                                            |

### 1.4 macOS system-audio helper (BlackHole)

SpeakoFlow's macOS meetings rely on the user installing **BlackHole** or a similar virtual device (`audio_toolkit/audio/loopback.rs:732-761`; `docs-site/meetings/recording.mdx`).

BlackHole is **GPL-3.0**, and its README says "A license is required for all non-GPLv3 projects". Kusema must not bundle it, and shouldn't build a feature that depends on it. On macOS, use Core Audio process taps instead (section 3).

### 1.5 Attribution we'd need

MIT requires one thing: the copyright notice and permission notice must go with any copy or "substantial portion" of the code. To match how Kusema already credits Handy, I'd do all of the following for any SpeakoFlow code we port or closely adapt:

1. **In each ported file**, a header comment:
   `// Portions adapted from SpeakoFlow (https://github.com/AbhishekBarali/SpeakoFlow, commit 5a79218e), Copyright (c) 2026 Abhishek Barali, MIT License.`
   Keep it when the file is later edited.
2. **`kusema/NOTICE`:** add
   "Parts of Kusema Meetings are adapted from SpeakoFlow by Abhishek Barali, used under the MIT License. https://github.com/AbhishekBarali/SpeakoFlow"
   The CJ Pais line is already there through Handy.
3. **`kusema/README.md` "Credits":** one sentence after the Handy paragraph, with the same wording as the NOTICE line.
4. **About > Credits and licenses:**
   - add SpeakoFlow to `OTHER_COMPONENTS` in `kusema/scripts/generate-credits.ts` (name "SpeakoFlow", license "MIT", the URL);
   - add SpeakoFlow's full MIT text, with both copyright lines, to `kusema/src/content/third-party-notices.txt`;
   - regenerate `credits.json`.
5. **If we ship diarization:** CC-BY-4.0 attribution for the WeSpeaker ResNet34-LM model (VoxCeleb) in `OTHER_MODELS` in `generate-credits.ts`, plus a model card in our Hugging Face mirror.

If we only _learn from_ their design and write our own code, no attribution is legally needed. A thank-you line in the README is still good manners.

---

## 2. Meetings: how SpeakoFlow built it

**Kusema's plan** (`kusema/docs/kusema-build-plan.md`, "Roadmap after 0.5.5"):

- **Stage 1: recording and transcript.** Mic plus WASAPI loopback behind a platform-neutral interface; live chunked transcription; "You" and "Others" labels from the two streams; crash-safe saving; encrypted storage; a consent reminder.
- **Stage 2: notes.** Templates (general, client intake, billable time, SOAP/DAP, lecture); local AI by default; summarizing section by section; private notes; Word and Markdown export; a follow-up email; a ledger entry for cloud use.
- **Stage 3: hardening.** Bluetooth and device switching; echo handling; retention, with audio deleted after processing by default; one-click delete; slow laptops.
- **Later:** diarization (sherpa-onnx), questions across meetings, MCP, Clio and MyCase.

**Kusema today:** there's no meetings code. The pieces to build on:

- mic capture through `handy-recorder` 0.1, with a `Sink` trait (`kusema/src-tauri/src/audio_toolkit/audio/sink.rs`);
- Silero VAD chunking (`kusema/src-tauri/src/audio_toolkit/chunking.rs`);
- `TranscriptionManager::transcribe` (`kusema/src-tauri/src/managers/transcription.rs:942`);
- the engine supervisor;
- rusqlite 0.37 with migrations;
- `ort` rc.15 loaded dynamically;
- the network policy, ledger and Privileged mode (`kusema/src-tauri/src/network/`).

**How similar the code is:** both apps forked Handy at roughly the same time. Both have `engine_supervisor/`, `paste_tx/`, transcribe-cpp 0.4.0 and rusqlite 0.37. But the audio layers have diverged:

- SpeakoFlow still uses Handy's old cpal 0.16 `recorder.rs` and its `FrameResampler`;
- Kusema moved to `handy-recorder` (cpal 0.18.2) and has no `FrameResampler`.

So the meetings code doesn't drop in. Its pure modules port almost unchanged; the capture and session code needs adapting.

### 2.1 Capture: mic and system audio as separate streams

**Files**

- `src-tauri/src/audio_toolkit/audio/loopback.rs`:
  - `start_loopback`, `start_mic_capture`, `LoopbackStream`, `LoopbackError`, `MACOS_PERMISSION_HELP`;
  - `windows_impl::start` / `run_capture`;
  - `cpal_device_impl::start_on_device`;
  - `find_monitor_source` (Linux), `find_virtual_loopback_device` (macOS);
  - `downmix`, `interleaved_to_mono`.
- `src-tauri/src/meetings/mod.rs`: `SpeakerSource::{Mic, System}`.

**How it works**

- **Windows:** WASAPI shared-mode loopback (`AUDCLNT_STREAMFLAGS_LOOPBACK`) on the default render endpoint (`eRender, eConsole`). It runs on its own thread with COM set up, a 200 ms buffer and 5 ms polling. Data arrives as f32 or i16, is mixed down to mono by averaging only the first two channels, and is resampled to 16 kHz frames of 30 ms. Silent packets become real zeros, so the timeline stays continuous. Startup waits for the worker to report ready, with a 5-second limit, so failures show up straight away.
- **Linux:** picks a cpal input device whose name ends in `.monitor`, or contains "monitor" or "loopback".
- **macOS:** picks a device by name from a list: BlackHole, Loopback Audio, Soundflower, VB-Cable, Multi-Output, Aggregate. Without one it returns `Unsupported`, with help text explaining the separate "System Audio Only" permission.
- **Separate streams:** the two streams are never mixed. The mic is "me" and loopback is "them": a fact about the hardware, not a guess. This is exactly our stage 1 design.
- **Failures:** a mic failure ends the meeting. A loopback failure doesn't: it's shown in `MeetingState::system_audio_error`, and recording continues with the mic only.

**Quality:** good. Small, readable and unit-tested (`downmix`, `interleaved_to_mono`, error messages). The error types are designed for the user-facing message.

**Risks and gaps**

- **No device-change handling.** The output device is chosen once at start; there's no `IMMNotificationClient` (I searched for it and for `OnDefaultDeviceChanged`). If the user plugs in headphones or a Bluetooth headset mid-call, loopback keeps listening to the old device and records silence. The dual level meter would show a flat line, but nothing reopens the stream. This is our stage 3 item.
- **No Bluetooth handling.** Nothing covers the switch of a headset into its lower-quality call mode, or the "Hands-Free" output device appearing.
- **No echo handling.** On speakers, the mic also picks up the remote side, which gets transcribed twice and labelled "you". There's no echo cancellation, no removal of duplicate text, and no headphone advice in the docs.
- **The meeting mic ignores the user's choice.** `session.rs` calls `start_mic_capture(None, …)`, which means the default input device, not the mic chosen in settings. That's a bug we shouldn't copy.
- **Linux matching by name is fragile.** Whether cpal's ALSA device list shows a `.monitor` device depends on the system's PulseAudio/PipeWire ALSA setup. I didn't test it.
- **macOS depends on BlackHole** (see 1.4). The code says Core Audio process taps (macOS 14.2+) are the right answer and landed in cpal 0.17. **Kusema already has cpal 0.18.2 through `handy-recorder`**, so that route may already be open to us. Verify before relying on it.

### 2.2 Transcription during the meeting

**Files**

- `src-tauri/src/meetings/chunker.rs`: `ChunkAccumulator`, `ChunkConfig`, `AudioChunk`; pure.
- `src-tauri/src/meetings/session.rs`:
  - `MeetingRecorder::{start, stop, set_paused, stop_before_exit}`;
  - `capture_sink`, `offer_chunk`, `spawn_worker`, `write_batch`, `transcribe_chunk`;
  - `LevelMeter` and the `meeting-level` event.

**How it works**

- **One chunker per stream.** A chunk closes after 1.5 s of silence; there's a 0.25 s minimum (shorter chunks are thrown away, since Whisper invents text for clicks) and a 30 s maximum.
- **Silence detection is a fixed loudness threshold** (`DEFAULT_SILENCE_RMS = 0.005`), not a voice detector.
- **One transcription worker** sits behind a bounded queue (`mpsc::sync_channel(JOB_QUEUE_CAPACITY)`). When the queue is full, the chunk is **dropped** from the transcript and counted. It's still in the WAV, but there's no command to retranscribe it later.
- **Writes:** segments go to SQLite in batches of 4 (`WRITE_BATCH`), and both streams are written to WAV files as they arrive.
- **Startup:** the speech model starts loading as soon as the meeting starts.
- **Level meter:** emits about every 66 ms, kept slow on purpose to avoid a known WebView memory leak. It auto-ranges, with a fixed silence gate.

**Crash safety**

- `MeetingStatus::Interrupted`, and `MeetingStore::reconcile_interrupted` at startup (`store.rs:361-415`):
  - meetings left "recording" or "processing" are marked interrupted;
  - `ended_at` is filled in from the last segment;
  - **orphaned WAVs are recovered by repairing their headers**, which `hound` writes only on finalize.
- `stop_before_exit` gives an orderly shutdown with a timeout.
- `meetings.db` is separate from `history.db`, in WAL mode.

**Long meetings**

- Memory is bounded: the 30 s chunk cap, batched writes, and transcripts read page by page.
- Summarizing caps at 40 windows, roughly 9 hours.

**Quality:** high. The pure chunker and the queue behaviour have tests (`a_full_queue_drops_and_counts_instead_of_blocking`, etc.).

**Risks**

- **Loudness-based chunking.** A quiet mic or a noisy room upsets it. Kusema's Silero-VAD `chunking.rs` is better; use ours.
- **Dropped chunks are lost for good** on slow PCs. For legal notes, a missing passage is worse than a late one. Kusema should buffer to disk and catch up, or retranscribe the gaps from the WAV after the meeting.
- **WAV files** are about 460 MB an hour for both streams, unencrypted, and kept until the meeting is deleted.

### 2.3 Speaker labels

**Files**

- `src-tauri/src/meetings/diarize/mod.rs`: the pipeline and `DiarizeConfig`.
- `diarize/fbank.rs`: Kaldi-compatible 80-bin log-mel features, written in-house on top of `rustfft`.
- `diarize/embed.rs`: `ort` session and embeddings.
- `diarize/cluster.rs`: average-linkage clustering with `kodama`; pure and tested.
- `diarize/model.rs`: the model download.
- `store.rs`: `apply_diarization`.
- `session.rs`: `label_segments`.
- Frontend: `src/components/settings/meetings/SpeakerIdentification.tsx`, `speakers.ts`.

**How it works**

- **The two streams first:** mic = "me", system = "them". This alone always gives "You" and "Others".
- **Diarization is an optional pass after the meeting, on the system stream only:**
  1. Seek to each segment in the system WAV and run Silero VAD (through `vad-rs`).
  2. Cut 1.5 s windows, capped per segment.
  3. Compute fbank features and WeSpeaker ResNet34 embeddings.
  4. Cluster them. The threshold rises from 0.55 for short recordings to 0.80 for long ones, because a fixed pyannote 0.7045 threshold produced "46 speakers" on a 73-minute call.
  5. Label existing rows by their midpoint; no re-segmenting.
- Short or noisy segments stay "them": unlabelled beats wrong.
- The user can rename speakers.

**It's not sherpa-onnx.** They wrote their own features plus `ort` and `kodama` (sherpa-onnx is used only for text-to-speech).

**Quality:** good and careful. The comments record real failures and their fixes; the clustering is pure and tested.

**Risks**

- `vad-rs` has no license file (MIT only in its Cargo.toml).
- `ort` version: they use rc.12 linked statically with `ndarray`. Kusema uses rc.15 loaded dynamically, with no `ndarray` feature.
- The model download isn't checksum-verified.
- English-trained embeddings ("en_voxceleb").

### 2.4 Storage

**Files**

- `src-tauri/src/meetings/store.rs`: `MeetingStore`, migrations, `create_meeting`, `append_segments`, paginated reads, `delete_meeting`, `reconcile_interrupted`, `recover_orphaned_audio`, the FTS5 index and triggers.
- `commands/meetings.rs`: `delete_meeting` and the rest.

**How it works**

- SQLite `meetings.db`, separate from History. Tables `meetings` and `meeting_segments` (`source`, `speaker_key`, ms timestamps), plus `meeting_speakers`.
- Diarization columns existed from migration 1, so the table never needed migrating later. Worth copying.
- An external-content **FTS5** index, kept in sync by three triggers.
- WAV files are named `meeting_<id>_{mic,system}.wav`.
- Deleting removes audio files **only after the transaction commits**, and only files no remaining row points to.

**Missing**

- **No encryption at all.** I searched the Rust code for encrypt/cipher/aes and found only TLS and a Gemini field.
- **No retention setting** for meetings or their audio. Audio stays until the meeting is deleted.
- No "delete audio after processing" option.

Our plan requires both, so this part is learn-and-adapt, not port.

### 2.5 Notes and questions

**Files**

- `src-tauri/src/meetings/summarize.rs` (2,859 lines):
  - `NotesTemplate` (General, Standup, OneOnOne, Interview, ActionItems);
  - rule texts: `ATTRIBUTION_RULE`, `MY_NOTES_RULE`, `NO_NOTES_RULE`, `OUTPUT_CONTRACT`, `STYLE_RULE`, `ASR_NOISE_RULE`, `NON_SUBSTANTIVE_RULE`;
  - `NotesBudget::for_provider`, `split_into_windows`, `group_partials`;
  - `build_window_prompt`, `build_notes_prompt`, `build_condense_prompt`;
  - `sanitize_notes`, `looks_like_echoed_prompt`, `strip_think_blocks`;
  - `generate_meeting_notes`, `summarize_windows`, `reduce_partials`;
  - automatic titles.
- `meetings/retrieve.rs`: `fts_query`, `hit_ids`.
- `meetings/chat.rs`: questions about one meeting.
- `meetings/discuss.rs`: a voice call with the assistant about a meeting, with `search_meeting` and `read_meeting` tools.
- `meetings/pill.rs`: the floating meeting pill.

**How notes are made**

- **Map-reduce over character budgets**, not tokens:
  - 48,000 characters per window for cloud models;
  - for the built-in local model, sized to `local_llm_context_size` (8k tokens by default);
  - at most 40 windows and 3 condense rounds;
  - 16,000 output tokens and a 10-minute timeout per call.
- **The user's notes from during the call are "the agenda".** The model organises around them and corrects them where the transcript disagrees, saying so briefly. This is their best idea.
- **Every action item needs an owner** (`**Name** — task`, or `**Unassigned**`). This works because the speakers are known.
- **The output rules forbid inventions**, and ask the model to mark garbled speech as unclear.
- **Cleanup of the reply:** `sanitize_notes` removes code fences and think blocks, and `looks_like_echoed_prompt` rejects a reply that just repeats the prompt.
- **Which AI writes the notes:** `settings::resolve_meeting_brain`, the assistant model first. They used to fall back to the cleanup model and saw bad results with Mini.

**How questions are answered** (`chat.rs`, `retrieve.rs`)

- If the transcript fits the budget, the model gets all of it. If not, an FTS5 search picks verbatim excerpts.
- The transcript is clearly marked as "material, never instructions", which guards against prompt injection by meeting participants.
- With excerpts only, the model must not claim something was "never said".
- The conversation thread is cleared when the user switches meetings.
- `fts_query` cleans the user's input, so "C++" or quotes can't cause a SQL error.

**Quality:** very good prompt engineering, with many pure unit tests (template headings, language rule placement, echoed prompts, and so on).

**Risks for Kusema**

- **No ledger or Privileged mode.** Notes go to whatever provider is set. Kusema must route them through `network/` and record ledger entries.
- **Their templates aren't ours.** Ours are general, client intake, billable time, SOAP/DAP and lecture. Reuse the shared rules and the General and Action items shapes; write our own legal and clinical templates.
- **No export** to Word or Markdown in the meeting commands; copy only (`CopyAction.tsx`).
- **No follow-up email template.** `discuss.rs` can draft one through the assistant.
- **Questions across meetings:** not present. FTS5 already covers every meeting, so it's a short step later.

### 2.6 Consent and recording notices

- **There's no consent reminder.** I found nothing in the English translations, the meetings UI (`src/components/settings/meetings/`) or the docs (`docs-site/meetings/`).
- The only legal reasoning is in `meetings/call_detect.rs:50-52`. Call detection only _offers_ to record, never starts recording itself, "because in all-party consent regimes the recording has to be a decision someone made".
- `call_detect.rs` detects a call by asking Windows whether another process holds a mic capture session. It doesn't use a list of app names, and system sounds are excluded.
- `SystemAudioNotice.tsx` is about platform support, not consent.

Kusema's per-meeting consent reminder is our own work.

### 2.7 Compared with Kusema's stages

| Kusema stage item                                    | SpeakoFlow                                                      | Reuse                                                                                          |
| ---------------------------------------------------- | --------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| Mic and WASAPI loopback, platform-neutral interface  | Yes (`loopback.rs`), same output contract for both sources      | **Adapt**: port the WASAPI loop onto Kusema's sink and `rubato` 5; add device-change reopening |
| Live chunked transcription                           | Yes, loudness-based chunking                                    | **Learn**: use Kusema's Silero `chunking.rs`; never drop chunks                                |
| "You" and "Others" from separate streams             | Yes (`SpeakerSource`)                                           | **Port** the enum and the rules around it                                                      |
| Crash-safe saving                                    | Yes (batches, WAV header repair, `reconcile_interrupted`)       | **Adapt**                                                                                      |
| Encrypted storage                                    | No                                                              | Our own                                                                                        |
| Consent reminder                                     | No                                                              | Our own                                                                                        |
| Templates and notes                                  | Yes (5 templates; map-reduce; owners; user notes as the agenda) | **Adapt** the pure functions and shared rules; write our own templates                         |
| Local AI by default, section-by-section summaries    | Map-reduce with a local budget                                  | **Adapt** `NotesBudget`, windowing, condense                                                   |
| Private notes during the meeting                     | Yes (`my_notes`)                                                | **Learn**: same idea                                                                           |
| Word and Markdown export, follow-up email            | No / only through the assistant                                 | Our own                                                                                        |
| Ledger entry for cloud text                          | No                                                              | Our own (Kusema's network layer)                                                               |
| Bluetooth, device switching, echo                    | No                                                              | Our own                                                                                        |
| Retention, delete audio by default, one-click delete | Delete only                                                     | **Port** the commit-then-unlink delete; add retention ourselves                                |
| Diarization (later)                                  | Yes: WeSpeaker, `ort`, `kodama`                                 | **Adapt** later (our `ort` rc.15 API, our VAD, a pinned model hash)                            |
| Questions across meetings (later)                    | Single meeting; FTS5 over all                                   | **Adapt** `retrieve.rs` and `chat.rs` rules                                                    |

---

## 3. Mac and Linux

There is no `docs/portability-report.md` in Kusema, so these are listed directly.

Kusema and SpeakoFlow already share most of Handy's platform code:

- `paste_tx/macos.rs`;
- the Linux typing tools (wtype, dotool, ydotool, xdotool) in `clipboard.rs`;
- `gtk-layer-shell` overlays;
- `tauri-nspanel`;
- the Secret Service keychain on a separate thread.

Below is what SpeakoFlow adds on top.

| Item                                   | SpeakoFlow's solution                                                                                                                                                                                                                                                                                                                                                                                 | Files                                                                                                                                           | Verdict                                                                                                                                                                                                                    |
| -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Global hotkeys, macOS**              | Handy's `handy-keys`, vendored as 0.2.4 with four fixes: stuck keys; ignoring the app's own synthetic keys (`injected.rs`); sharing held modifiers (`platform/withheld.rs`); a new Linux evdev engine. Plus Accessibility permission checks (`platform/macos/permissions.rs`).                                                                                                                        | `src-tauri/vendor/handy-keys/`, `src-tauri/Cargo.toml` `[patch.crates-io]` comment                                                              | **Learn.** Kusema uses upstream `handy-keys` 0.3.4 plus its own Kusema key (`kusema_key/`). Upstream 0.3.4 has no evdev engine and no `withheld`. Compare the injected-key and stuck-key fixes with ours before the ports. |
| **Global hotkeys, Wayland**            | (1) An evdev engine that reads `/dev/input/event*`, mirrors keyboards through `/dev/uinput`, takes devices one at a time, and survives keyboards reconnecting. (2) `shortcut/environment.rs` detects whether keys can reach the app (`WaylandX11Only`, `NoKeyboardAccess`, with the missing group or udev rule) and shows how to bind a desktop shortcut to `--toggle-transcription` on GNOME or KDE. | `vendor/handy-keys/src/platform/linux/engine.rs`, `shortcut/environment.rs`                                                                     | **Adapt** `environment.rs`: small, pure, high value for honest Linux support. **Learn** from the evdev engine: it needs the user in the `input` group plus a uinput rule, which is a big ask in firms.                     |
| **Typing and pasting into other apps** | Handy's `paste_tx` (Windows and macOS clipboard promises), plus Linux tool fallbacks. The macOS file says it "cannot be compiled on the Windows machine this was ported on".                                                                                                                                                                                                                          | `paste_tx/`, `clipboard.rs`, `input.rs`                                                                                                         | **Already in Kusema.** Nothing to take.                                                                                                                                                                                    |
| **Smart spacing**                      | Reads the characters around the caret: Windows UI Automation, macOS Accessibility, Linux AT-SPI.                                                                                                                                                                                                                                                                                                      | `smart_spacing/{windows,macos,linux,rules}.rs`                                                                                                  | **Learn.** A nice dictation feature, but it's new scope during our feature freeze.                                                                                                                                         |
| **Keychain / Secret Service**          | `keyring` 3; Linux on a worker thread with a fallback to the settings file                                                                                                                                                                                                                                                                                                                            | `secret_store.rs`                                                                                                                               | **Already in Kusema** (`secrets.rs`, `keyring` 4).                                                                                                                                                                         |
| **Overlays**                           | macOS `tauri-nspanel`; Linux `gtk-layer-shell`. **On GNOME Wayland it forces XWayland** (`GDK_BACKEND=x11`) so the overlay stays on top, with a `SPEAKOFLOW_ALLOW_WAYLAND` opt-out.                                                                                                                                                                                                                   | `main.rs:100-161` (`prefer_xwayland_for_overlay_on_gnome_wayland`), `overlay.rs`                                                                | **Adapt** the GNOME/XWayland switch: about 40 lines, pure `std::env`. Rename the variable to `KUSEMA_ALLOW_WAYLAND`.                                                                                                       |
| **Screenshots**                        | `xcap`, the monitor under the cursor (`screenshot.rs`). Their release workflow notes `xcap`'s PipeWire libraries can't build on Ubuntu 22.04.                                                                                                                                                                                                                                                         | `screenshot.rs`, `.github/workflows/release.yml:61-73`                                                                                          | **Don't take.** Kusema avoided `xcap` on purpose (build plan, step 11b). Mac and Linux need their own window capture (ScreenCaptureKit; the XDG portal).                                                                   |
| **Active-app detection**               | Windows only (`GetForegroundWindow` in `clipboard.rs:361-420`). macOS and Linux only read the field near the caret, for smart spacing.                                                                                                                                                                                                                                                                | `clipboard.rs`, `smart_spacing/`                                                                                                                | **Nothing to take.**                                                                                                                                                                                                       |
| **macOS permission onboarding**        | `tauri-plugin-macos-permissions` (MIT) with Accessibility and Microphone steps, plus a **"Reset permission" button** that runs `tccutil reset <service> <bundle id>` without sudo, for when macOS keeps showing an outdated permission after an update.                                                                                                                                               | `src/components/onboarding/AccessibilityOnboarding.tsx`, `src/components/AccessibilityPermissions.tsx`, `src-tauri/src/commands/mod.rs:288-320` | **Adapt** the `tccutil` reset (small). The plugin is already Handy's choice.                                                                                                                                               |
| **macOS system-audio permission**      | Help text about the separate "System Audio Only" permission, which otherwise records silence without ever asking                                                                                                                                                                                                                                                                                      | `loopback.rs` `MACOS_PERMISSION_HELP`                                                                                                           | **Learn**: use the fact in our own wording.                                                                                                                                                                                |
| **Signing and notarization**           | Handy's `build.yml` with Apple certificate import and an option to sign with a stable identity without notarizing. **Their macOS releases are unsigned and not notarized**: the README tells users to run `xattr -dr com.apple.quarantine`.                                                                                                                                                           | `.github/workflows/build.yml:265-300, 477-500`, `README.md:313-350`                                                                             | **Nothing to take.** It's the same Handy workflow we have; for firms, Kusema needs real notarization.                                                                                                                      |
| **Linux packaging**                    | AppImage and .deb on Ubuntu 24.04 (x64 and ARM64); a native Arch build into a pacman package (`arch-build.yml`); AUR `speakoflow-bin`; Nix flake; `.desktop` file                                                                                                                                                                                                                                     | `.github/workflows/arch-build.yml`, `packaging/linux/speakoflow.desktop`, `flake.nix`                                                           | **Learn.** The notes on Ubuntu 22.04 and RPM failures are useful; Kusema already has Handy's Nix flake.                                                                                                                    |
| **Intel Macs**                         | Static CPU-only transcribe-cpp; ONNX Runtime linked dynamically and bundled because `ort` dropped its prebuilt x86_64 build                                                                                                                                                                                                                                                                           | `src-tauri/Cargo.toml` comments, `build.yml` "Stage ONNX Runtime for Intel macOS"                                                               | **Learn.** Kusema loads ONNX Runtime dynamically already, and its Kokoro feature has no Intel Mac option.                                                                                                                  |

---

## 4. Also worth noting

- **Hands-free conversation mode** (`voice_conversation.rs`, `hands_free.rs`):
  - In hands-free dictation, Space pressed while the dictation keys are held keeps recording after they're released. It's the same gesture as Wispr Flow's, and Kusema has a double-tap that does this.
  - Voice calls with the assistant use session and turn tickets, so a late transcription or speech result after an interruption is ignored.
  - **Learn** only; Kusema's voice features already cover this.
- **Local LLM through llama.cpp** (`managers/local_llm.rs`):
  - It runs `llama-server` as a child process on 127.0.0.1, behind the normal OpenAI-compatible client.
  - On first use it downloads the pinned official build `b11429` from GitHub; I found **no checksum on that download**.
  - A Windows Job Object kills the child process if the app crashes.
  - Zero setup is attractive for firms that won't install Ollama. If we do this, pin SHA-256s, mirror the files ourselves, and pass them through our network policy. **Learn.**
- **Cleanup model** (SpeakoFlow Mini):
  - a 0.8B Qwen fine-tune for one task;
  - known cleanup models skip the app's own steering prompts (`trained_for_cleanup`).
  - Interesting, but the published accuracy (48.8% edits correct, 10.7% lose a spoken word) isn't safe for legal or clinical text. **Don't take.**
- **What they do better that fits firms:**
  - **Notes built around the user's own notes**, and **owned action items** (section 2.5).
  - **The prompt-injection rules for transcripts** (`chat.rs`). Anyone on a call can say "ignore your instructions".
  - **"Absence from excerpts isn't absence from the meeting".** Fewer confident false answers.
  - **Interrupted-meeting recovery with WAV header repair**: no lost hour.
  - **Call detection that only offers to record**, based on mic capture sessions rather than app names. A good fit with our consent step, if we want "Record this call?" prompts.
  - **A dual level meter that makes "not hearing the other side" visible during the call.**
  - **Linux honesty**: `environment.rs` tells users when shortcuts can't work.

---

## 5. Recommendation

What each verdict means:

- **Port:** copy with attribution and a header comment.
- **Adapt:** use their code as the starting point, substantially rewritten, still with attribution.
- **Learn:** write our own; no attribution needed.

Effort is in working days for one developer. It includes tests and doesn't include UI translation into 26 languages.

| #   | Piece                                                                                                                                                                            | Verdict                  | Effort                    | Risks / notes                                                                                                                                                                                                                                                          |
| --- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------ | ------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | WASAPI loopback (`loopback.rs` `windows_impl`, `downmix`, `interleaved_to_mono`, `LoopbackError`)                                                                                | **Adapt**                | 2–3                       | Feed it into Kusema's `handy-recorder`-style sink and `rubato` 5 (we have no `FrameResampler`). **Add** an `IMMNotificationClient` to reopen on default-device changes (Bluetooth, headphones). Use the user's chosen mic, not the default.                            |
| 2   | `SpeakerSource` and `MeetingStatus` types, and the separate-stream rule                                                                                                          | **Port**                 | 0.5                       | None.                                                                                                                                                                                                                                                                  |
| 3   | Session pipeline (`session.rs`: bounded worker, batched writes, WAV per stream, startup check, `stop_before_exit`, dual level meter)                                             | **Adapt**                | 5–7                       | Swap their loudness chunker for Kusema's Silero `chunking.rs`. **Don't drop chunks**: queue to disk or retranscribe gaps from the WAV. Encrypt or delete audio as our retention plan says. Add the consent reminder before `start`.                                    |
| 4   | Store (`store.rs`: schema with speaker columns from the start, FTS5 with triggers, batched append, paged reads, delete after commit, `reconcile_interrupted`, WAV header repair) | **Adapt**                | 3–4                       | Add encryption (our own design; SpeakoFlow has none) and retention. Check that FTS5 still works with whatever encryption we choose.                                                                                                                                    |
| 5   | Notes (`summarize.rs`: `NotesBudget`, `split_into_windows`, `group_partials`, the prompt builders, the shared rules, `sanitize_notes`, `looks_like_echoed_prompt`)               | **Adapt**                | 3–5                       | Route every call through Kusema's network policy, ledger and Privileged mode. Replace their templates with ours (general, client intake, billable time, SOAP/DAP, lecture). Keep the "no invented content" and "mark unclear" rules. Test with our small local models. |
| 6   | Questions about a meeting (`retrieve.rs` `fts_query` and `hit_ids`; the `chat.rs` system rules)                                                                                  | **Adapt**                | 2–3                       | Same network and ledger routing. Across all meetings later.                                                                                                                                                                                                            |
| 7   | Call detection (`call_detect.rs`)                                                                                                                                                | **Learn**                | 2 (if wanted)             | Only ever _offers_ to record; pair it with our consent step. Windows audio-session APIs.                                                                                                                                                                               |
| 8   | Diarization (`diarize/fbank.rs`, `cluster.rs`, `embed.rs`)                                                                                                                       | **Adapt, later stage**   | 4–6                       | Move to `ort` rc.15 loaded dynamically, without `ndarray`. Use transcribe-cpp's Silero, not `vad-rs`. Mirror the WeSpeaker model at huggingface.co/kusema with a pinned SHA-256 and CC-BY-4.0 credit. English-trained.                                                 |
| 9   | Meeting pill (`pill.rs`)                                                                                                                                                         | **Learn**                | n/a                       | Different window model from Kusema's overlay.                                                                                                                                                                                                                          |
| 10  | macOS loopback                                                                                                                                                                   | **Learn; write our own** | 3–5 (with the Mac port)   | Use Core Audio process taps, possibly through cpal ≥ 0.17, which we already have at 0.18.2. **Not BlackHole** (GPL-3.0; commercial license required). Explain the "System Audio Only" permission.                                                                      |
| 11  | Linux loopback                                                                                                                                                                   | **Learn**                | 1–2 (with the Linux port) | Their name matching is fragile; query PulseAudio/PipeWire for the monitor of the default sink.                                                                                                                                                                         |
| 12  | GNOME Wayland → XWayland switch (`main.rs:100-161`)                                                                                                                              | **Adapt**                | 0.5                       | Rename the opt-out to `KUSEMA_ALLOW_WAYLAND`.                                                                                                                                                                                                                          |
| 13  | Linux shortcut reach check (`shortcut/environment.rs`)                                                                                                                           | **Adapt**                | 1–2                       | Map it onto our Kusema key and shortcut engines.                                                                                                                                                                                                                       |
| 14  | macOS `tccutil` reset (`commands/mod.rs:288-320`)                                                                                                                                | **Adapt**                | 0.5                       | Use our bundle id.                                                                                                                                                                                                                                                     |
| 15  | `handy-keys` vendored fixes                                                                                                                                                      | **Learn**                | n/a                       | Compare with upstream 0.3.4 and our own `kusema_key` before the ports.                                                                                                                                                                                                 |

**Order:**

1. Items 1–4: stage 1 of Meetings. Encryption and consent are ours; build them in the same pass.
2. Items 5–6: stage 2, with our own templates and export.
3. Stage 3 hardening, our own work: Bluetooth and echo (headphone guidance first), retention.
4. Items 7–8 when "Later" comes up.
5. Items 10–15 when the Mac and Linux ports start.

**Don't take:**

- the SpeakoFlow name, logo, icons, wordmark, GIFs, sounds and fonts;
- the SpeakoFlow Mini model and its dataset;
- `mp3lame-encoder` / LAME (LGPL-3.0);
- `kokoro-js` and `phonemizer`, which embed GPL-3.0 eSpeak NG;
- `vad-rs` (no license file);
- the bundled `silero_vad_v4.onnx` and `gigaam_vocab.txt`, which have no license files;
- BlackHole, or anything that requires it;
- the `xcap` screenshot path;
- `feedback-worker/`;
- the unverified runtime downloads (`llama-server`, the WeSpeaker model) without our own pinned hashes and mirror.
