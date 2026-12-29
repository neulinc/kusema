use super::*;
use crate::hardware::simulated_info;

fn on_disk() -> OnDisk {
    OnDisk {
        speech_size_mb: 698,
        speech_downloaded: false,
        accuracy_size_mb: 1_549,
        accuracy_downloaded: false,
        runtime_ready: false,
        runtime_size_mb: 30,
        local_ai_downloaded: Vec::new(),
        local_ai_supported: true,
    }
}

fn rec(computer: &str, role: Role) -> Recommendation {
    recommend(
        &simulated_info(computer).unwrap(),
        role,
        "en",
        None,
        &AdminPolicy::default(),
        &on_disk(),
    )
}

#[test]
fn strong_law_gets_the_4b_and_privileged_mode_stays_off() {
    let r = rec("strong", Role::Law);
    assert_eq!(r.tier, Tier::Strong);
    assert_eq!(r.speech.model.as_deref(), Some(PARAKEET_ENGLISH));
    assert!(!r.speech.speed_check_needed);
    assert_eq!(r.local_ai.model.as_deref(), Some(ai_catalog::QWEN_4B));
    assert_eq!(r.local_ai.notes, Some(NotesMode::Extract));
    // On the processor, cleanup would hold up each dictation: off.
    assert!(!r.local_ai.cleanup_on);
    // The runtime comes with the first model.
    assert_eq!(r.local_ai.size_mb, 2_892 + 30);
    assert!(r.accuracy.shown && r.accuracy.ticked);
    assert_eq!(
        r.privileged,
        PrivilegedOffer {
            shown: true,
            on: false,
            off_reason: Some(PrivilegedOff::SmallModel)
        }
    );
    assert_eq!(r.defaults.meeting_template, "client_intake");
    assert!(r.defaults.legal_vocabulary && !r.defaults.medical_vocabulary);
    assert_eq!(r.total_download_mb, 698 + 2_922 + 1_549);
    // Customize lists every model that would load: the 9B and Ministral fit 16 GB free too.
    for id in [
        ai_catalog::QWEN_4B,
        ai_catalog::QWEN_9B,
        ai_catalog::MINISTRAL_8B,
    ] {
        assert!(r.local_ai.fitting.iter().any(|f| f == id), "{id}");
    }
    assert!(!r.local_ai.fitting.iter().any(|f| f == ai_catalog::QWEN_35B));
}

#[test]
fn a_big_computer_gets_full_notes_and_privileged_mode() {
    let r = rec("big", Role::Healthcare);
    assert_eq!(r.local_ai.model.as_deref(), Some(ai_catalog::QWEN_35B));
    assert_eq!(r.local_ai.notes, Some(NotesMode::Full));
    assert!(r.privileged.on);
    assert_eq!(r.defaults.meeting_template, "soap");
    assert!(r.defaults.medical_vocabulary && !r.defaults.legal_vocabulary);
}

#[test]
fn a_32_gb_computer_with_little_free_gets_the_4b() {
    // 32 GB, 20 GB free: the 35B (22.3 + 4 GB) doesn't fit right now.
    let r = rec("gpu", Role::General);
    assert_eq!(r.tier, Tier::Gpu);
    assert_eq!(r.local_ai.model.as_deref(), Some(ai_catalog::QWEN_4B));
    assert!(!r.privileged.shown);
    // On a graphics card it's fast enough to be on by default.
    assert!(r.local_ai.cleanup_on);
}

#[test]
fn cloud_ai_counts_as_fast_and_local_ai_doesnt() {
    let mut s = crate::settings::get_default_settings();
    s.post_process_provider_id = crate::local_ai::PROVIDER_ID.into();
    assert!(!uses_cloud_ai(&s));
    s.post_process_provider_id = "ollama".into();
    assert!(!uses_cloud_ai(&s));
    s.post_process_provider_id = "openai".into();
    assert!(uses_cloud_ai(&s));
}

#[test]
fn standard_gets_the_4b_unticked_accuracy() {
    let r = rec("standard", Role::Student);
    assert_eq!(r.tier, Tier::Standard);
    assert!(r.accuracy.shown && !r.accuracy.ticked);
    // 7 GB free: the 4B (5.1 + 4 GB) doesn't fit right now.
    assert_eq!(r.local_ai.model, None);
    assert_eq!(
        r.local_ai.none_reason,
        Some(NoLocalAi::NotEnoughMemory {
            need_gb: 10,
            free_gb: 7
        })
    );
    assert!(r.defaults.tutor);
    assert_eq!(r.defaults.meeting_template, "lecture");
}

#[test]
fn standard_with_room_gets_the_4b_with_cleanup_off() {
    let r = rec("standard16", Role::Law);
    assert_eq!(r.tier, Tier::Standard);
    assert_eq!(r.local_ai.model.as_deref(), Some(ai_catalog::QWEN_4B));
    assert!(!r.local_ai.cleanup_on);
}

#[test]
fn basic_times_parakeet_before_choosing() {
    let r = rec("basic", Role::General);
    assert_eq!(r.tier, Tier::Basic);
    assert!(!r.accuracy.shown);
    assert_eq!(r.local_ai.none_reason, Some(NoLocalAi::BasicComputer));
    assert!(r.speech.speed_check_needed);
    assert_eq!(r.speech.model.as_deref(), Some(PARAKEET_ENGLISH));
    let policy = AdminPolicy::default();
    let fast = speech_choice(Tier::Basic, "en", Some(3.2), &policy);
    assert_eq!(fast.model.as_deref(), Some(PARAKEET_ENGLISH));
    assert!(!fast.speed_check_needed);
    let slow = speech_choice(Tier::Basic, "en", Some(2.9), &policy);
    assert_eq!(slow.model.as_deref(), Some(CANARY));
    // German too; Italian has no Canary, so Parakeet with no check.
    assert_eq!(
        speech_choice(Tier::Basic, "de", Some(1.0), &policy)
            .model
            .as_deref(),
        Some(CANARY)
    );
    let it = speech_choice(Tier::Basic, "it", None, &policy);
    assert_eq!(it.model.as_deref(), Some(PARAKEET_EUROPEAN));
    assert!(!it.speed_check_needed);
    // Japanese: setup's own choice.
    assert_eq!(speech_choice(Tier::Strong, "ja", None, &policy).model, None);
}

#[test]
fn disk_space_drops_the_local_ai_then_the_accuracy_model() {
    let mut info = simulated_info("strong").unwrap();
    // Speech 698 + accuracy 1,549 + 2 GB spare fit; the 4B doesn't.
    info.disk_free_mb = 698 + 1_549 + 2_048 + 100;
    let r = recommend(
        &info,
        Role::General,
        "en",
        None,
        &AdminPolicy::default(),
        &on_disk(),
    );
    assert_eq!(r.local_ai.model, None);
    assert_eq!(r.local_ai.none_reason, Some(NoLocalAi::NotEnoughDisk));
    assert!(r.accuracy.ticked);
    assert_eq!(r.dropped_for_disk, ["local_ai"]);
    info.disk_free_mb = 698 + 2_048 + 100;
    let r = recommend(
        &info,
        Role::General,
        "en",
        None,
        &AdminPolicy::default(),
        &on_disk(),
    );
    assert!(!r.accuracy.ticked);
    assert_eq!(r.dropped_for_disk, ["local_ai", "accuracy"]);
    assert_eq!(r.total_download_mb, 698);
}

#[test]
fn policies_win_over_the_recommendation() {
    let info = simulated_info("strong").unwrap();
    let policy = AdminPolicy {
        speech_model: Some("canary-180m-flash".into()),
        meetings_accuracy_pass: Some(false),
        local_ai_model: Some(ai_catalog::MINISTRAL_8B.into()),
        ..Default::default()
    };
    let r = recommend(&info, Role::Law, "en", None, &policy, &on_disk());
    assert_eq!(r.speech.model.as_deref(), Some("canary-180m-flash"));
    assert!(r.speech.by_policy);
    assert!(r.accuracy.by_policy && !r.accuracy.ticked);
    assert_eq!(r.local_ai.model.as_deref(), Some(ai_catalog::MINISTRAL_8B));
    assert!(r.local_ai.by_policy);
    assert_eq!(r.local_ai.fitting, [ai_catalog::MINISTRAL_8B]);
    let off = AdminPolicy {
        local_ai_model: Some("none".into()),
        ..Default::default()
    };
    let r = recommend(&info, Role::Law, "en", None, &off, &on_disk());
    assert_eq!(r.local_ai.none_reason, Some(NoLocalAi::Policy));
    assert_eq!(r.privileged.off_reason, Some(PrivilegedOff::NoLocalAi));
}

#[test]
fn applying_choices_sets_the_role_and_the_built_in_ai() {
    let mut s = crate::settings::get_default_settings();
    let policy = AdminPolicy::default();
    apply_choices(
        &mut s,
        &SetupChoices {
            role: Some(Role::Healthcare),
            role_defaults: true,
            accuracy: Some(true),
            local_ai_model: Some(ai_catalog::QWEN_4B.into()),
            privileged: Some(false),
            ai_cleanup: Some(true),
        },
        &policy,
    );
    assert!(s.post_process_enabled);
    // With the built-in AI, the first timing decides cleanup.
    assert!(s.cleanup_auto_pending);
    assert_eq!(s.setup_role, Some(Role::Healthcare));
    assert!(s.vocabulary_packs.medical && !s.vocabulary_packs.legal);
    assert_eq!(s.meetings.default_template, "soap");
    assert_eq!(s.meetings.accuracy_pass, Some(true));
    assert!(s.meetings.accuracy_download_approved);
    assert_eq!(s.post_process_provider_id, crate::local_ai::PROVIDER_ID);
    assert_eq!(
        s.post_process_models[crate::local_ai::PROVIDER_ID],
        ai_catalog::QWEN_4B
    );
    // Without role_defaults, only the role is remembered.
    let mut s = crate::settings::get_default_settings();
    let before = s.meetings.default_template.clone();
    apply_choices(
        &mut s,
        &SetupChoices {
            role: Some(Role::Student),
            ..Default::default()
        },
        &policy,
    );
    assert_eq!(s.setup_role, Some(Role::Student));
    assert_eq!(s.meetings.default_template, before);
}

#[test]
fn the_default_provider_policy_applies_unless_hidden() {
    let mut s = crate::settings::get_default_settings();
    let policy = AdminPolicy {
        default_ai_provider: Some("bedrock_mantle".into()),
        default_ai_model: Some("anthropic.claude-sonnet".into()),
        ..Default::default()
    };
    apply_default_provider(&mut s, &policy);
    assert_eq!(s.post_process_provider_id, "bedrock_mantle");
    assert_eq!(
        s.post_process_models["bedrock_mantle"],
        "anthropic.claude-sonnet"
    );
    let mut s = crate::settings::get_default_settings();
    let before = s.post_process_provider_id.clone();
    let hidden = AdminPolicy {
        hidden_providers: vec!["bedrock_mantle".into()],
        ..policy
    };
    apply_default_provider(&mut s, &hidden);
    assert_eq!(s.post_process_provider_id, before);
}

#[test]
fn existing_users_start_on_advanced_and_new_ones_on_simple() {
    let mut existing = crate::settings::get_default_settings();
    existing.onboarding_completed = true;
    assert!(migrate(&mut existing));
    assert_eq!(existing.settings_mode, Some(SettingsMode::Advanced));
    assert!(!migrate(&mut existing));
    let mut new = crate::settings::get_default_settings();
    assert!(migrate(&mut new));
    assert_eq!(new.settings_mode, Some(SettingsMode::Simple));
}

#[test]
fn the_test_audio_is_three_seconds_and_not_silent() {
    let audio = test_tone_speech(3.0);
    assert_eq!(audio.len(), 48_000);
    let loud = audio.iter().filter(|s| s.abs() > 0.05).count();
    assert!(loud > 10_000);
    assert!(audio.iter().all(|s| s.abs() <= 1.0));
}
