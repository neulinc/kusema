//! "Send with Kutuma" with a fake registry, a fake launcher and a fake
//! clock: nothing here reads the real registry or starts the real Kutuma.
//! Files go to temporary folders only.

use super::*;
use crate::meetings::types::{AccuracyStatus, Meeting, MeetingStatus};
use crate::network::Ledger;
use std::cell::RefCell;
use std::collections::HashMap;

/// A registry with only the install locations a test gives it.
#[derive(Default)]
struct FakeRegistry(HashMap<&'static str, String>);

impl FakeRegistry {
    fn with(hive: Hive, location: &Path) -> Self {
        let mut fake = Self::default();
        fake.set(hive, location);
        fake
    }

    fn set(&mut self, hive: Hive, location: &Path) {
        self.0.insert(key(hive), location.display().to_string());
    }
}

fn key(hive: Hive) -> &'static str {
    match hive {
        Hive::CurrentUser => "hkcu",
        Hive::LocalMachine => "hklm",
    }
}

impl UninstallRegistry for FakeRegistry {
    fn install_location(&self, hive: Hive) -> Option<String> {
        self.0.get(key(hive)).cloned()
    }
}

/// Remembers what it would have started; starts nothing.
#[derive(Default)]
struct FakeLauncher {
    launched: RefCell<Vec<(PathBuf, PathBuf)>>,
    fail: bool,
}

impl Launcher for FakeLauncher {
    fn launch(&self, exe: &Path, file: &Path) -> std::io::Result<()> {
        if self.fail {
            return Err(std::io::Error::other("fake failure"));
        }
        self.launched
            .borrow_mut()
            .push((exe.to_path_buf(), file.to_path_buf()));
        Ok(())
    }
}

/// A folder that looks like a Kutuma install.
fn install(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(KUTUMA_EXE), b"not a real program").unwrap();
    dir.join(KUTUMA_EXE)
}

const TITLE: &str = "Intake: Jane Doe v. Acme Holdings";

fn meeting() -> Meeting {
    Meeting {
        id: 42,
        title: TITLE.into(),
        started_at: 1_798_372_800_000, // 27 December 2026
        ended_at: Some(1_798_372_860_000),
        duration_ms: 60_000,
        status: MeetingStatus::Complete,
        system_audio: true,
        notes: "- ask about the lease".into(),
        segment_count: 0,
        pending_chunks: 0,
        audio_kept_until: None,
        ai_notes: "## Summary\nA new client.".into(),
        ai_notes_template: "general".into(),
        ai_notes_at: Some(1),
        template_id: String::new(),
        title_auto: false,
        local_ai_only: false,
        matter: String::new(),
        accuracy: AccuracyStatus::None,
        tags: vec![],
    }
}

fn labels() -> ExportLabels {
    ExportLabels {
        subtitle: "27 December 2026 · 1 min".into(),
        notes: "Notes".into(),
        my_notes: "My notes".into(),
        transcript: "Transcript".into(),
    }
}

/// A send of `meeting()` in `format`, with the real export code.
struct Harness {
    root: tempfile::TempDir,
    registry: FakeRegistry,
    launcher: FakeLauncher,
    ledger: Ledger,
    turned_off: bool,
}

impl Harness {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(&root.path().join("ledger.db")).unwrap();
        Self {
            root,
            registry: FakeRegistry::default(),
            launcher: FakeLauncher::default(),
            ledger,
            turned_off: false,
        }
    }

    fn outbox(&self) -> PathBuf {
        self.root.path().join("outbox")
    }

    fn outbox_files(&self) -> Vec<PathBuf> {
        match std::fs::read_dir(self.outbox()) {
            Ok(entries) => entries.flatten().map(|e| e.path()).collect(),
            Err(_) => vec![],
        }
    }

    fn send(
        &self,
        format: MeetingExportFormat,
        confirmed: bool,
    ) -> Result<KutumaSendOutcome, String> {
        let m = meeting();
        let labels = labels();
        let content = ExportContent {
            meeting: &m,
            segments: &[],
            speaker_names: &[],
            include_transcript: false,
            labels: &labels,
        };
        let outbox = self.outbox();
        let record = |id: i64, format: &str| {
            self.ledger
                .record_export(1_000, ExportKind::KutumaNotes, id, format)
                .map(|_| ())
                .map_err(|e| e.to_string())
        };
        let env = SendEnv {
            registry: &self.registry,
            launcher: &self.launcher,
            outbox: &outbox,
            now: SystemTime::now(),
            turned_off: self.turned_off,
            record: &record,
        };
        let request = SendRequest {
            meeting_id: m.id,
            started_at_ms: m.started_at,
            format,
            confirmed,
        };
        send(&env, &request, &|path| {
            export::write(&content, format, path)
        })
    }

    fn nothing_happened(&self) {
        assert!(self.outbox_files().is_empty(), "no file may be written");
        assert!(self.launcher.launched.borrow().is_empty());
        assert!(self.ledger.list_exports(None, 10).unwrap().is_empty());
    }
}

#[test]
fn installed_for_this_user_is_found() {
    let root = tempfile::tempdir().unwrap();
    let exe = install(&root.path().join("user"));
    let registry = FakeRegistry::with(Hive::CurrentUser, &root.path().join("user"));
    assert_eq!(find_kutuma(&registry), Some(exe));
    assert_eq!(
        availability(&registry, false),
        KutumaAvailability::Available
    );
}

#[test]
fn installed_for_everyone_is_found() {
    let root = tempfile::tempdir().unwrap();
    let exe = install(&root.path().join("machine"));
    let registry = FakeRegistry::with(Hive::LocalMachine, &root.path().join("machine"));
    assert_eq!(find_kutuma(&registry), Some(exe));
}

#[test]
fn the_per_user_install_wins_over_the_machine_one() {
    let root = tempfile::tempdir().unwrap();
    let user = install(&root.path().join("user"));
    install(&root.path().join("machine"));
    let mut registry = FakeRegistry::with(Hive::CurrentUser, &root.path().join("user"));
    registry.set(Hive::LocalMachine, &root.path().join("machine"));
    assert_eq!(find_kutuma(&registry), Some(user));
}

#[test]
fn install_locations_with_quotes_and_a_trailing_slash_work() {
    let root = tempfile::tempdir().unwrap();
    let exe = install(&root.path().join("quoted"));
    let mut registry = FakeRegistry::default();
    registry.0.insert(
        "hkcu",
        format!(
            "\"{}{}\" ",
            root.path().join("quoted").display(),
            std::path::MAIN_SEPARATOR
        ),
    );
    assert_eq!(find_kutuma(&registry), Some(exe));
}

#[test]
fn not_installed_writes_nothing() {
    let h = Harness::new();
    assert_eq!(
        availability(&h.registry, false),
        KutumaAvailability::NotInstalled
    );
    assert_eq!(
        h.send(MeetingExportFormat::Docx, true),
        Ok(KutumaSendOutcome::NotInstalled)
    );
    h.nothing_happened();
}

#[test]
fn a_key_whose_folder_has_no_program_counts_as_not_installed() {
    let mut h = Harness::new();
    let empty = h.root.path().join("half-removed");
    std::fs::create_dir_all(&empty).unwrap();
    h.registry.set(Hive::CurrentUser, &empty);
    h.registry.set(Hive::LocalMachine, &empty);
    assert_eq!(find_kutuma(&h.registry), None);
    assert_eq!(
        h.send(MeetingExportFormat::Docx, true),
        Ok(KutumaSendOutcome::NotInstalled)
    );
    h.nothing_happened();
}

#[test]
fn a_missing_program_per_user_falls_back_to_the_machine_install() {
    let root = tempfile::tempdir().unwrap();
    let empty = root.path().join("user");
    std::fs::create_dir_all(&empty).unwrap();
    let machine = install(&root.path().join("machine"));
    let mut registry = FakeRegistry::with(Hive::CurrentUser, &empty);
    registry.set(Hive::LocalMachine, &root.path().join("machine"));
    assert_eq!(find_kutuma(&registry), Some(machine));
}

#[test]
fn cancelling_the_warning_writes_nothing() {
    let mut h = Harness::new();
    let dir = h.root.path().join("kutuma");
    install(&dir);
    h.registry.set(Hive::CurrentUser, &dir);
    assert_eq!(
        h.send(MeetingExportFormat::Docx, false),
        Ok(KutumaSendOutcome::NotConfirmed)
    );
    h.nothing_happened();
}

#[test]
fn the_policy_turns_it_off() {
    let mut h = Harness::new();
    let dir = h.root.path().join("kutuma");
    install(&dir);
    h.registry.set(Hive::CurrentUser, &dir);
    h.turned_off = true;
    assert_eq!(
        availability(&h.registry, true),
        KutumaAvailability::TurnedOff
    );
    assert_eq!(
        h.send(MeetingExportFormat::Docx, true),
        Ok(KutumaSendOutcome::TurnedOff)
    );
    h.nothing_happened();
}

#[test]
fn the_policy_is_read_from_the_admin_settings() {
    admin::set_test_policy(admin::AdminPolicy {
        disable_kutuma_send: true,
        ..Default::default()
    });
    assert!(admin::policy().disable_kutuma_send);
    admin::set_test_policy(admin::AdminPolicy::default());
    assert!(!admin::policy().disable_kutuma_send);
}

#[test]
fn sending_exports_records_and_starts_kutuma_with_the_file() {
    let mut h = Harness::new();
    let dir = h.root.path().join("kutuma");
    let exe = install(&dir);
    h.registry.set(Hive::CurrentUser, &dir);

    assert_eq!(
        h.send(MeetingExportFormat::Docx, true),
        Ok(KutumaSendOutcome::Opened)
    );

    let files = h.outbox_files();
    assert_eq!(files.len(), 1);
    let file = &files[0];
    // A real Word file (a zip package).
    assert!(std::fs::read(file).unwrap().starts_with(b"PK"));
    assert_eq!(
        *h.launcher.launched.borrow(),
        vec![(exe, file.clone())],
        "Kutuma gets the file's path as its argument"
    );

    let entries = h.ledger.list_exports(None, 10).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ExportKind::KutumaNotes);
    assert_eq!(entries[0].meeting_id, 42);
    assert_eq!(entries[0].format, "docx");
}

#[test]
fn markdown_works_too() {
    let mut h = Harness::new();
    let dir = h.root.path().join("kutuma");
    install(&dir);
    h.registry.set(Hive::CurrentUser, &dir);
    assert_eq!(
        h.send(MeetingExportFormat::Markdown, true),
        Ok(KutumaSendOutcome::Opened)
    );
    let files = h.outbox_files();
    assert_eq!(files[0].extension().unwrap(), "md");
    assert_eq!(
        h.ledger.list_exports(None, 10).unwrap()[0].format,
        "markdown"
    );
}

#[test]
fn the_file_name_has_the_date_and_an_id_but_never_the_title() {
    let mut h = Harness::new();
    let dir = h.root.path().join("kutuma");
    install(&dir);
    h.registry.set(Hive::CurrentUser, &dir);
    h.send(MeetingExportFormat::Docx, true).unwrap();
    h.send(MeetingExportFormat::Docx, true).unwrap();

    let names: Vec<String> = h
        .outbox_files()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(names.len(), 2, "each send gets its own file: {names:?}");
    let date = local_date(meeting().started_at);
    for name in &names {
        assert!(name.starts_with(&format!("Meeting {date} ")), "{name}");
        assert!(name.ends_with(".docx"), "{name}");
        for word in TITLE.split([' ', ':', '.']).filter(|w| w.len() > 2) {
            assert!(!name.contains(word), "{name} contains {word}");
        }
    }
    assert_eq!(
        outbox_file_name("2026-12-27", "k7m2qp", MeetingExportFormat::Markdown),
        "Meeting 2026-12-27 k7m2qp.md"
    );
}

#[test]
fn a_failed_start_leaves_no_copy_behind() {
    let mut h = Harness::new();
    let dir = h.root.path().join("kutuma");
    install(&dir);
    h.registry.set(Hive::CurrentUser, &dir);
    h.launcher.fail = true;
    assert!(h.send(MeetingExportFormat::Docx, true).is_err());
    assert!(h.outbox_files().is_empty());
}

#[test]
fn the_outbox_keeps_files_for_24_hours_then_deletes_them() {
    let root = tempfile::tempdir().unwrap();
    let outbox = root.path().join("outbox");
    std::fs::create_dir_all(&outbox).unwrap();
    let file = outbox.join("Meeting 2026-12-27 k7m2qp.docx");
    std::fs::write(&file, b"notes").unwrap();
    let folder = outbox.join("not a file");
    std::fs::create_dir_all(&folder).unwrap();
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();

    // A fake clock: just under a day later, then a day later.
    let hour = Duration::from_secs(3600);
    assert_eq!(clean_outbox(&outbox, written + 23 * hour), 0);
    assert!(file.exists());
    assert_eq!(clean_outbox(&outbox, written + 24 * hour), 1);
    assert!(!file.exists());
    assert!(folder.exists(), "folders are never deleted");

    // A clock behind the file (changed time zone, skew) deletes nothing.
    std::fs::write(&file, b"notes").unwrap();
    assert_eq!(clean_outbox(&outbox, written - hour), 0);
    // No outbox yet: nothing to do.
    assert_eq!(clean_outbox(&root.path().join("missing"), written), 0);
}
