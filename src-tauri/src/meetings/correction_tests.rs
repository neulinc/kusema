use super::*;

#[derive(serde::Deserialize)]
struct Case {
    vocabulary: Vec<String>,
    original: Vec<String>,
    #[serde(default)]
    granite: Vec<String>,
    #[serde(default)]
    ministral: Vec<String>,
}

fn case(name: &str) -> Case {
    let all: serde_json::Value =
        serde_json::from_str(include_str!("testdata/correction_regressions.json")).unwrap();
    serde_json::from_value(all[name].clone()).unwrap()
}

fn find<'a>(r: &'a Review, before: &str) -> &'a Change {
    r.changes
        .iter()
        .find(|c| c.before.contains(before))
        .unwrap_or_else(|| panic!("no change of {before:?} in {:#?}", r.changes))
}

/// Regression: Granite turned the allergy "pencil in" into
/// "monofilament" (a vocabulary term from the same visit).
#[test]
fn penicillin_turned_into_monofilament_is_rejected() {
    let c = case("soap");
    let r = review(&c.original, &c.granite, &c.vocabulary);
    assert_eq!(r.rejected, None);
    let swapped: Vec<&Change> = r
        .changes
        .iter()
        .filter(|c| c.before.contains("pencil") && c.after.contains("monofilament"))
        .collect();
    assert_eq!(swapped.len(), 2, "{:#?}", r.changes);
    for c in swapped {
        assert_eq!(c.rejected, Some(Rejection::NotSoundAlike), "{c:?}");
    }
    // The monofilament test itself, misheard as two words, is fixed.
    assert_eq!(find(&r, "mono filament").rejected, None);
    // The real fixes in the same reply pass.
    for (before, after) in [
        ("met for men", "metformin"),
        ("listen a pril", "lisinopril"),
        ("new rope a thee", "neuropathy"),
        ("am low the peen", "amlodipine"),
        ("a one see", "A1c"),
        ("poetry", "podiatry"),
        ("lip it", "lipid"),
    ] {
        let change = find(&r, before);
        assert!(change.after.contains(after), "{change:?}");
        assert_eq!(change.rejected, None, "{change:?}");
    }
    let suggested = r.suggested(&c.original);
    assert!(suggested[24].contains("pencil in"), "{}", suggested[24]);
    assert!(
        suggested[16].contains("metformin one thousand"),
        "{}",
        suggested[16]
    );
}

/// Regression: the same allergy fixed correctly passes.
#[test]
fn penicillin_put_right_passes() {
    let c = case("soap");
    let mut reply = c.original.clone();
    reply[25] = reply[25].replace("pencil in", "penicillin");
    let r = review(&c.original, &reply, &c.vocabulary);
    assert_eq!(r.changes.len(), 1);
    assert_eq!(r.changes[0].rejected, None, "{:?}", r.changes[0]);
}

/// Regression: Ministral returned 45 of 57 lines (the end of the visit
/// gone, and two lines moved up).
#[test]
fn a_reply_with_deleted_lines_is_rejected_whole() {
    let c = case("soap");
    assert_eq!(c.original.len(), 57);
    assert_eq!(
        c.ministral.iter().filter(|l| !l.trim().is_empty()).count(),
        45
    );
    let r = review(&c.original, &c.ministral, &c.vocabulary);
    assert_eq!(r.rejected, Some(Rejection::LinesChanged));
    assert!(r.changes.is_empty());
    assert_eq!(r.suggested(&c.original), c.original);
}

#[test]
fn merged_and_reordered_lines_are_rejected() {
    let c = case("soap");
    let mut merged = c.original.clone();
    let next = merged.remove(1);
    merged[0] = format!("{} {}", merged[0], next.split_once(": ").unwrap().1);
    assert_eq!(
        review(&c.original, &merged, &c.vocabulary).rejected,
        Some(Rejection::LinesChanged)
    );
    let mut reordered = c.original.clone();
    reordered.reverse();
    assert_eq!(
        review(&c.original, &reordered, &c.vocabulary).rejected,
        Some(Rejection::LinesReordered)
    );
}

/// Regression: Granite moved a line's time from 00:57 to 01:13, and
/// added a surname ("Reyes") nobody said.
#[test]
fn changed_times_and_added_names_are_rejected() {
    let c = case("intake");
    let r = review(&c.original, &c.granite, &c.vocabulary);
    assert_eq!(r.rejected, None);
    assert_eq!(
        find(&r, "Hal versen").rejected,
        Some(Rejection::TimeOrSpeakerChanged)
    );
    let reyes = r
        .changes
        .iter()
        .find(|c| c.line == 24)
        .expect("the Mary Sol line");
    assert_eq!(reyes.rejected, Some(Rejection::InsertedWords), "{reyes:?}");
    assert_eq!(find(&r, "several").rejected, None);
    assert_eq!(find(&r, "in deed").rejected, None);
}

#[test]
fn the_strategy_call_fixes_pass() {
    let c = case("strategy");
    let r = review(&c.original, &c.granite, &c.vocabulary);
    assert_eq!(r.rejected, None);
    for change in &r.changes {
        assert_eq!(change.rejected, None, "{change:?}");
    }
    assert!(r.accepted() >= 6, "{:#?}", r.changes);
}

#[test]
fn meaning_changes_are_rejected() {
    let original = vec!["[00:10] Others: It took about three days to hear back.".to_string()];
    let reply = vec!["[00:10] Others: It took about three Ferris Road to hear back.".to_string()];
    let vocabulary = vec!["Ferris Road".to_string()];
    let r = review(&original, &reply, &vocabulary);
    assert_eq!(r.changes.len(), 1);
    assert_eq!(r.changes[0].rejected, Some(Rejection::NotSoundAlike));
}

#[test]
fn inserted_and_deleted_words_are_rejected() {
    let original = vec!["[00:10] You: Send it to Dana on Thursday.".to_string()];
    let added = vec!["[00:10] You: Send it to Dana and OSHA on Thursday.".to_string()];
    let r = review(&original, &added, &["OSHA".into()]);
    assert_eq!(r.changes[0].rejected, Some(Rejection::InsertedWords));
    let cut = vec!["[00:10] You: Send it to Dana.".to_string()];
    let r = review(&original, &cut, &[]);
    assert_eq!(r.changes[0].rejected, Some(Rejection::DeletedWords));
}

#[test]
fn ordinary_mishearings_outside_the_vocabulary_are_fixable() {
    let original = vec!["[00:10] You: Let's get the meat and confer letter out.".to_string()];
    let reply = vec!["[00:10] You: Let's get the meet and confer letter out.".to_string()];
    let r = review(&original, &reply, &[]);
    assert_eq!(r.changes.len(), 1);
    assert_eq!(r.changes[0].rejected, None);
    assert_eq!(
        r.suggested(&original)[0],
        "[00:10] You: Let's get the meet and confer letter out."
    );
}

#[test]
fn bold_and_punctuation_alone_are_not_changes() {
    let original = vec!["[00:10] You: the listen a pril, daily".to_string()];
    let reply = vec!["[00:10] You: the **lisinopril** daily".to_string()];
    let r = review(&original, &reply, &["lisinopril".into()]);
    assert_eq!(r.changes.len(), 1);
    assert_eq!(r.changes[0].after, "lisinopril");
    assert_eq!(r.changes[0].rejected, None);
}

#[test]
fn sound_keys() {
    assert_eq!(sound_key("met for men"), sound_key("metformin"));
    assert_eq!(sound_key("B12"), sound_key("be twelve"));
    assert_eq!(sound_key("in deed"), sound_key("Indeed"));
    assert!(similarity(&sound_key("days"), &sound_key("Ferris Road")) < 0.5);
    assert!(
        similarity(&sound_key("pencil in"), &sound_key("monofilament")) < SOUND_ALIKE_VOCABULARY
    );
}
