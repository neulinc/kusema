//! Demo meetings for hand runs and screenshots, never real data.
//!
//! An ignored test, run by hand while the isolated app is stopped
//! (`python scripts/dev_isolated.py stop --keep`):
//!
//! ```text
//! KUSEMA_DEMO_MEETINGS=demo.json cargo test --lib meetings::demo_seed -- --ignored
//! ```
//!
//! It writes only into `target/debug/Data/meetings`, the isolated test
//! folder, and refuses any other place. `demo.json` is a list of
//! `{"title", "minutes", "tags", "template", "notes",
//!   "segments": [["mic" | "system", start_seconds, "text"], ...]}`.

use super::crypto::MeetingKeys;
use super::store::MeetingStore;
use super::types::{MeetingStatus, NewSegment, SpeakerSource};
use std::path::{Path, PathBuf};

fn isolated_meetings_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("debug")
        .join("Data")
        .join("meetings")
}

#[test]
#[ignore = "seeds the isolated app's meetings by hand"]
fn seed_demo_meetings() {
    let Ok(file) = std::env::var("KUSEMA_DEMO_MEETINGS") else {
        panic!("set KUSEMA_DEMO_MEETINGS to a demo JSON file");
    };
    let dir = isolated_meetings_dir();
    // The isolated folder must already exist (the app has run once in it).
    assert!(
        dir.parent().unwrap().join("settings_store.json").exists(),
        "no isolated data folder at {}; run dev_isolated.py first",
        dir.display()
    );
    std::fs::create_dir_all(&dir).unwrap();
    let keys = MeetingKeys::load_or_create(&dir.join("key.bin")).unwrap();
    let store = MeetingStore::open(&dir.join("meetings.db"), &keys).unwrap();

    let demo: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let mut started = chrono::Utc::now().timestamp_millis() - 86_400_000 * demo.len() as i64;
    for m in demo {
        let minutes = m["minutes"].as_f64().unwrap_or(10.0);
        let duration = (minutes * 60_000.0) as i64;
        let id = store
            .create_meeting(m["title"].as_str().unwrap(), started, true)
            .unwrap();
        let rows = m["segments"].as_array().unwrap();
        let mut segments = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let start = (row[1].as_f64().unwrap() * 1000.0) as i64;
            let end = rows
                .get(i + 1)
                .map(|n| (n[1].as_f64().unwrap() * 1000.0) as i64 - 200)
                .unwrap_or(duration);
            segments.push(NewSegment {
                source: if row[0] == "mic" {
                    SpeakerSource::Mic
                } else {
                    SpeakerSource::System
                },
                start_ms: start,
                end_ms: end.max(start + 500),
                text: row[2].as_str().unwrap().to_string(),
            });
        }
        store.replace_segments(id, &segments).unwrap();
        store
            .finish_capture(id, started + duration, duration)
            .unwrap();
        store.set_status(id, MeetingStatus::Complete).unwrap();
        if let Some(notes) = m["notes"].as_str() {
            store.set_notes(id, notes).unwrap();
        }
        if let Some(t) = m["template"].as_str() {
            store.set_template(id, t).unwrap();
        }
        if let Some(tags) = m["tags"].as_array() {
            let tags: Vec<String> = tags
                .iter()
                .filter_map(|t| t.as_str().map(str::to_string))
                .collect();
            store.set_tags(id, &tags).unwrap();
        }
        started += 86_400_000;
    }
}
