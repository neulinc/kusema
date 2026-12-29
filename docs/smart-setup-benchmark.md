# Smart setup, build step 1: local AI measurements

Run 2026-12-28/29. For the design, see [smart-setup-design.md](smart-setup-design.md). Fictional meetings only; no real data.

## The test computer

- **Laptop:** AMD Ryzen 5 5600H (6 cores, 12 threads, AVX2), **27.9 GB RAM** (about 13–16 GB free with normal apps open), page file about 4 GB.
- **GPU:** NVIDIA GTX 1650 with **4 GB** of its own memory (plus the integrated Radeon).
- **Disk:** D: has 259 GB free after cleanup (91.2 GB of test models deleted); C: has 15.5 GB free.
- **Tier:** this is a "Strong" computer in the proposal (no GPU tier: the card has under 8 GB). Every model below ran on the CPU. No model of 8B or more fits on the 4 GB card. **GPU-tier numbers are untested on this hardware.**

## What went wrong, and what changed

Late on 2026-12-28 the computer froze. Windows logged "low virtual memory" warnings from 23:22 to 23:57, while I loaded Mistral Small 3.2 24B (14.3 GB) and Granite 4.0-H-Small (19.5 GB). I hadn't checked free memory first. llama.cpp's default weight repacking copies a model into private memory, on top of the file.

- **Every run stopped.** No llama process is left.
- **Models that can't be tested safely here were deleted:** Qwen3.6 35B-A3B, Granite 4.0-H-Small, Mistral Small 3.2 24B, and the 9B conversion's 36.8 GB intermediate file.
- **The test runner now checks before loading.** It refuses to load unless the model file plus context leaves 4 GB free, and stops the server if free RAM drops under 3 GB.
- **The product gets a real safeguard:** [design section 3a](smart-setup-design.md#3a-memory-safeguard-required).

**Untested on this hardware** (too large to run with 4 GB to spare):

- Qwen3.6 35B-A3B (20.5 GB).
- Granite 4.0-H-Small (19.5 GB).
- Mistral Small 3.2 24B (14.3 GB). Its two notes from the run that froze the computer are discarded.

The 35B did complete one earlier run, before the freeze. That run happened under memory pressure (Windows logged warnings), so it isn't safe and isn't used for any decision. It's in the appendix only because it shows what a model of that size can do.

## How it was measured

- **Runtime:** llama.cpp b13759 (CPU build), Q4_K_M files, temperature 0.2, fixed seed.
- **Notes:** Kusema's own notes pipeline (same rules, splitting and merging, from `meetings/notes.rs`), plus a draft Stage 3 rule asking for a `[mm:ss]` on every item. Harness: `src-tauri/src/meetings/local_ai_bench_tests.rs`, an ignored test.
- **Four fictional meetings,** each with an answer key ([scripts/bench/local_ai/](../scripts/bench/local_ai/)):
  - a law intake (8 min);
  - a clinic visit (5 min);
  - a project meeting (10 min, with a decision changed at the end);
  - a strategy call (3 min).
    42 key action items in all.
- **Notes were scored by hand against the key:**
  - **invented:** claims the meeting doesn't support;
  - **missed:** key action items left out;
  - **wrong:** wrong owner, date or number.
    Uncited items and citations to times that don't exist were counted automatically.
- **Correction pass:** a draft prompt ("fix mishearings and names only, no rewording"), with a vocabulary list, on three meetings with 55 typical mishearings planted. Scored automatically against the clean text: any change away from a planted error counts as a wrongly changed word.
- **Small sample:** four meetings, one run each. The numbers show clear differences between models, not precise rates.

## Speed (this CPU)

| Model                  | File   | Reading (tok/s) | Writing (tok/s) | Notes, all 4 meetings | Estimate: 1-hour meeting |
| ---------------------- | ------ | --------------- | --------------- | --------------------- | ------------------------ |
| Qwen3.5 4B             | 3.0 GB | 60 (49 in use)  | 11 (10 in use)  | 13 min                | 6–8 min                  |
| Qwen3.5 9B (our build) | 5.8 GB | 33 (35 in use)  | 6.5 (6.7)       | 15 min                | 9–10 min                 |
| Granite 4.2 8B         | 5.3 GB | 34 (30 in use)  | 7.9 (5.0)       | 21 min                | 10–12 min                |
| Ministral 3 8B         | 5.2 GB | 35 (32 in use)  | 8.3 (5.6)       | 16 min                | 10–12 min                |

- The first speed in each pair is llama-bench (pp512 / tg128); "in use" is the measured average across the real notes runs.
- **Context:** the 4B ran its notes at 8k, the others at 16k. All four meetings still fit in one part at 8k.
- **One-hour estimates** are worked out from these speeds (about 12k tokens in), not measured.
- **GPU:** the 4B fully on the GTX 1650 reads at 420 tok/s and writes at 31 tok/s. Nothing larger fits on that card.
- **Dictation cleanup on CPU is slow.** Today's cleanup prompt is about 600 tokens, so a short dictation takes about 20 s with the 4B and 30 s with the 9B. The prompt puts the transcript _before_ the instructions, so llama.cpp can't reuse the instructions between requests. Moving the instructions first should bring this to about 5–10 s on CPU. **Design change for step 3.** (Measured in step 3: better instruction-following, no speed gain on Qwen3.5. See "Dictation cleanup" below.)

## Meeting notes

| Model          | Invented | Missed (of 42) | Wrong | Items without a time | Times that don't exist |
| -------------- | -------- | -------------- | ----- | -------------------- | ---------------------- |
| Qwen3.5 4B     | 4        | 7              | 5     | 2%                   | 2                      |
| Qwen3.5 9B     | 3        | 3              | 5     | 34%                  | 4                      |
| Granite 4.2 8B | 7        | 5              | 10    | 50%                  | 2                      |
| Ministral 3 8B | 7        | 2              | 4     | 32%                  | 0                      |

**What the errors looked like:**

- **Invented specifics.**
  - The 4B, the 9B and Ministral all added a year that was never said ("November 2024", "November 2023"). Ministral put a year on every date.
  - Several invented contact details and client goals.
  - Granite and Ministral turned "Thursday" and "after the holidays" into exact dates.
- **Swapped owners.**
  - Every model except the 4B said Rachel would book her own travel, when she told You to.
  - Several gave the contrast colors to the wrong person.
  - Granite labelled every action item **Unassigned**, with the owner in brackets.
- **Output rules broken.** Granite added commentary ("Note: …") to two notes and wrapped action items in code formatting.
- **Citations.** The 4B cited almost everything. The 9B, Granite and Ministral left a third to a half of their items uncited, mostly the facts.

**Splitting a meeting into parts makes every model worse.** This happens when the transcript doesn't fit the context. I forced two parts at 6k context:

- **9B on the project meeting:** 16 of 31 items came out "Unassigned" although the recap names every owner. It added duplicates and four invented "confirm…" tasks, and kept a decision the meeting later reversed (January 29 instead of February 5).
- **Ministral:** kept the reversed date too, gave Priya's fix to Tom, and invented "Tuesday, January 2".
- **Granite:** marked everything Unassigned again.

A real one-hour meeting (about 9,000 words) is split into three parts at 16k context. So the context size matters as much as the model.

**Context memory differs a lot by model** (working set on this computer):

| Model          | 16k     | 32k     | 64k        |
| -------------- | ------- | ------- | ---------- |
| Qwen3.5 4B     | 5.3 GB  | 5.8 GB  | 6.8 GB     |
| Qwen3.5 9B     | 8.7 GB  | 9.2 GB  | 10.2 GB    |
| Ministral 3 8B | 10.4 GB | 12.5 GB | 16.9 GB    |
| Granite 4.2 8B | 11.2 GB | 13.7 GB | won't load |

Qwen3.5's design makes a long context cheap: 64k costs only 1.5 GB more than 16k. That avoids splitting for most meetings.

## Transcript correction pass (draft Stage 3 prompt)

| Model          | Mishearings fixed | Correct words changed | Words added                | Lines lost |
| -------------- | ----------------- | --------------------- | -------------------------- | ---------- |
| Qwen3.5 4B     | 45 / 55           | 0                     | 0                          | 0          |
| Qwen3.5 9B     | 48 / 55           | 2                     | 5                          | 0          |
| Granite 4.2 8B | 25 / 54           | 41                    | (text moved between lines) | 1          |
| Ministral 3 8B | 48 / 55           | 2                     | 4                          | 12         |

**What the failures looked like:**

- **9B:**
  - Changed "Devon from **days**" to "Devon from **Ferris Road**", which changes the meaning.
  - Added vocabulary words that weren't said ("Brightwater **Logistics**", "contingency **fee**", "Marisol **Reyes**").
- **Granite:**
  - Moved the client's account of her firing into the lawyer's line.
  - Changed a misheard "**penicillin**" into "**monofilament**", a different term from the vocabulary list, on the allergy line.
- **Ministral:**
  - Deleted all of the patient's lines from the second half of the clinic visit. A rerun did the same.
  - Bolded vocabulary words.
- **4B:** the safest. Where it failed, it left the mishearing in place ("Mary Sol", "re-vote"), or replaced it with another garble.

**Implication for Stage 3:** none of these can be trusted to apply corrections on their own. The correction pass should:

- show its changes for the user to accept or reject;
- automatically reject an output that drops, merges or reorders lines, or changes timestamps;
- reject a change outside the words that sound like a vocabulary term;
- reject words that weren't said (insertions).

## US/EU models

**Neither US/EU model that fits this computer meets the notes minimum.**

- **Ministral 3 8B** (Mistral, France, Apache-2.0) is the better of the two:
  - notes about as good as Qwen3.5 9B, with the fewest missed items;
  - context memory is expensive;
  - it deletes lines in the correction pass, so it must not be used for that.
- **Granite 4.2 8B** (IBM, US, Apache-2.0) did worst at both tasks. Not recommended.
- **The larger candidates are untested on this hardware:**
  - Granite 4.0-H-Small (32B mixture-of-experts, 19.5 GB, Apache-2.0);
  - Mistral Small 3.2 24B (14.3 GB, Apache-2.0).

## The notes minimum

The proposed minimum ("8B parameters") doesn't separate good from bad. Every model that fits this computer invented 3–7 items and got 4–10 wrong across four short meetings. The 4B was no worse overall than the 8–9B models: more missed items, but the best citations, and the only one with zero bad changes in correction.

## 9B build (quantized ourselves)

- **Source:** `Qwen/Qwen3.5-9B` at revision `c202236235762e1c871ad0ccb60c8ee5ba337b9a` (Apache-2.0). The safetensors files were checked against the Hub's SHA-256s.
- **Tools:** llama.cpp `b13759` (`fb64e154a6a6a0615c3520a5c24559a80794fd2d`), Python 3.14.3, torch 2.11.0+cpu, transformers 4.57.6.
- **Commands:**
  ```
  python convert_hf_to_gguf.py Qwen3.5-9B --outtype f32 --outfile Qwen3.5-9B-F32.gguf
  llama-quantize Qwen3.5-9B-F32.gguf Qwen3.5-9B-Q4_K_M.gguf Q4_K_M
  ```
  F32 rather than BF16: the converter's BF16 path ran out of memory here. The conversion from BF16 to F32 is exact, so the result is the same.
- **Result:** `Qwen3.5-9B-Q4_K_M.gguf`, 5,832,000,192 bytes, SHA-256 `da5a9208a944a08b8fa75dd177c83356f52bbb7125d9e901ac0aa82ccd38c1fd`.
- **Reproducible:** quantizing twice gave byte-identical files.
- The converter warned that transformers 4.57.6 doesn't know Qwen3.5 (it read `config.json` directly instead). The model behaved normally in every test.

## Firewall and Defender

- **Firewall:** `llama-server.exe` (Vulkan build) listened on `127.0.0.1:18181` only. There was no firewall prompt window, no new firewall rule (709 before and after) and no firewall event while it ran. Windows Firewall has "notify on listen" on for all profiles, so a prompt would have appeared for a non-loopback address.
- **Defender:** real-time protection on, signatures from 2026-12-28. A custom scan of the zip and of all 53 extracted files found **no threats**.
  - The llama.cpp binaries are **not code-signed**. Downloading them inside the app adds no "downloaded from the internet" mark, and a child process isn't checked by SmartScreen.
  - Other antivirus products may still be wary of unsigned binaries. Our own hash check before every start is the protection either way.

## Build step 3: extract mode, correction review, cleanup order (Qwen3.5 4B)

Measured 2026-12-29 on the same computer with the built-in runtime settings (`--no-repack`, 32k context, one pass per meeting, the memory check and watchdog on). Runs: `qwen35-4b-step3` and `qwen35-4b-step3b` (after the prompt change below).

### Extract-mode notes

The 4B picks transcript lines and quotes them under the template's headings; Kusema checks every line against the transcript and drops any that don't match.

| Meeting (lines)    | Run 1: kept (distinct) | Run 2: kept | Dropped (both runs) | Key facts found (run 1 / run 2) | Key actions found (run 1 / run 2) | Time (run 2) |
| ------------------ | ---------------------- | ----------- | ------------------- | ------------------------------- | --------------------------------- | ------------ |
| Law intake (71)    | 56 (38)                | 58          | 0                   | 15/15 · 14/15                   | 9/10 · 9/10                       | 485 s        |
| SOAP visit (57)    | 71 (55)                | 29          | 0                   | 13/13 · 9/13                    | 9/9 · 8/9                         | 162 s        |
| Project (82)       | 45 (44)                | 71          | 0                   | 6/9 · 9/9                       | 10/14 · 13/14                     | 487 s        |
| Strategy call (30) | 31 (29)                | 29          | 0                   | 6/6 · 6/6                       | 9/9 · 9/9                         | 107 s        |

- **Invented items: none.** Across both runs and all four meetings no line had to be dropped: every quoted line, time and speaker was the transcript's own. Nothing paraphrased reaches the notes, so there are no invented dates, owners or amounts to flag.
- **Wrong items: placement, not content.** The 4B files lines by speaker more than by meaning. On the SOAP visit it put the patient's lines under Subjective and most of the clinician's under Objective, including the metformin change (Plan), and put "Sounds good." under Assessment. Short answers ("No.") are quoted without the question they answer.
- **It quotes too much.** Run 1 quoted nearly the whole visit (55 of 57 lines) and the whole strategy call. Run 2 asks for "at most about a third of the lines": the visit halved, but the 4B ignored the number on the two long meetings (58 and 71 lines). The number stays in the prompt; it is not a fix.
- **Repeats removed.** Run 1 quoted 18 lines twice under different headings. Kusema now keeps a repeated line only under the later heading (the template's conclusions: Plan, Next steps, Action items).
- **Length is now capped in code:** at most 6 lines under each heading, the ones most relevant to that heading (its own words and cue words, numbers and dates, commitments; short filler counts against a line), on a tie the model's order. A line cut under one heading can still stay under another the model also put it under. The verbatim check and the facts check are unchanged.
- **Conclusion:** extract mode is safe (no invented content) but rough (long, loosely sorted). The "Draft, check against the transcript" line is needed; full notes stay with a 30B-class model or cloud AI, as decided.

### Correction pass with the review rules

| Run       | Mishearings fixed | Correct words changed | Lines lost | Changes the review rejected                                                                         |
| --------- | ----------------- | --------------------- | ---------- | --------------------------------------------------------------------------------------------------- |
| Step 1 4B | 45 / 55           | 0                     | 0          | (no review then)                                                                                    |
| Step 3 4B | 44 / 55           | 0                     | 0          | 3: "tour of a" → "torcet" (not sound-alike), two deletions of "the" next to a misheard "deposition" |

- Every rejection was a change that should not be applied. No real fix was rejected.
- Writing the regression tests from the real Granite, Ministral and 9B replies found one rule that was too strict: a key-length limit of 1.4× rejected "poetry" → "podiatry". Added words are now caught directly (a shorter run of the new words sounds at least as much like the original, as in "Mary Sol" → "Marisol **Reyes**" or "Bright Water" → "Brightwater **Logistics**"), and the length limit is a 2× backstop.

### Dictation cleanup: instructions before the transcript

Five fictional dictations, each sent twice, with today's default cleanup prompt (about 300 tokens):

| Order              | New dictation (each) | Same dictation again | Followed the instructions                                                                                                                             |
| ------------------ | -------------------- | -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| Transcript first   | 7.0–8.3 s            | 1.4–2.3 s            | 4 of 5: "please draft a letter to opposing counsel saying we will respond…" came back as "We will respond to the discovery requests by January 20th." |
| Instructions first | 7.2–8.4 s            | 7.2–8.4 s            | 5 of 5                                                                                                                                                |

- **Quality: instructions first is better.** With the transcript first, the 4B treated a dictated request as an instruction to itself. With the instructions first it cleaned the text it was given. Kept.
- **Speed: no gain on Qwen3.5.** The expected saving came from reusing the instructions between requests. Qwen3.5's hybrid (recurrent) layers let llama.cpp reuse only an identical prompt, not a shared start, so every new dictation reads the whole prompt (about 6 s of the 7–8 s). The "same dictation again" speed-up with the transcript first is only that identical-prompt reuse; it doesn't happen in real use. This run measured the prompt at about 300 tokens, against the 600 estimated in step 1, which is why a dictation takes 7–8 s here rather than 20 s. A shorter default prompt is the remaining way to speed cleanup up on CPU.

## End-to-end run in the app (before v0.6.0-beta.3)

Measured 2026-12-29 in an isolated debug build on the same computer: first-run setup simulated as a Standard computer (16 GB, 6 threads, 11 GB free), role Law, recommendation accepted. Downloads came from the pinned mirrors and were checked against their SHA-256. Dictation used fictional speech (Windows text-to-speech) through a debug-only command, with no microphone.

| Step                                                                | Time                                                         |
| ------------------------------------------------------------------- | ------------------------------------------------------------ |
| Speech model (Parakeet English, 697 MB), Accept to ready            | 18 s alone; 30 s while the AI also downloaded (now in order) |
| First dictation after that (13 s of speech)                         | 0.5 s                                                        |
| Built-in AI (runtime and Qwen3.5 4B, 2.9 GB)                        | 2 min 12 s – 2 min 29 s                                      |
| Built-in AI start (8k context, memory check passed with 11 GB free) | 7–10 s                                                       |
| Dictation cleanup: first, with the start                            | 21 s                                                         |
| Dictation cleanup: after that (and the timing after the download)   | 1.4–1.8 s                                                    |
| Extract notes, Law intake (71 turns, 8 headings)                    | 3 min 9 s                                                    |
| Basic tier speed check (Parakeet, 3 s of made-up speech)            | 0.1 s: 29.7× real time, Parakeet kept                        |

- The 4B runs on this computer's GTX 1650 (llama.cpp offloads to the graphics card by itself), which is why cleanup took 1.4–1.8 s here, not the 7–8 s measured on the processor. The figure next to the switch is what each computer measures.
- Cleanup turned "Thursday, no sorry, Wednesday at 10 can you send her…" into "…to Wednesday at 10. Please send her…" and added nothing.
- Extract notes: every line verbatim; the cap cut three headings to 6 lines (from 8, 7 and 10). Placement is still rough (the client's age under contact details).
- Found and fixed in this run: the AI downloaded alongside the speech model (setup now waits for the speech model); cleanup did nothing with no prompt picked (it now uses the default); SkipSetup ran twice under React's development double run and started each download twice (now once per launch); the SkipSetup download question was sent before the page could show it (now asked once the app has drawn); SkipSetup without ApproveDownloads had already approved the accuracy model's download (now only with the others).

## Appendix: the 35B run (not safe on this computer; not used for decisions)

Qwen3.6 35B-A3B ran once (with `--no-repack`, before the freeze) while Windows logged low-memory warnings.

- **Notes:** invented 2, missed 1 of 42, wrong 1, 10% uncited.
- **Split runs:** held up best of all models.
- **Correction:** 51/55 fixed, no correct words changed, one word added. One bad fix: "several" (for "severance") became "**settlement**".
- **Speed:** 47 tok/s reading, 12 tok/s writing on CPU, faster than any 8–9B model, because only 3B of its weights work per word.
- **Memory:** it needs its 20.5 GB file cached in RAM, so a 32 GB computer at least.

It's the only model in these tests that came close to "reliable" notes, which is why its minimum hardware matters for the decision.
