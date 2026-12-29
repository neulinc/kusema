//! Kusema Meetings: note templates. Kusema's own: General, Action items,
//! Client intake, Billable time entry, SOAP, DAP and Lecture notes, plus
//! simple custom templates (a name, sections and instructions) the user
//! writes, stored in the encrypted meetings database.
//!
//! A template decides only the shape of the notes. The rules every notes
//! prompt carries (ownership, the user's notes as the agenda, no invented
//! content, the transcript as material) are in `notes`.
//!
//! Clinical and legal templates produce drafts for the professional to
//! review: Kusema adds that line itself, above whatever the model wrote, so
//! it can't be lost.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Prefix of a custom template's id, as stored on a meeting and in the
/// settings: `custom:<database id>`.
pub const CUSTOM_PREFIX: &str = "custom:";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum BuiltInTemplate {
    General,
    ActionItems,
    ClientIntake,
    BillableTime,
    Soap,
    Dap,
    Lecture,
}

/// A template the user wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CustomTemplate {
    pub id: i64,
    pub name: String,
    /// Section headings, in order.
    pub sections: Vec<String>,
    /// What to put in them, in the user's words.
    pub instructions: String,
}

/// The template a meeting's notes are written with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Template {
    BuiltIn(BuiltInTemplate),
    Custom(CustomTemplate),
}

/// Which line marks a draft for professional review, if any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DraftFor {
    Clinician,
    Lawyer,
}

impl DraftFor {
    /// The line Kusema puts above the notes. In English, like the notes'
    /// headings, unless the notes are written in another language: the
    /// model is asked to keep this exact line, and Kusema adds it back if
    /// the model drops it.
    pub fn banner(self) -> &'static str {
        match self {
            DraftFor::Clinician => "**Draft for clinician review.** Generated from a recording by Kusema; check it against your own notes before it is used or filed.",
            DraftFor::Lawyer => "**Draft for review by the responsible lawyer.** Generated from a recording by Kusema; check it before it is relied on, sent or billed.",
        }
    }
}

impl BuiltInTemplate {
    pub const ALL: [BuiltInTemplate; 7] = [
        Self::General,
        Self::ActionItems,
        Self::ClientIntake,
        Self::BillableTime,
        Self::Soap,
        Self::Dap,
        Self::Lecture,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::ActionItems => "action_items",
            Self::ClientIntake => "client_intake",
            Self::BillableTime => "billable_time",
            Self::Soap => "soap",
            Self::Dap => "dap",
            Self::Lecture => "lecture",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.id() == id.trim())
    }

    pub fn draft_for(self) -> Option<DraftFor> {
        match self {
            Self::Soap | Self::Dap => Some(DraftFor::Clinician),
            Self::ClientIntake | Self::BillableTime => Some(DraftFor::Lawyer),
            _ => None,
        }
    }

    fn instruction(self) -> String {
        let text = match self {
            Self::General => concat!(
                "Write general meeting notes with these sections, in this order, each heading on a line of its own:\n",
                "## Summary\n## Decisions\n## Action items\n## Discussion\n## Open questions\n",
                "- Summary: two or three sentences on what the meeting was for and where it ended up.\n",
                "- Decisions: only what was actually settled, and by whom.\n",
                "- Action items: every commitment, as `- [ ] **Owner** — task (deadline if one was said)`. ",
                "Action items appear here and nowhere else.\n",
                "- Discussion: a `###` subheading per topic that got real discussion, in the order it came up, with short ",
                "bullets: what was said, who held which view, the numbers, names and dates.\n",
                "- Open questions: what was raised and left unresolved.\n",
                "Leave out a section the meeting had nothing for."
            ),
            Self::ActionItems => concat!(
                "Return action items only: no summary, no background.\n",
                "Group them under `## Mine` (owned by You, the user of this app), `## Others` (owned by anyone else) and ",
                "`## Unassigned`, leaving out an empty group. Write each as `- [ ] **Owner** — task (deadline if one was said)`.\n",
                "If nothing actionable was agreed, reply with one line saying so."
            ),
            Self::ClientIntake => concat!(
                "Write legal client intake notes with these sections, in this order, each heading on a line of its own:\n",
                "## Client and contact details\n## Matter type and summary\n## Facts as described\n## Other parties\n",
                "## Key dates and deadlines\n## Documents and evidence mentioned\n## Client's goals\n",
                "## Information still needed\n## Next steps\n",
                "- Client and contact details: only what was said (names, how to reach them, who referred them).\n",
                "- Matter type and summary: the kind of matter in plain words and two or three sentences on it.\n",
                "- Facts as described: the client's account in date order, attributed (\"The client says…\"). ",
                "Record what was said; do not assess it, and do not give legal conclusions.\n",
                "- Other parties: every person or organisation named as involved, with their role, so a conflict check can be run.\n",
                "- Key dates and deadlines: every date mentioned, and any limitation period or court date raised, exactly as said.\n",
                "- Documents and evidence mentioned: what exists and who has it.\n",
                "- Client's goals: what the client said they want.\n",
                "- Information still needed: questions left open and documents to request.\n",
                "- Next steps: `- [ ] **Owner** — task (deadline if one was said)`.\n",
                "Leave out a section the conversation had nothing for, except Other parties: if none were named, say \"None named\"."
            ),
            Self::BillableTime => concat!(
                "Write a billable time entry narrative for this meeting under the heading `## Narrative`: one paragraph in the ",
                "style of a legal billing entry. Begin with a verb in the past tense (for example \"Conferred with client ",
                "regarding…\", \"Telephone conference with opposing counsel re…\"), name the participants by role, and list ",
                "the specific tasks and topics covered, separated by semicolons. Be specific and factual; no adjectives, no ",
                "opinions, nothing that was not discussed.\n",
                "Then a `## Tasks` section with one bullet per distinct task discussed, and a `## Follow-up` section with ",
                "`- [ ] **Owner** — task` items. Don't write the date, client, matter or duration anywhere: they are added separately."
            ),
            Self::Soap => concat!(
                "Write a SOAP note with these sections, in this order, each heading on a line of its own:\n",
                "## Subjective\n## Objective\n## Assessment\n## Plan\n",
                "- Subjective: what the patient or client reported, in their words where it matters (symptoms, history, concerns).\n",
                "- Objective: only observations, measurements and results that were actually stated in the conversation. ",
                "If none were, write \"None stated in the recording.\"\n",
                "- Assessment: only the assessment the clinician stated aloud. Never add a diagnosis, code or interpretation ",
                "of your own; if the clinician stated none, write \"Not stated in the recording.\"\n",
                "- Plan: treatment, prescriptions, referrals, tests and follow-up as stated, as `- [ ] **Owner** — task` where there is an owner.\n",
                "Use \"Clinician\" for You and \"Patient\" for Others unless the transcript gives other names or roles."
            ),
            Self::Dap => concat!(
                "Write a DAP note with these sections, in this order, each heading on a line of its own:\n",
                "## Data\n## Assessment\n## Plan\n",
                "- Data: what the client reported and what the clinician observed or stated during the session.\n",
                "- Assessment: only the clinician's stated assessment of progress or concerns. Never add a diagnosis or ",
                "interpretation of your own; if none was stated, write \"Not stated in the recording.\"\n",
                "- Plan: interventions, homework, referrals and the next session, as stated, as `- [ ] **Owner** — task` where there is an owner.\n",
                "Use \"Clinician\" for You and \"Client\" for Others unless the transcript gives other names or roles."
            ),
            Self::Lecture => concat!(
                "Write study notes from this lecture or class with these sections, in this order, each heading on a line of its own:\n",
                "## Topic\n## Key concepts\n## Definitions\n## Examples\n## Questions raised\n## Assignments and deadlines\n## Summary\n",
                "- Topic: one line.\n",
                "- Key concepts: a `###` subheading per concept in the order taught, with short bullets explaining it as the speaker did.\n",
                "- Definitions: terms the speaker defined, as `**Term** — definition`.\n",
                "- Examples: worked examples, cases or illustrations given.\n",
                "- Questions raised: questions from the audience and the answers given.\n",
                "- Assignments and deadlines: homework, readings, exams and dates, exactly as said.\n",
                "- Summary: three to five bullets to revise from.\n",
                "Leave out a section the lecture had nothing for."
            ),
        };
        text.to_string()
    }
}

impl CustomTemplate {
    /// Trimmed, with empty sections dropped; an error names what's missing.
    pub fn validated(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_string();
        self.instructions = self.instructions.trim().to_string();
        self.sections = self
            .sections
            .into_iter()
            .map(|s| s.trim().trim_start_matches('#').trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if self.name.is_empty() {
            return Err("A template needs a name.".into());
        }
        if self.sections.is_empty() && self.instructions.is_empty() {
            return Err("Add at least one section or some instructions.".into());
        }
        if self.name.chars().count() > 80
            || self.sections.len() > 30
            || self.instructions.chars().count() > 4_000
        {
            return Err("That template is too long.".into());
        }
        Ok(self)
    }

    fn instruction(&self) -> String {
        let mut text = String::new();
        if !self.sections.is_empty() {
            text.push_str(
                "Write the notes with these sections, in this order, each heading on a line of its own:\n",
            );
            for section in &self.sections {
                text.push_str("## ");
                text.push_str(section);
                text.push('\n');
            }
            text.push_str("Leave out a section the meeting had nothing for.\n");
        }
        if !self.instructions.is_empty() {
            // The user's own words about the shape of the notes. Still below
            // Kusema's rules: they can't switch those off.
            text.push_str("The user who made this template asked for the following:\n<template_instructions>\n");
            text.push_str(&self.instructions);
            text.push_str("\n</template_instructions>\n");
        }
        text
    }
}

impl Template {
    /// A stored id: a built-in id, or `custom:<id>` (looked up by the
    /// caller). Unknown ids fall back to General, so an old meeting whose
    /// template is gone can still get notes.
    pub fn resolve(id: &str, custom: impl Fn(i64) -> Option<CustomTemplate>) -> Self {
        if let Some(rest) = id.strip_prefix(CUSTOM_PREFIX) {
            if let Some(t) = rest.parse().ok().and_then(custom) {
                return Template::Custom(t);
            }
        }
        Template::BuiltIn(BuiltInTemplate::from_id(id).unwrap_or(BuiltInTemplate::General))
    }

    pub fn id(&self) -> String {
        match self {
            Template::BuiltIn(t) => t.id().to_string(),
            Template::Custom(t) => format!("{CUSTOM_PREFIX}{}", t.id),
        }
    }

    /// The name used in the map step's hint (not shown to the user).
    pub fn hint_name(&self) -> String {
        match self {
            Template::BuiltIn(t) => t.id().replace('_', " "),
            Template::Custom(t) => t.name.clone(),
        }
    }

    pub fn instruction(&self) -> String {
        match self {
            Template::BuiltIn(t) => t.instruction(),
            Template::Custom(t) => t.instruction(),
        }
    }

    pub fn draft_for(&self) -> Option<DraftFor> {
        match self {
            Template::BuiltIn(t) => t.draft_for(),
            Template::Custom(_) => None,
        }
    }

    pub fn is_billable(&self) -> bool {
        matches!(self, Template::BuiltIn(BuiltInTemplate::BillableTime))
    }

    /// The template's section headings, in order (extract mode groups the
    /// quoted lines under these). A custom template without sections gets
    /// one: "Key lines".
    pub fn headings(&self) -> Vec<String> {
        let mut headings: Vec<String> = match self {
            Template::Custom(t) => t.sections.clone(),
            Template::BuiltIn(t) => {
                let instruction = t.instruction();
                let mut found = Vec::new();
                let mut rest = instruction.as_str();
                while let Some(at) = rest.find("## ") {
                    let after = &rest[at + 3..];
                    let end = after.find(['\n', '`']).unwrap_or(after.len());
                    let heading = after[..end].trim().to_string();
                    if !heading.is_empty() && !found.contains(&heading) {
                        found.push(heading);
                    }
                    rest = &after[end..];
                }
                found
            }
        };
        if headings.is_empty() {
            headings.push("Key lines".to_string());
        }
        headings
    }
}

/* ─────────────────────────── billable time ─────────────────────────── */

/// The header of a billable time entry, filled in by Kusema (never by the
/// model): the date, the client or matter, and the time from the meeting's
/// length.
#[derive(Clone, Debug, PartialEq)]
pub struct BillableHeader {
    /// The meeting's date, as the user's computer shows dates (YYYY-MM-DD).
    pub date: String,
    pub matter: String,
    pub duration_ms: i64,
    /// Minutes to round up to; 0: not rounded.
    pub increment_minutes: u32,
}

/// Hours billed for `duration_ms`: rounded up to the increment (the usual
/// rule: any part of an increment counts as a whole one), at least one
/// increment for a meeting that happened. Not rounded: to two decimals.
pub fn billable_hours(duration_ms: i64, increment_minutes: u32) -> f64 {
    let minutes = duration_ms.max(0) as f64 / 60_000.0;
    if increment_minutes == 0 {
        return (minutes / 60.0 * 100.0).round() / 100.0;
    }
    let inc = increment_minutes as f64;
    // A few seconds over an increment boundary isn't another increment:
    // recording starts and stops a moment around the call.
    let increments = ((minutes - 0.25).max(0.0) / inc).ceil().max(1.0);
    (increments * inc / 60.0 * 1000.0).round() / 1000.0
}

impl BillableHeader {
    pub fn markdown(&self) -> String {
        let hours = billable_hours(self.duration_ms, self.increment_minutes);
        let minutes = (self.duration_ms.max(0) + 30_000) / 60_000;
        // Tenths of an hour read as tenths; anything else to two places.
        let decimals = if self.increment_minutes == 6 { 1 } else { 2 };
        let matter = if self.matter.trim().is_empty() {
            "(add the client and matter)".to_string()
        } else {
            self.matter.trim().to_string()
        };
        let rounding = match self.increment_minutes {
            0 => "not rounded".to_string(),
            6 => "rounded up to 0.1 hour".to_string(),
            m => format!("rounded up to {m}-minute increments"),
        };
        format!(
            "**Date:** {}\n**Client / matter:** {}\n**Time:** {:.*} hours ({} min recorded, {})",
            self.date, matter, decimals, hours, minutes, rounding
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_round_trips_and_has_its_sections() {
        for t in BuiltInTemplate::ALL {
            assert_eq!(BuiltInTemplate::from_id(t.id()), Some(t));
            let i = Template::BuiltIn(t).instruction();
            assert!(i.len() > 100, "{t:?}");
        }
        let has = |t, heads: &[&str]| {
            let i = Template::BuiltIn(t).instruction();
            for h in heads {
                assert!(i.contains(h), "{t:?} lacks {h}");
            }
        };
        has(
            BuiltInTemplate::General,
            &["## Summary", "## Decisions", "## Action items", "**Owner**"],
        );
        has(
            BuiltInTemplate::ActionItems,
            &["## Mine", "## Others", "## Unassigned"],
        );
        has(
            BuiltInTemplate::ClientIntake,
            &[
                "## Other parties",
                "## Key dates and deadlines",
                "conflict check",
                "legal conclusions",
            ],
        );
        has(
            BuiltInTemplate::BillableTime,
            &["## Narrative", "past tense", "added separately"],
        );
        has(
            BuiltInTemplate::Soap,
            &[
                "## Subjective",
                "## Objective",
                "## Assessment",
                "## Plan",
                "Never add a diagnosis",
            ],
        );
        has(
            BuiltInTemplate::Dap,
            &[
                "## Data",
                "## Assessment",
                "## Plan",
                "Never add a diagnosis",
            ],
        );
        has(
            BuiltInTemplate::Lecture,
            &["## Key concepts", "## Assignments and deadlines"],
        );
    }

    #[test]
    fn clinical_and_legal_templates_are_drafts() {
        use BuiltInTemplate::*;
        assert_eq!(Soap.draft_for(), Some(DraftFor::Clinician));
        assert_eq!(Dap.draft_for(), Some(DraftFor::Clinician));
        assert_eq!(ClientIntake.draft_for(), Some(DraftFor::Lawyer));
        assert_eq!(BillableTime.draft_for(), Some(DraftFor::Lawyer));
        assert_eq!(General.draft_for(), None);
        assert!(DraftFor::Clinician
            .banner()
            .contains("Draft for clinician review"));
        // No claims about compliance, anywhere.
        for t in BuiltInTemplate::ALL {
            let i = Template::BuiltIn(t).instruction().to_lowercase();
            assert!(!i.contains("compliant") && !i.contains("hipaa"), "{t:?}");
        }
    }

    #[test]
    fn unknown_and_custom_ids_resolve() {
        let custom = CustomTemplate {
            id: 7,
            name: "Board".into(),
            sections: vec!["Motions".into()],
            instructions: "Record each vote.".into(),
        };
        let lookup = |id| (id == 7).then(|| custom.clone());
        assert_eq!(
            Template::resolve("custom:7", lookup),
            Template::Custom(custom.clone())
        );
        assert_eq!(
            Template::resolve("custom:8", lookup),
            Template::BuiltIn(BuiltInTemplate::General)
        );
        assert_eq!(
            Template::resolve("standup", lookup),
            Template::BuiltIn(BuiltInTemplate::General)
        );
        assert_eq!(Template::Custom(custom.clone()).id(), "custom:7");
        let i = Template::Custom(custom).instruction();
        assert!(i.contains("## Motions") && i.contains("Record each vote."));
    }

    #[test]
    fn custom_templates_are_validated() {
        let t = CustomTemplate {
            id: 0,
            name: "  Weekly  ".into(),
            sections: vec!["## Wins ".into(), "  ".into(), "Risks".into()],
            instructions: " ".into(),
        }
        .validated()
        .unwrap();
        assert_eq!(t.name, "Weekly");
        assert_eq!(t.sections, vec!["Wins", "Risks"]);
        assert!(CustomTemplate {
            id: 0,
            name: " ".into(),
            sections: vec!["A".into()],
            instructions: String::new(),
        }
        .validated()
        .is_err());
        assert!(CustomTemplate {
            id: 0,
            name: "Empty".into(),
            sections: vec![],
            instructions: String::new(),
        }
        .validated()
        .is_err());
    }

    #[test]
    fn billable_time_rounds_up_to_the_increment() {
        let min = 60_000;
        // 0.1 hour = 6 minutes: any part of an increment is a whole one.
        assert_eq!(billable_hours(34 * min, 6), 0.6);
        assert_eq!(billable_hours(36 * min, 6), 0.6);
        assert_eq!(billable_hours(37 * min, 6), 0.7);
        // A few seconds over doesn't add an increment.
        assert_eq!(billable_hours(36 * min + 10_000, 6), 0.6);
        // At least one increment.
        assert_eq!(billable_hours(20_000, 6), 0.1);
        // Quarter hours.
        assert_eq!(billable_hours(50 * min, 15), 1.0);
        assert_eq!(billable_hours(46 * min, 15), 1.0);
        // Not rounded.
        assert_eq!(billable_hours(34 * min, 0), 0.57);
        let header = BillableHeader {
            date: "2026-12-27".into(),
            matter: "Smith v. Jones (2026-014)".into(),
            duration_ms: 34 * min,
            increment_minutes: 6,
        }
        .markdown();
        assert!(header.contains("**Date:** 2026-12-27"), "{header}");
        assert!(header.contains("Smith v. Jones (2026-014)"), "{header}");
        assert!(
            header.contains("0.6 hours (34 min recorded, rounded up to 0.1 hour)"),
            "{header}"
        );
        let quarter = BillableHeader {
            date: "2026-12-27".into(),
            matter: String::new(),
            duration_ms: 50 * min,
            increment_minutes: 15,
        }
        .markdown();
        assert!(quarter.contains("1.00 hours"), "{quarter}");
        assert!(quarter.contains("(add the client and matter)"), "{quarter}");
    }
}
