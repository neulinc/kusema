# Kusema for IT administrators

Kusema reads a few machine-wide settings that an administrator sets for everyone who uses a computer. They're Windows policy values, so you can deploy them with Group Policy (Registry preferences), Intune (a PowerShell script or a custom configuration profile) or any tool that writes the registry. Users without administrator rights can't change them.

Kusema reads them when it starts: after changing one, restart Kusema (or sign out and back in).

## Where

```
HKEY_LOCAL_MACHINE\SOFTWARE\Policies\Neulinc\Kusema
```

| Value                    | Type        | Effect                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ------------------------ | ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `DisableWebAccess`       | `REG_DWORD` | `1`: no web search and no link reading, whatever the user's settings. The Web search settings say they're turned off by the administrator, and a question that asks for the web says the same. Questions to the AI still work.                                                                                                                                                                                                                                    |
| `DisableBetaUpdates`     | `REG_DWORD` | `1`: no beta versions. The **Get beta updates** switch (Settings → About) is hidden and Kusema only takes stable releases, even if the user had turned beta updates on. A computer already running a beta stays on it until the next stable release passes it, then updates to that.                                                                                                                                                                              |
| `HiddenProviders`        | `REG_SZ`    | AI providers to hide, by id, separated by commas. Hidden providers don't appear in the provider lists and can't be chosen. One a user had already chosen stays visible so they can switch away from it, and a question to it says it's turned off by the administrator. Ids: `kusema_local` (Kusema's built-in local AI), `ollama`, `lmstudio`, `anthropic`, `deepseek`, `gemini`, `openai`, `zai`, `openrouter`, `groq`, `cerebras`, `bedrock_mantle`, `custom`. |
| `SearxngUrl`             | `REG_SZ`    | The firm's SearXNG server, for example `https://search.yourfirm.example`. Used for every SearXNG search and shown as set by the administrator; the user can't change it. Only `http://` and `https://` addresses are accepted. See [Running a private SearXNG server](searxng-hosting.md).                                                                                                                                                                        |
| `DisableMeetings`        | `REG_DWORD` | `1`: no Meetings. The Meetings page and the tray's **Start Meeting** are hidden, and no meeting can be recorded. Meetings already on the computer stay there, encrypted, until the policy is removed and the user deletes them.                                                                                                                                                                                                                                   |
| `MaxAudioRetentionDays`  | `REG_DWORD` | The most days a meeting's audio may be kept after its transcript is final. `0`: audio is always deleted once the transcript is final. A longer choice by the user is capped at this, and audio already kept longer is deleted at the next hourly check. Transcripts and notes aren't affected.                                                                                                                                                                    |
| `RequireConsentReminder` | `REG_DWORD` | `1`: the recording-consent reminder shown before every meeting can't be skipped. Without it, a user can skip the reminder until Kusema restarts (never permanently).                                                                                                                                                                                                                                                                                              |
| `DisableKutumaSend`      | `REG_DWORD` | `1`: no **Send with Kutuma** on a meeting's notes. The button is hidden and Kusema refuses to make the copy for Kutuma. Export to Word or Markdown and Copy aren't affected.                                                                                                                                                                                                                                                                                      |
| `MeetingsLocalAIOnly`    | `REG_DWORD` | `1`: notes, questions and follow-up email drafts about a meeting may only use AI on the computer (Kusema's built-in local AI, Ollama, LM Studio or another local server; or a server on the office network where Privileged mode's office-network option allows it). Cloud AI providers are refused for meetings, and each meeting's **Local AI only** switch shows as on and locked. Dictation and the Assistant aren't affected.                                |

Values that aren't set change nothing.

### Setup and defaults

These set what a new user starts with. Each is applied once, at setup; the user can change the result afterwards (except where noted), and the policies above still win over them. For example, a `DefaultAIProvider` that `HiddenProviders` hides is ignored.

| Value                   | Type        | Effect                                                                                                                                                                                                                     |
| ----------------------- | ----------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SkipSetup`             | `REG_DWORD` | `1`: no setup screens. Kusema applies the values below, or its own recommendation for this computer for anything they don't set, and opens ready to use. The microphone check and practice can be run later from Settings. |
| `SetupRole`             | `REG_SZ`    | `law`, `healthcare`, `student` or `general`. Preselects the role in setup (or applies it under `SkipSetup`): vocabulary pack and default meeting template.                                                                 |
| `SpeechModel`           | `REG_SZ`    | A speech model id, for example `parakeet-unified-en-0.6b`, `parakeet-tdt-0.6b-v3` or `canary-180m-flash`. Used instead of the recommendation.                                                                              |
| `MeetingsAccuracyPass`  | `REG_DWORD` | `0` off, `1` on. `1` also approves the accuracy model's download (1.5 GB), so meetings never ask.                                                                                                                          |
| `LocalAIModel`          | `REG_SZ`    | `qwen3.5-4b`, `qwen3.5-9b`, `qwen3.6-35b-a3b`, `ministral-3-8b` or `none`: Kusema's built-in local AI model, used instead of the recommendation. It still only loads when the computer has the free memory for it.         |
| `DefaultAIProvider`     | `REG_SZ`    | A provider id from the `HiddenProviders` list. The AI provider new users start with; with a cloud provider, AI cleanup of dictation starts on. Keys are never set by policy: each user enters their own.                   |
| `DefaultAIModel`        | `REG_SZ`    | The model for `DefaultAIProvider`.                                                                                                                                                                                         |
| `ApproveDownloads`      | `REG_DWORD` | `1`: the models these values call for download without asking. Without it, under `SkipSetup`, Kusema asks once on first start, showing the total size.                                                                     |
| `SettingsMode`          | `REG_SZ`    | `simple` or `advanced`: the Settings view new users start with. `simple-locked` keeps everyone on Simple.                                                                                                                  |
| `OrganizationServerUrl` | `REG_SZ`    | **Reserved for a future version; not read yet.** The address of your organization's Kusema Server, once that product exists.                                                                                               |

**Built-in local AI.** Kusema can run an AI model on the computer itself (provider id `kusema_local`). It uses llama.cpp's `llama-server` (MIT license) and a model file, both downloaded only after the user (or `ApproveDownloads`) agrees to the size shown, from Kusema's Hugging Face mirror, and checked against pinned SHA-256 hashes before every start. It runs only while needed, listens only on `127.0.0.1` with a random key for each start, and stops when Kusema exits. A model only loads when it fits in the computer's free memory with 4 GB to spare; if memory runs low while it runs, Kusema stops it and says so. Models below a 30B-class write notes as quoted key lines from the transcript instead of summaries. All notes are drafts to check against the transcript. Approved downloads that haven't finished when Kusema quits start again the next time it opens. One that fails shows an error with Try again in Kusema, plus a Windows notification if Kusema isn't in front. AI cleanup of dictation with the built-in AI is turned on only if one timed cleanup on that computer takes 3 seconds or less.

Beta updates are off unless a user turns them on, and they're never offered to copies installed from the MSI package: betas are built as the setup `.exe` only. So an MSI deployment stays on stable releases with or without `DisableBetaUpdates`.

## Examples

Turn off web access on this computer (run as administrator):

```powershell
New-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'DisableWebAccess' -Type DWord -Value 1
```

Hide DeepSeek and Gemini, and set the firm's search server:

```powershell
New-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'HiddenProviders' -Type String -Value 'deepseek,gemini'
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'SearxngUrl' -Type String -Value 'https://search.yourfirm.example'
```

Turn off Meetings:

```powershell
New-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'DisableMeetings' -Type DWord -Value 1
```

Turn off **Send with Kutuma**:

```powershell
New-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'DisableKutumaSend' -Type DWord -Value 1
```

Or allow Meetings, with audio kept at most 7 days and the consent reminder always shown:

```powershell
New-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'MaxAudioRetentionDays' -Type DWord -Value 7
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'RequireConsentReminder' -Type DWord -Value 1
```

Keep everything about meetings on the computer, including AI notes:

```powershell
New-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'MeetingsLocalAIOnly' -Type DWord -Value 1
```

Set up new users for a law firm without the setup screens, with the built-in 4B model downloaded automatically:

```powershell
New-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Force | Out-Null
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'SkipSetup' -Type DWord -Value 1
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'SetupRole' -Type String -Value 'law'
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'LocalAIModel' -Type String -Value 'qwen3.5-4b'
Set-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Name 'ApproveDownloads' -Type DWord -Value 1
```

Remove all of them:

```powershell
Remove-Item -Path 'HKLM:\SOFTWARE\Policies\Neulinc\Kusema' -Recurse
```

## Meetings (beta)

Meetings records a call on the computer: the user's microphone ("You") and the computer's sound output ("Others"), kept as two separate streams. Transcription runs on the computer with a speech model the user picks for meetings (the dictation model by default). Audio is never sent anywhere.

- **AI notes, questions and email drafts.** Optional, and only when the user asks. They use AI on the computer by default (Ollama, LM Studio or another local server). If the user has chosen a cloud AI provider for meetings, Kusema first shows the provider, its address, the meeting and roughly how many characters would be sent, and sends nothing until the user confirms. Every request, local or cloud, is listed on the Privacy page (purpose "Meeting notes" or "Question about a meeting"). Privileged mode refuses cloud AI for meetings as it does everywhere, each meeting has a **Local AI only** switch, and `MeetingsLocalAIOnly` forces it for everyone. Clinical and legal templates (SOAP, DAP, client intake, billable time) produce drafts marked for review by the responsible professional; Kusema makes no compliance claim about them.
- **Accuracy pass.** After a meeting, Kusema can transcribe both streams again with a larger Whisper model (large-v3-turbo, 1.5 GB, downloaded once from Kusema's Hugging Face mirror and checked against a pinned SHA-256). It's on by default only on computers with enough memory and graphics memory, and users can turn it off. The model is never downloaded without asking: the first time, the user sees "Download the accuracy model (1.5 GB)?" and chooses Not now or Download. The meeting's audio is kept until the pass finishes, then the retention setting below applies; if the pass fails, or while the question is unanswered, the audio is kept at most one more day unless retention keeps it longer. Dictation's "translate to English" setting doesn't apply to meetings; meetings have their own, off by default.
- **Export.** Notes, and optionally the transcript, can be exported to Word (.docx) or Markdown, copied, or turned into a follow-up email draft that opens in the user's email program. Kusema never sends email itself.

- **Send with Kutuma.** If Kutuma, Neulinc's file transfer app, is installed, a meeting's notes (and optionally the transcript) can be handed to it. Kusema first warns that this makes a normal, unencrypted copy that Kusema deletes after 24 hours, the next time it's running, and the user can cancel or choose Word or Markdown. The copy goes to `%LOCALAPPDATA%\com.neulinc.kusema\outbox`. It's named by the meeting's date and a short random id (for example `Meeting 2026-12-27 k7m2qp.docx`), never the meeting's title, so client names don't show in the receiving device's file list. The document itself keeps the meeting's title as its heading, as every export does. Kusema then starts `kutuma.exe` with the file. It never picks a device or sends anything itself: the user does that in Kutuma. Outbox files are deleted once they're 24 hours old, checked when Kusema starts and every hour while it runs (so a copy lasts at most about 25 hours, or longer if Kusema isn't running). Each export is listed on the Privacy page under **Exports** ("Notes exported for Kutuma", the meeting's number, the format and the time, never the content); it follows the ledger's retention setting and **Clear**. Kusema finds Kutuma through its uninstall registry key (`{2F4B9AB7-37F7-4C43-AF6F-A4A0581E6183}_is1`, `InstallLocation`), checking the user's key, then the machine's. If Kutuma isn't installed, Kusema says so, links to https://neulinc.com/kutuma/ and exports nothing. `DisableKutumaSend` removes the button.
- **Storage.** Each Windows user's meetings are in `%APPDATA%\com.neulinc.kusema\meetings`: an encrypted SQLCipher database (transcripts, notes and the search index) and encrypted audio files (XChaCha20-Poly1305). The key is random, made on first use, and protected with Windows DPAPI for that user account. Copying the folder to another account or computer doesn't make it readable there, and if the user's Windows profile is lost the meetings can't be recovered. Kusema doesn't back meetings up.
- **When old meetings become unreadable.** Because the key is tied to the user's Windows account, these can leave existing meetings unreadable: an administrator resetting the user's Windows password (as opposed to the user changing it), moving to a new PC, or restoring the folder from a backup onto another computer or account. Users should export or copy any notes they need to keep before such a change; the Meetings page says so.
- **Audio.** By default a meeting's audio is deleted as soon as its transcript is final (after the accuracy pass, when it runs). A user can choose to keep it for 1 to 90 days (compressed and encrypted), up to `MaxAudioRetentionDays`.
- **Consent.** A reminder that recording laws vary is shown before every recording, and recording starts only after the user confirms. Kusema doesn't check or record anyone's consent: that stays the user's responsibility.

## How it relates to Privileged mode

Privileged mode is the user's own switch: it blocks cloud AI and all web access while it's on. `DisableWebAccess` is the firm's: it blocks web access always, with Privileged mode on or off. Both are enforced where Kusema's network requests are made, not only in the settings screens, and every refused request is listed on the Privacy page.

## What the web features send

When web search is on, Kusema sends search text to the search provider the user chose (Brave Search with the user's key, a SearXNG server, or the AI provider's built-in search), and reads a page only when the user names its address. Every search (provider, search text, number of results, time) and every page read (address, bytes received) is listed on the Privacy page. That list is stored only on the computer, in the same local database as the rest of the privacy ledger: it follows the ledger's retention setting, and the user's **Clear** removes it with everything else. Link reading only reaches public web pages: never this computer, the office network or link-local addresses, checked again after every redirect.

## Using Kusema with Amazon Bedrock

Kusema can use AI models in your firm's own AWS account through Amazon Bedrock. It connects to Bedrock's `bedrock-mantle` endpoint in the region you choose, with an Amazon Bedrock API key. Claude models are reached through Anthropic's Messages API on that endpoint, and other models through the OpenAI-compatible Chat Completions API. In Kusema: **AI Provider → Amazon Bedrock**, pick the region, paste the key, choose a model, then **Test connection**. Requests are listed on the Privacy page under the regional endpoint, for example `bedrock-mantle.us-east-1.api.aws`, and Privileged mode blocks them like any cloud AI. To hide Bedrock, add `bedrock_mantle` to `HiddenProviders`.

What follows reflects AWS's documentation as of November 2026; check the linked pages for changes.

### Regions

Bedrock's Mantle endpoint is available in us-east-1, us-east-2, us-west-2, eu-central-1, eu-north-1, eu-south-1, eu-west-1, eu-west-2, ap-northeast-1, ap-south-1, ap-southeast-2, ap-southeast-3 and sa-east-1, and in AWS GovCloud (US) us-gov-east-1 and us-gov-west-1 with a GovCloud account ([endpoint availability](https://docs.aws.amazon.com/bedrock/latest/userguide/endpoints-region-availability.html)). Which models a region offers varies; Kusema lists what the chosen region's endpoint offers. Depending on the model, AWS may process a request in other regions (global or geographic [cross-region inference](https://docs.aws.amazon.com/bedrock/latest/userguide/cross-region-inference.html)); CloudTrail records the region that processed it.

### Model access

In commercial regions, access to most Bedrock models is enabled on first use, through an AWS Marketplace subscription that the first call starts; the calling identity needs `aws-marketplace:Subscribe`, `aws-marketplace:Unsubscribe` and `aws-marketplace:ViewSubscriptions` for that. Anthropic's use-case form isn't required for Claude models used through the `bedrock-mantle` endpoint. Some models need account-level access from AWS. ([Model access](https://docs.aws.amazon.com/bedrock/latest/userguide/model-access.html))

### API keys

Bedrock has two kinds of API key ([API keys](https://docs.aws.amazon.com/bedrock/latest/userguide/api-keys.html)):

- **Short-term keys (preferred).** Last up to 12 hours (or the session that created them, whichever is shorter), work only in the region where they were created, and carry the permissions of the identity that created them. Create one in the Bedrock console (**API keys → Short-term API keys**) or with AWS's token generator libraries. Rotating means creating a new one when the old one expires; Kusema says so when a key has expired. A single short-term key can't be revoked; to cut off keys early, deny `bedrock-mantle:CallWithBearerToken` to the identity that created them, or invalidate its sessions ([revoking](https://docs.aws.amazon.com/bedrock/latest/userguide/api-keys-revoke.html)).
- **Long-term keys.** Last until an expiry date you set and create an IAM user. AWS recommends them for exploration only. Rotate by resetting (`ResetServiceSpecificCredential`) or replacing the key before it expires, and deactivate or delete keys you no longer use. Limit their lifetime with the `iam:ServiceSpecificCredentialAgeDays` condition (for example 90 days).

Kusema stores the key in Windows Credential Manager, never in its settings file.

### Least-privilege permissions

For a key used only for Kusema, give its identity:

- `bedrock-mantle:CreateInference` and `bedrock-mantle:CallWithBearerToken`, for inference through the Mantle endpoint with an API key. AWS's managed policy **AmazonBedrockMantleInferenceAccess** covers these.
- The three `aws-marketplace` permissions above, if models in your account still need their first-use subscription.

You can restrict keys further with the `bedrock-mantle:bearerTokenType` condition (`SHORT_TERM` or `LONG_TERM`), for example to allow short-term keys only. ([API key permissions](https://docs.aws.amazon.com/bedrock/latest/userguide/api-keys-permissions.html), [AWS managed policies](https://docs.aws.amazon.com/bedrock/latest/userguide/security-iam-awsmanpol.html))

### Budgets and logging

- **Budget alerts:** in AWS Budgets, create a monthly cost budget and add notifications for actual and forecasted spend, by email or Amazon SNS. Notifications can arrive some time after the charge. ([AWS Budgets](https://docs.aws.amazon.com/cost-management/latest/userguide/budgets-managing-costs.html))
- **CloudTrail:** Bedrock records API calls in CloudTrail; API keys travel in request headers and aren't logged. Mantle endpoint calls have their own CloudTrail page ([logging](https://docs.aws.amazon.com/bedrock/latest/userguide/logging-using-cloudtrail.html)). For cross-region requests, the `additionalEventData.inferenceRegion` field shows where a request was processed.
- **Data retention:** AWS states that Amazon Bedrock doesn't share your content with model providers; in its default mode AWS may keep data for safety and abuse-prevention purposes. An account can choose a stricter mode. ([Data retention](https://docs.aws.amazon.com/bedrock/latest/userguide/data-retention.html))
- **Models from other developers:** models such as DeepSeek and Qwen run in Model Deployment Accounts that AWS owns and operates; AWS states that model providers have no access to those accounts or to customer prompts and completions. So a firm can use these models without sending its text to the developer's own servers. Where the text is processed still depends on the region and model (see Regions above). ([Data protection](https://docs.aws.amazon.com/bedrock/latest/userguide/data-protection.html))

### Web search

Claude's built-in web search isn't available on Amazon Bedrock, so with Bedrock, Kusema's web search uses Brave Search or a SearXNG server.

Neulinc can set this up for your firm: [neulinc.com/kusema](https://neulinc.com/kusema).
