//! Kusema Meetings: which AI writes notes and answers questions, and the
//! rules it must follow.
//!
//! - AI on this computer first (Ollama, LM Studio, or a Custom server on
//!   this computer). An office server on the local network counts when
//!   Privileged mode's "allow the local network" is on.
//! - A cloud AI is used only after the user has seen what will be sent (the
//!   meeting and how much text) and agreed, each time.
//! - Local only, with no fallback, when Privileged mode is on, when the
//!   administrator's MeetingsLocalAIOnly policy is set, or when the meeting
//!   has its own "Local AI only" switch on. With no local AI set up, the UI
//!   says so and links to the setup page.
//! - Every request goes through Kusema's network gate, which records it in
//!   the privacy ledger (local ones too) and refuses cloud AI in Privileged
//!   mode whatever this module decides.

use serde::{Deserialize, Serialize};
use specta::Type;
use std::time::Duration;

use crate::assistant::{failure, resolve_provider, Target};
use crate::llm_client::{ChatRole, ChatTurn};
use crate::network::{self, Purpose};
use crate::settings::{AppSettings, PostProcessProvider};

/// One request may take this long: a long transcript on a local model on a
/// CPU genuinely takes minutes, and nobody is waiting on a keystroke.
const CALL_TIMEOUT: Duration = Duration::from_secs(600);

/// Why only local AI may be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum LocalReason {
    Administrator,
    Privileged,
    Meeting,
}

pub fn local_reason(policy: bool, privileged: bool, meeting: bool) -> Option<LocalReason> {
    if policy {
        Some(LocalReason::Administrator)
    } else if privileged {
        Some(LocalReason::Privileged)
    } else if meeting {
        Some(LocalReason::Meeting)
    } else {
        None
    }
}

/// Whether a provider's address counts as local AI.
pub fn is_local(provider: &PostProcessProvider, settings: &AppSettings) -> bool {
    network::is_on_this_computer(&provider.base_url)
        || (settings.privileged_allow_lan && network::is_on_local_network(&provider.base_url))
}

/// Why no AI can be used for a meeting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unavailable {
    /// Only local AI is allowed and none is set up.
    NoLocalAi(LocalReason),
    /// No AI is set up at all (or the chosen one is missing a key or model).
    NotSetUp(String),
}

/// The providers to try, in order, with a model override.
fn candidates(settings: &AppSettings) -> Vec<(PostProcessProvider, Option<String>)> {
    let m = &settings.meetings;
    if let Some(id) = m.ai_provider_id.as_deref().filter(|id| !id.is_empty()) {
        return settings
            .post_process_providers
            .iter()
            .filter(|p| p.id == id)
            .map(|p| (p.clone(), m.ai_model.clone()))
            .collect();
    }
    // Automatic: local providers with a model chosen, then the Assistant's.
    let mut out: Vec<(PostProcessProvider, Option<String>)> = settings
        .post_process_providers
        .iter()
        .filter(|p| is_local(p, settings))
        .filter(|p| {
            settings
                .post_process_models
                .get(&p.id)
                .is_some_and(|model| !model.trim().is_empty())
        })
        .map(|p| (p.clone(), None))
        .collect();
    if let Some(active) = settings.active_post_process_provider() {
        if !out.iter().any(|(p, _)| p.id == active.id) {
            out.push((active.clone(), None));
        }
    }
    out
}

/// The AI for one request: the first candidate that is set up (and local,
/// when only local is allowed).
pub fn resolve(
    settings: &AppSettings,
    local_only: Option<LocalReason>,
) -> Result<(Target, bool), Unavailable> {
    let mut first_problem: Option<String> = None;
    for (provider, model) in candidates(settings) {
        let local = is_local(&provider, settings);
        if local_only.is_some() && !local {
            continue;
        }
        match resolve_provider(settings, provider, model.as_deref()) {
            Ok(target) => return Ok((target, local)),
            Err(f) => {
                first_problem.get_or_insert_with(|| f.english());
            }
        }
    }
    Err(match local_only {
        Some(reason) => Unavailable::NoLocalAi(reason),
        None => Unavailable::NotSetUp(
            first_problem.unwrap_or_else(|| failure::Failure::NoProvider.english()),
        ),
    })
}

/// What the UI shows before a request, and whether it must ask first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum AiPlanStatus {
    /// Local AI: goes ahead (still recorded in the ledger).
    Ready,
    /// Cloud AI: show what will be sent and ask.
    NeedsConfirmation,
    NoLocalAi,
    NotSetUp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct AiPlan {
    pub status: AiPlanStatus,
    pub provider: Option<String>,
    pub model: Option<String>,
    /// Where it goes, e.g. "api.openai.com".
    pub host: Option<String>,
    pub local_reason: Option<LocalReason>,
    /// Why nothing is set up.
    pub detail: Option<String>,
    pub meeting_title: String,
    /// Characters of meeting text that would be sent, about.
    pub chars: u32,
}

pub fn plan(
    settings: &AppSettings,
    local_only: Option<LocalReason>,
    meeting_title: &str,
    chars: usize,
) -> AiPlan {
    let mut plan = AiPlan {
        status: AiPlanStatus::NotSetUp,
        provider: None,
        model: None,
        host: None,
        local_reason: local_only,
        detail: None,
        meeting_title: meeting_title.to_string(),
        chars: chars.min(u32::MAX as usize) as u32,
    };
    match resolve(settings, local_only) {
        Ok((target, local)) => {
            plan.status = if local {
                AiPlanStatus::Ready
            } else {
                AiPlanStatus::NeedsConfirmation
            };
            plan.host = reqwest::Url::parse(&target.provider.base_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string));
            plan.provider = Some(target.provider.label);
            plan.model = Some(target.model);
        }
        Err(Unavailable::NoLocalAi(_)) => plan.status = AiPlanStatus::NoLocalAi,
        Err(Unavailable::NotSetUp(detail)) => plan.detail = Some(detail),
    }
    plan
}

/// The AI to use for a request the user has started. A cloud AI needs
/// `confirmed` (the user agreed to what the plan showed).
pub fn target_for_request(
    settings: &AppSettings,
    local_only: Option<LocalReason>,
    confirmed: bool,
) -> Result<(Target, bool), String> {
    match resolve(settings, local_only) {
        Ok((target, local)) => {
            if !local && !confirmed {
                return Err(format!(
                    "Confirm sending this meeting to {} first.",
                    target.provider.label
                ));
            }
            Ok((target, local))
        }
        Err(Unavailable::NoLocalAi(_)) => {
            Err("Only AI on this computer may be used for this meeting, and none is set up.".into())
        }
        Err(Unavailable::NotSetUp(detail)) => Err(detail),
    }
}

/// One request through the network gate (recorded in the ledger as
/// `purpose`). Blocking: call from a worker thread.
pub fn complete(
    target: &Target,
    purpose: Purpose,
    system: &str,
    user: String,
) -> Result<String, String> {
    complete_turns(
        target,
        purpose,
        system,
        &[ChatTurn::new(ChatRole::User, user)],
    )
}

/// `complete` with earlier turns (a question's follow-ups).
pub fn complete_turns(
    target: &Target,
    purpose: Purpose,
    system: &str,
    turns: &[ChatTurn],
) -> Result<String, String> {
    let request = crate::llm_client::send_conversation_for(
        Some(purpose),
        &target.provider,
        target.api_key.clone(),
        &target.model,
        system,
        turns,
        |_| {},
    );
    let result =
        tauri::async_runtime::block_on(async { tokio::time::timeout(CALL_TIMEOUT, request).await });
    match result {
        Err(_) => Err(format!(
            "The AI didn't answer within {} minutes.",
            CALL_TIMEOUT.as_secs() / 60
        )),
        Ok(Ok(Some(text))) => Ok(text),
        Ok(Ok(None)) => Err("The AI returned no text.".into()),
        Ok(Err(e)) => Err(failure::classify(&target.provider, &e, false).english()),
    }
}

/// System line for notes requests (the instructions are in the message).
pub const NOTES_SYSTEM: &str =
    "You write accurate meeting notes. Follow the instructions in the message exactly.";

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with(provider_id: &str, model: &str, key: &str) -> AppSettings {
        let mut s = crate::settings::get_default_settings();
        s.post_process_models.clear();
        s.post_process_api_keys.clear();
        s.post_process_provider_id = provider_id.to_string();
        s.post_process_models
            .insert(provider_id.into(), model.into());
        if !key.is_empty() {
            s.post_process_api_keys
                .insert(provider_id.into(), key.into());
        }
        s
    }

    #[test]
    fn local_ai_comes_first() {
        // The Assistant uses OpenAI, but Ollama has a model: meetings use Ollama.
        let mut s = settings_with("openai", "gpt-5", "sk-test");
        s.post_process_models
            .insert("ollama".into(), "llama3.2".into());
        let (target, local) = resolve(&s, None).unwrap();
        assert_eq!(target.provider.id, "ollama");
        assert!(local);
        assert_eq!(plan(&s, None, "M", 10).status, AiPlanStatus::Ready);
    }

    #[test]
    fn cloud_ai_needs_confirmation_every_time() {
        let s = settings_with("openai", "gpt-5", "sk-test");
        let p = plan(&s, None, "Intake", 12_345);
        assert_eq!(p.status, AiPlanStatus::NeedsConfirmation);
        assert_eq!(p.host.as_deref(), Some("api.openai.com"));
        assert_eq!(p.chars, 12_345);
        assert_eq!(p.meeting_title, "Intake");
        let e = target_for_request(&s, None, false).err().unwrap();
        assert!(e.contains("Confirm"), "{e}");
        assert!(target_for_request(&s, None, true).is_ok());
    }

    #[test]
    fn local_only_never_falls_back_to_the_cloud() {
        let s = settings_with("openai", "gpt-5", "sk-test");
        for (policy, privileged, meeting, reason) in [
            (true, false, false, LocalReason::Administrator),
            (false, true, false, LocalReason::Privileged),
            (false, false, true, LocalReason::Meeting),
            (true, true, true, LocalReason::Administrator),
        ] {
            let why = local_reason(policy, privileged, meeting);
            assert_eq!(why, Some(reason));
            assert_eq!(
                resolve(&s, why).err().unwrap(),
                Unavailable::NoLocalAi(reason)
            );
            let p = plan(&s, why, "M", 1);
            assert_eq!(p.status, AiPlanStatus::NoLocalAi);
            assert_eq!(p.local_reason, Some(reason));
            // Not even with the user's confirmation.
            assert!(target_for_request(&s, why, true).is_err());
        }
        assert_eq!(local_reason(false, false, false), None);
        // With a local model, local-only works.
        let mut s = s;
        s.post_process_models
            .insert("lmstudio".into(), "qwen3".into());
        let (target, local) = resolve(&s, Some(LocalReason::Privileged)).unwrap();
        assert_eq!(target.provider.id, "lmstudio");
        assert!(local);
    }

    #[test]
    fn an_office_server_counts_only_when_privileged_mode_allows_it() {
        let mut s = settings_with("custom", "llama3", "");
        if let Some(p) = s.post_process_provider_mut("custom") {
            p.base_url = "http://192.168.1.20:11434/v1".into();
        }
        assert!(resolve(&s, Some(LocalReason::Meeting)).is_err());
        s.privileged_allow_lan = true;
        let (target, local) = resolve(&s, Some(LocalReason::Meeting)).unwrap();
        assert_eq!(target.provider.id, "custom");
        assert!(local);
    }

    #[test]
    fn a_chosen_provider_is_used_as_chosen() {
        let mut s = settings_with("openai", "gpt-5", "sk-test");
        s.post_process_models
            .insert("ollama".into(), "llama3.2".into());
        s.meetings.ai_provider_id = Some("openai".into());
        s.meetings.ai_model = Some("gpt-5-mini".into());
        let (target, local) = resolve(&s, None).unwrap();
        assert_eq!(target.provider.id, "openai");
        assert_eq!(target.model, "gpt-5-mini");
        assert!(!local);
        // Chosen cloud + local only: refused, not silently swapped.
        assert!(matches!(
            resolve(&s, Some(LocalReason::Meeting)),
            Err(Unavailable::NoLocalAi(_))
        ));
    }

    #[test]
    fn nothing_set_up_says_so() {
        let mut s = crate::settings::get_default_settings();
        s.post_process_models.clear();
        s.post_process_api_keys.clear();
        let p = plan(&s, None, "M", 1);
        assert_eq!(p.status, AiPlanStatus::NotSetUp);
        assert!(p.detail.is_some());
    }

    /// Through the real network gate, against an AI server on this computer
    /// (a mock): every request is recorded, with its purpose; Privileged
    /// mode refuses a cloud provider at the gate whatever this module says.
    mod through_the_gate {
        use super::*;
        use crate::meetings::notes::{self, NotesBudget, NotesInput};
        use crate::meetings::templates::{BuiltInTemplate, Template};
        use crate::meetings::types::{MeetingSegment, SpeakerSource};
        use crate::network::{
            self, set_test_gate, DataKind, Gate, GateConfig, LedgerFilter, RequestResult, Rules,
        };
        use crate::settings::PostProcessApiFormat;
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        /// Answers every request with an OpenAI-style reply, after reading
        /// the whole request.
        fn serve(reply: &'static str) -> String {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let address = listener.local_addr().unwrap();
            tauri::async_runtime::spawn(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                loop {
                    let Ok((mut stream, _)) = listener.accept().await else {
                        return;
                    };
                    tokio::spawn(async move {
                        let mut data = Vec::new();
                        let mut buf = [0u8; 8192];
                        loop {
                            let n = stream.read(&mut buf).await.unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            data.extend_from_slice(&buf[..n]);
                            let text = String::from_utf8_lossy(&data);
                            if let Some(end) = text.find("\r\n\r\n") {
                                let len = text[..end]
                                    .lines()
                                    .find_map(|l| {
                                        l.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                                    })
                                    .unwrap_or(0);
                                if data.len() >= end + 4 + len {
                                    break;
                                }
                            }
                        }
                        let body = serde_json::json!({
                            "choices": [{"message": {"content": reply}, "finish_reason": "stop"}]
                        })
                        .to_string();
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                    });
                }
            });
            format!("http://{address}/v1")
        }

        fn target(id: &str, base_url: &str) -> Target {
            Target {
                provider: PostProcessProvider {
                    id: id.into(),
                    label: id.into(),
                    base_url: base_url.into(),
                    allow_base_url_edit: true,
                    models_endpoint: None,
                    supports_structured_output: false,
                    api_format: PostProcessApiFormat::OpenAi,
                },
                model: "test-model".into(),
                api_key: "test-key-not-real".into(),
            }
        }

        fn gate(privileged: bool) -> (tempfile::TempDir, network::Ledger) {
            let dir = tempfile::TempDir::new().unwrap();
            let ledger = network::test_ledger(&dir.path().join("ledger.db"));
            set_test_gate(Arc::new(Gate::new(
                move || GateConfig {
                    rules: Rules {
                        privileged,
                        ..Default::default()
                    },
                    retention_days: 30,
                },
                Some(ledger.clone()),
                || {},
            )));
            (dir, ledger)
        }

        #[test]
        fn notes_and_questions_are_recorded_in_the_ledger() {
            let (_dir, ledger) = gate(false);
            let url = serve("## Summary\nThe hearing is on the 9th.\n\n- [ ] call the court");
            let local = target("ollama", &url);
            let segments: Vec<MeetingSegment> = (0..400)
                .map(|i| MeetingSegment {
                    id: i,
                    meeting_id: 1,
                    source: if i % 2 == 0 {
                        SpeakerSource::Mic
                    } else {
                        SpeakerSource::System
                    },
                    speaker_key: if i % 2 == 0 {
                        "me".into()
                    } else {
                        "them".into()
                    },
                    start_ms: i * 4_000,
                    end_ms: i * 4_000 + 3_000,
                    text: format!("Line {i}: we went over the hearing schedule and the filing."),
                })
                .collect();
            let template = Template::BuiltIn(BuiltInTemplate::General);
            let input = NotesInput {
                segments: &segments,
                speaker_names: &[],
                my_notes: "",
                template: &template,
                billable: None,
            };
            let mut requests = 0;
            let notes = notes::generate(
                &input,
                NotesBudget::for_target(true, 4096),
                &mut |prompt| {
                    requests += 1;
                    complete(&local, Purpose::MeetingNotes, NOTES_SYSTEM, prompt)
                },
                &mut |_| {},
            )
            .unwrap();
            assert!(notes.windows > 1);
            assert!(notes.notes.contains("**Unassigned** — call the court"));
            let answer = complete_turns(
                &local,
                Purpose::MeetingQuestion,
                "rules",
                &[ChatTurn::new(ChatRole::User, "When is the hearing?")],
            )
            .unwrap();
            assert!(answer.contains("9th"));

            let entries = ledger.list(&LedgerFilter::default(), 500).unwrap();
            assert_eq!(entries.len(), requests + 1, "one entry per request");
            let (questions, notes): (Vec<_>, Vec<_>) = entries
                .iter()
                .partition(|e| e.purpose == Purpose::MeetingQuestion);
            assert_eq!(questions.len(), 1);
            assert_eq!(notes.len(), requests);
            for e in &entries {
                assert_eq!(e.result, RequestResult::Sent);
                assert_eq!(e.data_kind, DataKind::Text);
                assert_eq!(e.host, "127.0.0.1");
                assert!(e.bytes > 0);
            }
        }

        #[test]
        fn privileged_mode_refuses_a_cloud_ai_at_the_gate() {
            let (_dir, ledger) = gate(true);
            let cloud = target("openai", "https://api.openai.com/v1");
            let e = complete(
                &cloud,
                Purpose::MeetingNotes,
                NOTES_SYSTEM,
                "notes please".into(),
            )
            .unwrap_err();
            assert!(!e.is_empty());
            let entries = ledger.list(&LedgerFilter::default(), 10).unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].purpose, Purpose::MeetingNotes);
            assert_eq!(entries[0].result, RequestResult::Blocked);
            assert_eq!(entries[0].host, "api.openai.com");
            // A local AI still works in Privileged mode, and is recorded.
            let url = serve("## Summary\nOk.");
            let reply = complete(
                &target("ollama", &url),
                Purpose::MeetingQuestion,
                "",
                "q".into(),
            );
            assert!(reply.is_ok(), "{reply:?}");
            let entries = ledger.list(&LedgerFilter::default(), 10).unwrap();
            assert_eq!(entries.len(), 2);
        }
    }
}
