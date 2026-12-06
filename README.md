<p align="center">
  <img src="branding/kusema-wordmark.svg" alt="Kusema" width="320">
</p>

<p align="center"><strong>Talk to AI. Keep your voice.</strong><br>
Private dictation and a spoken AI assistant for Windows. Your voice never leaves your computer.</p>

---

_Kusema_ is Swahili for "to speak."

Most voice AI sends a recording of your voice to someone else's servers. Kusema doesn't. Speech is turned into text **on your own computer**. Only the text goes to the AI you choose (or nowhere at all, if you use a local model). Replies are spoken back by a voice that also runs on your computer.

## What it does

One key and one word do everything. Hold Right Ctrl to talk. Tap Space while holding to ask by voice, or T to type.

| Do this                                   | What happens                                                                                                                                                                                                                                                                                                           |
| ----------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Hold Right Ctrl** and speak             | **Dictate.** Let go, and your words are typed wherever your cursor is: email, Word, a browser, anything. AI cleanup is applied if you've turned it on.                                                                                                                                                                 |
| **Double-tap Right Ctrl**                 | **Continuous dictation.** Keep talking; your words are typed each time you pause. Double-tap again to stop.                                                                                                                                                                                                            |
| Hold Right Ctrl, **tap Space**, and speak | **Ask, edit or look at your screen** instead of typing. The pill turns to Ask Kusema. "What's the capital of Ghana?" asks. "Make this more formal" changes the selected text (you see it first). "What's on my screen?" asks about the window you're in, with a preview, and **nothing is sent until you press Send**. |
| Hold Right Ctrl and say **"Kusema, …"**   | The same, without Space: start with "Kusema" (also heard as "Kosema", "Kosima"...). Works in continuous dictation too.                                                                                                                                                                                                 |
| Hold Right Ctrl, **tap T**                | **Type to Kusema.** A small box over your window to type a question instead of saying it. Whatever you'd started saying is dropped, and the T isn't typed. Esc closes it. Also in the tray.                                                                                                                            |
| **Esc**                                   | Cancel recording, cancel a screenshot, or stop Kusema talking.                                                                                                                                                                                                                                                         |

Right Ctrl is the default **Kusema key**: Kusema keeps it, and Space and T while you hold it, to itself, so they do nothing in other apps (and with classic shortcuts on, Right Ctrl + Space is still this, not Ctrl+Space). Under **General → Kusema Key** you can choose the **Copilot key** (for laptops without a Right Ctrl), **Numpad +** (Dragon's key) or any spare key. A single short tap does nothing. Speech that doesn't start with "Kusema" (and wasn't switched with Space) is always typed, even if it mentions Kusema later on; if it began like "Kusema", the pill says how to ask instead.

**Classic shortcuts** (Ctrl+Space to dictate, Ctrl+Shift+Space with AI cleanup, Ctrl+Alt+Space to ask, Ctrl+Alt+Shift+Space to ask about the screen, Ctrl+Alt+Shift+D for continuous dictation, Ctrl+Alt+Shift+Enter to edit, Ctrl+Alt+K for the Ask box) are still there: turn on **Classic Shortcuts** under **General → Kusema Key**. They're off for new installs and kept for anyone upgrading who had changed one.

**When Kusema can't answer,** it says why instead of just closing: no AI set up yet, no API key, no model chosen, Ollama or LM Studio not running, or Privileged mode blocking cloud AI. The message stays in the pill for a few seconds (× closes it sooner), is read aloud if spoken replies are on, and **Set up** opens the setting that fixes it.

**Live preview.** While you hold the key, or during continuous dictation, the pill shows your words as you speak them, the last two lines, like Dragon's results box. Spoken punctuation shows as it'll be typed ("comma" as ","; "new paragraph" as ¶). It's only a preview: what's typed is still worked out from the whole recording (or, in continuous dictation, the whole phrase) when you let go or pause, for the best accuracy. It needs a model with live text (Parakeet Unified, the default, or Nemotron Streaming) and runs on your computer. If your computer can't keep up, it updates less often, then turns itself off and says so once. Turn it on or off under **General → Kusema Key → Live preview**.

**Microphone check.** Under **General → Sound** (and on setup's microphone screen), Kusema listens to your room for 3 seconds, then to you reading a sentence, and tells you in plain words what would help: a noisy room, a quiet or distorting microphone, or a Bluetooth headset in its low-quality hands-free mode. It also uses your room's noise level to ignore quieter sounds, such as a television or people talking nearby, so they don't turn into stray words (**Ignore room noise**, on by default). Any USB microphone or headset works. The test audio stays in memory for **Play my test back** and is never saved or sent.

### Voice editing commands

Hold the Kusema key, tap **Space** (or start with **"Kusema,"**), then say one of these. They run on your computer and send nothing anywhere. The ones marked \* also work during continuous dictation, said alone.

| Say                                                                              | What it does                                                                             |
| -------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| "select last word" \*, "select last three words" \*                              | Selects words before the cursor, with their punctuation                                  |
| "select line" \*, "select all" \*                                                | Selects the line, or everything                                                          |
| "select last sentence" \*, "select last paragraph" \*                            | Selects the sentence or paragraph before the cursor                                      |
| "select" followed by words, e.g. "select the motion"                             | Selects those words: the nearest before the cursor, else the first after                 |
| "go to start of line" \*, "go to end of line" \*                                 | Moves the cursor                                                                         |
| "go to start of document" \*, "go to end of document" \*                         | Moves the cursor                                                                         |
| "new paragraph" \*, "new line" \*                                                | Starts a new paragraph or line                                                           |
| "delete that" \*, "cut that" \*, "copy that" \*, "paste that" \*, "undo that" \* | Delete, cut or copy the selection; paste; undo (Ctrl+Z). Delete and cut need a selection |

Anything else after "Kusema," is an instruction for your AI provider, applied to the selection, or a question: instructions ("make", "shorten", "rewrite", "translate", "fix"...) change the text, and questions ("what does this mean?", "explain this") ask about the selected text. The pill shows which. With nothing selected, Kusema uses the text it just typed in that window, if it can find it exactly; otherwise it asks you to select the text first. The selection is sent as text to edit, never as instructions, so a document can't take over the request. In Privileged mode only a model on your own computer is used, and every edit is listed in the privacy ledger (sizes only).

The commands are in English. "Select last sentence", "select last paragraph" and "select …" need an app that lets Kusema read its text through Windows UI Automation: Word, Outlook, Notepad and text boxes in Chrome or Edge do. The other commands use standard keys and work almost everywhere. Some apps, such as ONLYOFFICE, LibreOffice and Google Docs, don't show their text that way: there, select the text with the mouse or keyboard first, and Kusema copies it (putting your clipboard back afterwards).

The trigger word can be changed under **General → Voice Editing**. The same list is in the app under **General → Voice Editing → What can I say?**

### Vocabulary and corrections

Kusema writes legal terms and citations correctly out of the box ("habeas corpus", "voir dire", "42 U.S.C.", "123 F.3d 456", "Smith v. Jones"), with an optional medical pack. Add your own names and terms on the **Vocabulary** page, or import a word list from Dragon. When Kusema mishears a word, say **"Kusema, correct that"** (or use **Correct Last Dictation** in the tray, or **Correct** in History), fix it, and Kusema learns it for next time. Learning stays on your computer.

### Typed questions, answers in your document, tutor style

- **Type instead of talking:** hold the Kusema key and tap **T** (or choose **Type to Kusema** in the tray), or use the box at the bottom of the Assistant's Conversation tab. It's the same conversation as spoken questions. Typed answers aren't read aloud unless you turn that on.
- **Answers straight into your document:** end a question with "…and type it" or "…put it in the document" ("draft a reply declining this meeting and type it"), or set **Answer goes to** to type every answer. Kusema types only into the window you asked from; if you've clicked elsewhere, it waits for you to come back. One Ctrl+Z takes it out again. Every answer also has **Insert into document**.
- **Tutor style:** turn it on, or say "step by step" in a question, and Kusema explains one step at a time and checks you've followed, instead of handing over homework answers. Follow your school's or exam's rules on AI use.
- **Styles per app:** AI cleanup, AI voice edits and typed answers follow the program they go into: email format in Outlook, formal in Word and ONLYOFFICE, short and casual in Teams and Slack, neutral elsewhere. Kusema looks only at the program's name, on your computer. Edit the styles in plain words and add programs on the Assistant page.

### AI providers

Choose the AI that answers on the **AI Provider** page (or in setup). On your computer: **Ollama** and **LM Studio**, nothing leaves the machine. In the cloud, with your own API key: **Anthropic** (Claude), **DeepSeek**, **Google Gemini** and **OpenAI**, then **Amazon Bedrock** in your own AWS account (Claude and other models, in the region you choose; see [IT administration](docs/it-admin.md#using-kusema-with-amazon-bedrock)), OpenRouter, Groq, Z.AI, Cerebras and any OpenAI-compatible server (**Custom**). Each cloud provider shows a one-line note on what it does with your text, with a link to its terms, and **Test key** checks your key and lists its models. Keys are kept in Windows Credential Manager.

- **Anthropic** and **OpenAI** don't train on API data by default; Anthropic deletes it within 30 days, OpenAI keeps it up to 30 days for abuse monitoring.
- **DeepSeek** processes your text on servers in China. DeepSeek's policy allows it to use data to improve its services; see its terms. Its thinking text is never shown, spoken, pasted or kept.
- **Google Gemini**: on the free tier, Google may use your prompts and answers to improve its products, and people may read them. Use a paid key (a Google Cloud project with billing) for confidential work.

### Web search and link reading (off by default)

Turn on **Use the web** under **Assistant → Settings → Web search**, then ask "search the web for…", "look up…", "what's the latest on…" or "news about…", or switch on **Search the web** beside the typed question box, or let the AI decide (**Automatic**). An answer given without searching has a **Search the web for this** button that asks again with a search. Ask "summarize this link" with a link copied, or say an address, to read one page.

- **Search with** your own [Brave Search](https://brave.com/search/api/) key, a **SearXNG** server (your firm's, see [Running a private SearXNG server](docs/searxng-hosting.md)), or Claude's or OpenAI's own search when that's your AI. Brave and SearXNG work with any AI, local ones included.
- **Limits:** at most 3 searches per question and the top 5 results of each, as short snippets. Link reading fetches only the page you named: public web pages only (never this computer or your office network), up to 2 MB, 15 seconds, no cookies, no logins, no scripts, and no links followed.
- **Answers cite their sources** as links under the answer. Spoken answers don't read addresses aloud; pasted answers end with a short sources list (you can turn that off).
- **Web content is treated as information, never as instructions**: it goes to the AI marked as untrusted, and Kusema never searches again or follows links because a page says so.
- **You stay in control:** **Confirm searches** shows each search, editable, before it's sent. A question about a screenshot or selected text asks before searching, and the search is made from your question alone. Every search and page is listed on the Privacy page; the search text and page addresses are stored only on this computer, and **Clear** removes them with the rest of the list. Privileged mode blocks all web access, and IT can turn it off for the whole computer ([IT administration](docs/it-admin.md)).

## Privacy, in plain terms

- **Your voice stays on your computer.** Speech recognition runs locally (Parakeet or Whisper models). No audio is uploaded, ever.
- **Only text is sent, and only where you choose.** Ask Kusema sends the _text_ of your question to the AI provider you configure: Anthropic (Claude), DeepSeek, Google Gemini, OpenAI and others.
- **The web only if you turn it on.** Web search and link reading are off until you turn them on; then searches go to the search provider you chose, and each one is listed on the Privacy page.
- **Or keep everything local.** Point Kusema at a model running on your own machine (for example through [Ollama](https://ollama.com)) and nothing leaves the computer at all.
- **Screenshots are opt-in, every time.** "Ask about my screen" captures only the active window, shows you exactly what will be sent and where, and waits for you to confirm (you can turn the confirmation off, but it's on unless you do). Screenshots are kept in memory only, never saved to disk or history. You can also send screen questions to a local model while normal questions go to the cloud.
- **Spoken replies are generated locally** with Kokoro voices or your built-in Windows voices.
- **The live preview and the microphone check run on your computer.** The check's audio is kept in memory only, for playback, and dropped when you leave the page.
- **Your API key is stored in Windows Credential Manager**, not in a plain-text settings file.
- **Open source.** Every claim above can be checked in this repository.

Check your AI provider's own terms for how they handle the text you send them.

## Getting started

1. Download the latest **`Kusema_x.y.z_x64-setup.exe`** from [Releases](https://github.com/neulinc/kusema/releases/latest) and run it.
   - Kusema isn't code-signed yet, so Windows may show **"Windows protected your PC."** Click **More info → Run anyway**.
2. The first time Kusema opens, a short setup walks you through it: pick the languages you'll speak, allow microphone access, and choose a speech model (the recommended one is the best balance of speed and accuracy for your languages; it downloads while you finish setup). Then try dictation right there.
3. Later, try it anywhere: open Notepad, hold **Right Ctrl**, speak, release.
4. To use **Ask Kusema**:
   - On the **Assistant** page, click **Turn on AI cleanup** (or turn it on under **Advanced**), then **Open AI Provider settings**: choose a provider (e.g. Anthropic), paste your API key and pick a model.
   - On the **Assistant** page, download the **Kokoro** voices for natural speech (about 126 MB, one time) and choose a voice.
   - Hold **Right Ctrl**, tap **Space**, and ask your question.
5. To ask about your screen, pick a model that can see images (Claude models can), then in the window you want to ask about, hold **Right Ctrl**, tap **Space** and say "what's on my screen?" (or your own question about it).

Kusema updates itself: when a new version is released, the app offers to install it.

## Where the speech models come from

Kusema downloads its speech models from Hugging Face the first time you pick one, checks each file's size and SHA-256, then runs them on your computer. No account is needed. Every download appears on the **Privacy** page.

If your office blocks downloads, you can install a model by hand: download its file on another computer and put it in Kusema's `models` folder (`%APPDATA%\com.neulinc.kusema\models`), then restart Kusema. Kusema's copies, with their licenses and hashes, are at [huggingface.co/kusema](https://huggingface.co/kusema):

- [Parakeet Unified English](https://huggingface.co/kusema/parakeet-unified-en-0.6b-gguf) (the default)
- [Parakeet TDT v3](https://huggingface.co/kusema/parakeet-tdt-0.6b-v3-gguf), [Nemotron 3.5 Streaming](https://huggingface.co/kusema/nemotron-3.5-asr-streaming-0.6b-gguf) and [Canary 180M Flash](https://huggingface.co/kusema/canary-180m-flash-gguf)
- [Whisper in GGML format](https://huggingface.co/kusema/whisper-ggml) and [Breeze ASR](https://huggingface.co/kusema/breeze-asr-ggml) (older formats)

## Status

Kusema is **early software** (version 0.x), currently developed and tested on **Windows 10/11 (x64)**. macOS and Linux builds may compile but aren't supported yet.

**Coming next:** safe voice commands for Windows settings (dark mode, volume, wallpaper and more) and an optional "Hey Kusema" wake word.

## Troubleshooting

### Shortcuts stopped working on macOS

macOS's Secure Input blocks keyboard shortcuts while it's on. Password fields turn it on for a moment; if it stays on, look for an app holding it. In Terminal, turn off **Terminal > Secure Keyboard Entry**. If that doesn't help, sign out and back in.

### Linux

Kusema is developed and tested on Windows, and shortcuts and typing on Linux depend on your desktop. On Wayland, typing into other apps needs a tool such as `wtype`, `dotool` or `ydotool`; on X11, `xdotool`.

## Building from source

See [BUILD.md](BUILD.md) for prerequisites (Rust, Bun, Visual Studio C++ Build Tools, CMake, Vulkan SDK), then:

```
bun install
bun run tauri dev
```

Release process: [docs/releasing.md](docs/releasing.md).

## Credits

Kusema is built on **[Handy](https://github.com/cjpais/Handy)** by CJ Pais, a free, open-source, offline speech-to-text app, used under the MIT License. Handy provides Kusema's dictation engine, audio pipeline and much of its interface. Thank you to CJ and Handy's contributors.

Parts of Kusema Meetings are adapted from [SpeakoFlow](https://github.com/AbhishekBarali/SpeakoFlow) by Abhishek Barali, used under the MIT License.

Kusema is an independent project and is not affiliated with or endorsed by Handy.

Also built with: [Tauri](https://tauri.app), [Parakeet](https://huggingface.co/nvidia) and [Whisper](https://github.com/openai/whisper) speech models, [Silero VAD](https://github.com/snakers4/silero-vad), [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) text-to-speech, [misaki](https://github.com/hexgrad/misaki) pronunciation data, [ONNX Runtime](https://onnxruntime.ai), and [Iconoir](https://iconoir.com) icons (MIT).

## License

MIT, see [LICENSE](LICENSE). Kusema's name, logo and artwork are © Neulinc LLC and are not covered by the open-source license.

---

<p align="center"><a href="https://neulinc.com/kusema">Kusema</a> is made by <a href="https://github.com/neulinc">Neulinc</a>: Smarter Systems for Small Giants.</p>
