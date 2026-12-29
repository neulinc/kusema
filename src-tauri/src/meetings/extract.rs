//! Kusema Meetings: extract mode, the notes a model below a 30B-class
//! writes. It summarizes nothing: it picks the transcript's key lines and
//! quotes them word for word, with their time and speaker, under the
//! template's headings. Kusema then checks every quoted line against the
//! transcript and drops any that isn't really there, so nothing reworded or
//! invented reaches the notes. Decided 2026-12-29 after the benchmark
//! (docs/smart-setup-benchmark.md): every small model invented details when
//! it summarized.
//!
//! A long meeting is read in parts; each part's lines are merged by Kusema
//! (no second request), in time order under each heading.

use once_cell::sync::Lazy;
use regex::Regex;

use super::notes::{
    fence, speaker_label, split_into_windows, timestamp, Ask, NotesBudget, NotesInput,
    NotesProgress, MATERIAL_RULE,
};
use super::types::MeetingSegment;

/// The line above extract-mode notes, in English like the notes' own
/// headings (the app shows its own translated label too).
pub const EXTRACT_NOTE: &str = "_Key lines quoted word for word from the transcript. The AI model on this computer is too small to write summaries, so nothing here is reworded._";
/// Lines under a heading the template doesn't have.
const OTHER_HEADING: &str = "Other key lines";
/// A quote shorter than this many words must be a whole line.
const MIN_EXCERPT_WORDS: usize = 3;
/// The most lines kept under one heading, whatever the model picked: the
/// most relevant to that heading (see `relevance`). Small models asked for
/// a selection still copy long runs under one heading (measured: 19 lines
/// under "Facts as described" on a 40-turn intake).
pub const MAX_LINES_PER_HEADING: usize = 6;

/// One turn of the transcript: start time, speaker, words.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub start_ms: i64,
    pub speaker: String,
    pub text: String,
}

/// Consecutive segments of one speaker joined, as notes see them.
pub fn turns(segments: &[MeetingSegment], names: &[(String, String)]) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    for segment in segments {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        let speaker = speaker_label(segment, names);
        match out.last_mut() {
            Some(last) if last.speaker == speaker => {
                last.text.push(' ');
                last.text.push_str(text);
            }
            _ => out.push(Turn {
                start_ms: segment.start_ms,
                speaker,
                text: text.to_string(),
            }),
        }
    }
    out
}

fn turn_line(turn: &Turn) -> String {
    format!(
        "{} {}: {}",
        timestamp(turn.start_ms),
        turn.speaker,
        fence(&turn.text)
    )
}

pub fn build_extract_prompt(
    transcript: &str,
    headings: &[String],
    part: Option<(usize, usize)>,
) -> String {
    let mut p = String::new();
    match part {
        Some((i, n)) => p.push_str(&format!(
            "You are picking out the key lines of PART {i} OF {n} of one meeting's transcript."
        )),
        None => p.push_str("You are picking out the key lines of one meeting's transcript."),
    }
    p.push_str(concat!(
        " Each line of the transcript starts with its time and who spoke: `[mm:ss] Speaker: words`.\n\n",
        "Under each heading below, copy the transcript lines that belong there WORD FOR WORD: the time, the speaker ",
        "and the words exactly as they appear. You may copy only part of a long line, as long as the words you copy ",
        "are exactly the transcript's. Never reword, summarize, explain, combine lines, correct anything or add words ",
        "of your own: anything that isn't copied exactly is thrown away. Copy each line once, under the heading it ",
        "fits best, and leave out a heading with nothing under it.\n\n",
        "Pick the lines a reader needs: decisions, commitments and who took them on, dates, deadlines, amounts, ",
        "names, problems and open questions. Leave out greetings, small talk, filler and lines that only repeat ",
        "something already picked.",
    ));
    p.push_str(&format!(
        " Notes are a short selection, not a copy: pick at most about {} lines in all, and no more than {} \
         under any one heading.\n\n",
        line_budget(transcript),
        MAX_LINES_PER_HEADING
    ));
    p.push_str("HEADINGS\n");
    for heading in headings {
        p.push_str("## ");
        p.push_str(heading);
        p.push('\n');
    }
    p.push_str(concat!(
        "\nFORMAT, and nothing else:\n",
        "## Heading\n",
        "- [mm:ss] Speaker: the exact words\n\n",
        "If nothing in the transcript fits any heading, reply with exactly: Nothing to note.\n\n",
    ));
    p.push_str(MATERIAL_RULE);
    p.push_str("\n\n<transcript>\n");
    p.push_str(transcript);
    p.push_str("\n</transcript>");
    p
}

/// How many lines to ask for: about a third of the transcript lines, at
/// least 8 and at most 40. Without a number, small models copy nearly the
/// whole transcript (measured: 55 of 57 turns on a clinical visit).
fn line_budget(transcript: &str) -> usize {
    let lines = transcript.lines().filter(|l| !l.trim().is_empty()).count();
    (lines / 3).clamp(8, 40)
}

/* ─────────────────────────── which style ─────────────────────────── */

/// Parameters (billions) of a model from its name, e.g. `qwen3:32b` → 32,
/// `Qwen3.6-35B-A3B` → 35 (total, not active), `llama3.1:8b-instruct` → 8.
pub fn billions_in_name(name: &str) -> Option<f32> {
    static SIZE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9.])(\d+(?:\.\d+)?)\s*b(?:$|[^a-z0-9])").expect("valid regex")
    });
    let mut best: Option<f32> = None;
    for c in SIZE.captures_iter(name) {
        // An active-parameter count ("a3b") is preceded by a letter, so it
        // doesn't match; the largest number is the total.
        if let Ok(b) = c[1].parse::<f32>() {
            best = Some(best.map_or(b, |x: f32| x.max(b)));
        }
    }
    best
}

/// Below this, a model only quotes (decided 2026-12-29).
pub const FULL_NOTES_MIN_BILLIONS: f32 = 30.0;

/// The notes style for a model: Kusema's built-in models by the model
/// list; other AI on this computer (Ollama, LM Studio, custom) by the size
/// in its name, quoting when it can't be told; cloud AI writes full notes.
pub fn style_for(provider_id: &str, model: &str, local: bool) -> super::notes::NotesStyle {
    use super::notes::NotesStyle;
    if provider_id == crate::local_ai::PROVIDER_ID {
        return match crate::local_ai::notes_mode(model) {
            Some(crate::local_ai::catalog::NotesMode::Full) => NotesStyle::Full,
            _ => NotesStyle::Extract,
        };
    }
    if !local {
        return NotesStyle::Full;
    }
    match billions_in_name(model) {
        Some(b) if b >= FULL_NOTES_MIN_BILLIONS => NotesStyle::Full,
        _ => NotesStyle::Extract,
    }
}

/* ─────────────────────────── checking ─────────────────────────── */

static QUOTE_LINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^\s*(?:[-*+•]|\d+[.)])?\s*(?:\*\*)?\[?(\d{1,2}:\d{2}(?::\d{2})?)\]?(?:\*\*)?\s*[-—–]?\s*(?:\*\*)?([^:\n]{1,60}?)(?:\*\*)?\s*:\s*(.+)$",
    )
    .expect("valid regex")
});
static UNTIMED_LINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\s*(?:[-*+•]|\d+[.)])\s*(?:\*\*)?([^:\n\[]{1,60}?)(?:\*\*)?\s*:\s*(.+)$")
        .expect("valid regex")
});
static HEADING: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\s*(?:#{1,6}\s*|\*\*)([^*#\n]+?)(?:\*\*)?\s*:?\s*$").expect("valid regex")
});

fn word_key(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .replace('’', "'")
        .to_lowercase()
}

/// A quote's words as found in a turn: the turn's own words for that
/// stretch (so the notes carry the transcript's exact text), or None.
fn find_in(turn: &Turn, quote: &str) -> Option<String> {
    let quote = quote
        .trim()
        .trim_matches(['"', '“', '”', '\'', '‘', '’'])
        .trim_end_matches(['…'])
        .trim_end_matches("...")
        .trim_start_matches(['…'])
        .trim_start_matches("...");
    let wanted: Vec<String> = quote
        .split_whitespace()
        .map(word_key)
        .filter(|w| !w.is_empty())
        .collect();
    if wanted.is_empty() {
        return None;
    }
    let words: Vec<&str> = turn.text.split_whitespace().collect();
    let keys: Vec<String> = words.iter().map(|w| word_key(w)).collect();
    let keys_nonempty: Vec<(usize, &String)> = keys
        .iter()
        .enumerate()
        .filter(|(_, k)| !k.is_empty())
        .collect();
    if wanted.len() > keys_nonempty.len() {
        return None;
    }
    let whole = wanted.len() == keys_nonempty.len();
    if wanted.len() < MIN_EXCERPT_WORDS && !whole {
        return None;
    }
    for start in 0..=keys_nonempty.len() - wanted.len() {
        let window = &keys_nonempty[start..start + wanted.len()];
        if window.iter().zip(&wanted).all(|((_, k), w)| *k == w) {
            let first = window[0].0;
            let last = window[window.len() - 1].0;
            return Some(words[first..=last].join(" "));
        }
    }
    None
}

/// A quoted line, checked: the turn it's from and its exact words.
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub start_ms: i64,
    pub speaker: String,
    pub text: String,
}

impl Quote {
    fn line(&self) -> String {
        format!(
            "- {} {}: {}",
            timestamp(self.start_ms),
            self.speaker,
            self.text
        )
    }
}

/// The turn a quote is from: the one at its time and speaker if the words
/// are there, else the only turn (preferring the same speaker) that has
/// them. A quote whose words aren't in the transcript is dropped.
fn verify(turns: &[Turn], time: Option<&str>, speaker: &str, quote: &str) -> Option<Quote> {
    let speaker = speaker.trim().trim_matches('*').trim();
    let quote_of = |turn: &Turn| {
        find_in(turn, quote).map(|text| Quote {
            start_ms: turn.start_ms,
            speaker: turn.speaker.clone(),
            text,
        })
    };
    if let Some(time) = time {
        let wanted = timestamp_ms(time);
        if let Some(found) = turns
            .iter()
            .filter(|t| Some(t.start_ms / 1000) == wanted.map(|ms| ms / 1000))
            .find_map(quote_of)
        {
            return Some(found);
        }
    }
    let matches: Vec<Quote> = turns.iter().filter_map(quote_of).collect();
    matches
        .iter()
        .find(|q| q.speaker.eq_ignore_ascii_case(speaker))
        .or(matches.first())
        .cloned()
}

fn timestamp_ms(time: &str) -> Option<i64> {
    let parts: Vec<i64> = time
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    Some(match parts.as_slice() {
        [m, s] => (m * 60 + s) * 1000,
        [h, m, s] => (h * 3600 + m * 60 + s) * 1000,
        _ => return None,
    })
}

/// One part's reply, checked: quotes by heading (template headings only;
/// anything under another heading goes under "Other key lines"), and how
/// many lines were dropped.
pub fn parse_reply(
    reply: &str,
    turns: &[Turn],
    headings: &[String],
) -> (Vec<(String, Vec<Quote>)>, usize) {
    let mut groups: Vec<(String, Vec<Quote>)> = Vec::new();
    let mut current = headings
        .first()
        .cloned()
        .unwrap_or_else(|| OTHER_HEADING.into());
    let mut dropped = 0;
    let push = |groups: &mut Vec<(String, Vec<Quote>)>, heading: &str, quote: Quote| match groups
        .iter_mut()
        .find(|(h, _)| h == heading)
    {
        Some((_, quotes)) => {
            if !quotes.contains(&quote) {
                quotes.push(quote);
            }
        }
        None => groups.push((heading.to_string(), vec![quote])),
    };
    for line in reply.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("nothing to note.") {
            continue;
        }
        if let Some(c) = QUOTE_LINE.captures(trimmed) {
            match verify(turns, Some(&c[1]), &c[2], &c[3]) {
                Some(q) => push(&mut groups, &current, q),
                None => dropped += 1,
            }
            continue;
        }
        if let Some(c) = HEADING.captures(trimmed) {
            let name = c[1].trim();
            current = headings
                .iter()
                .find(|h| h.eq_ignore_ascii_case(name))
                .cloned()
                .unwrap_or_else(|| OTHER_HEADING.to_string());
            continue;
        }
        if let Some(c) = UNTIMED_LINE.captures(trimmed) {
            match verify(turns, None, &c[1], &c[2]) {
                Some(q) => push(&mut groups, &current, q),
                None => dropped += 1,
            }
            continue;
        }
        // Prose of the model's own: never kept.
        dropped += 1;
    }
    (groups, dropped)
}

/* ─────────────────────── the cap on each heading ─────────────────────── */

fn has_word(words: &[String], list: &[&str]) -> bool {
    words.iter().any(|w| list.contains(&w.as_str()))
}

fn has_phrase(text: &str, list: &[&str]) -> bool {
    list.iter().any(|p| text.contains(p))
}

const WEEKDAYS_AND_MONTHS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "today",
    "tomorrow",
    "tonight",
    "week",
    "month",
    "year",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "deadline",
    "due",
];

/// Words that say what a heading collects, beyond its own words: (words in
/// the heading, cue words, cue phrases). English, like the template
/// headings.
const HEADING_CUES: &[(&[&str], &[&str], &[&str])] = &[
    (
        &[
            "action",
            "tasks",
            "next",
            "follow",
            "assignments",
            "mine",
            "others",
            "unassigned",
        ],
        &[
            "send", "call", "email", "check", "prepare", "draft", "review", "book", "schedule",
        ],
        &[
            "i'll",
            "we'll",
            "you'll",
            "he'll",
            "she'll",
            "they'll",
            "i will",
            "we will",
            "will you",
            "can you",
            "could you",
            "please",
            "need to",
            "needs to",
            "going to",
            "by ",
            "follow up",
        ],
    ),
    (
        &["decisions", "motions"],
        &[
            "decided",
            "decide",
            "agreed",
            "agree",
            "approved",
            "approve",
            "final",
            "vote",
            "motion",
            "settled",
            "confirmed",
        ],
        &[
            "let's",
            "we'll go with",
            "go ahead",
            "moving the",
            "we're going with",
            "in favor",
        ],
    ),
    (
        &["dates", "deadlines"],
        WEEKDAYS_AND_MONTHS,
        &["by ", "no later than", "before the"],
    ),
    (
        &["questions", "needed"],
        &[
            "what", "how", "why", "whether", "unclear", "unsure", "know", "find",
        ],
        &["?", "don't know", "not sure", "find out", "still need"],
    ),
    (
        &["contact", "details"],
        &[
            "phone", "email", "address", "number", "name", "reach", "cell",
        ],
        &["@", "my name is", "call me"],
    ),
    (
        &["documents", "evidence"],
        &[
            "document",
            "documents",
            "contract",
            "agreement",
            "letter",
            "email",
            "emails",
            "photo",
            "photos",
            "receipt",
            "receipts",
            "record",
            "records",
            "report",
            "lease",
            "invoice",
            "texts",
            "statement",
        ],
        &[],
    ),
    (
        &["goals"],
        &[
            "want", "wants", "hope", "goal", "prefer", "rather", "outcome",
        ],
        &["would like", "i'd like", "looking for"],
    ),
    (
        &["facts", "narrative", "subjective"],
        &[
            "happened", "said", "told", "since", "started", "when", "after", "before", "feel",
            "felt", "pain", "hurts",
        ],
        &["i've been", "it was", "there was"],
    ),
    (
        &["objective", "data"],
        &[
            "pressure",
            "temperature",
            "pulse",
            "rate",
            "weight",
            "exam",
            "normal",
            "results",
            "level",
            "measured",
            "score",
        ],
        &[],
    ),
    (
        &["assessment"],
        &[
            "likely",
            "probably",
            "diagnosis",
            "consistent",
            "suggests",
            "think",
            "looks",
            "seems",
            "risk",
        ],
        &["i think", "looks like", "consistent with"],
    ),
    (
        &["plan"],
        &[
            "start",
            "stop",
            "prescribe",
            "refer",
            "test",
            "tests",
            "dose",
            "increase",
            "decrease",
            "continue",
            "return",
            "file",
            "send",
        ],
        &["follow up", "come back", "we'll", "i'll", "next time"],
    ),
];

/// Filler that a reader never needs, whatever the heading.
const FILLER: &[&str] = &[
    "okay", "ok", "yeah", "yes", "no", "right", "sure", "thanks", "thank", "great", "good",
    "perfect", "alright", "hmm", "um", "uh", "bye", "hello", "hi", "sounds",
];

fn lower_words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect()
}

/// How well a quoted line fits a heading: the heading's own words, its cue
/// words, and specifics a reader needs (numbers, dates, commitments); short
/// filler counts against it. Ties go to the model's order.
fn relevance(heading: &str, text: &str) -> i32 {
    let text_lower = text.to_lowercase();
    let words = lower_words(text);
    let heading_words: Vec<String> = lower_words(heading)
        .into_iter()
        .filter(|w| w.len() >= 4 && !["other", "lines", "described", "still"].contains(&w.as_str()))
        .collect();
    let stem = |w: &str| w.chars().take(5).collect::<String>();
    let mut score = 0;
    for h in &heading_words {
        if words.iter().any(|w| w.len() >= 4 && stem(w) == stem(h)) {
            score += 2;
        }
    }
    for (keys, cue_words, cue_phrases) in HEADING_CUES {
        if heading_words.iter().any(|h| keys.contains(&h.as_str())) {
            if has_word(&words, cue_words) {
                score += 2;
            }
            if has_phrase(&text_lower, cue_phrases) {
                score += 2;
            }
        }
    }
    if text.chars().any(|c| c.is_ascii_digit()) {
        score += 1;
    }
    if has_word(&words, WEEKDAYS_AND_MONTHS) {
        score += 1;
    }
    let content = words
        .iter()
        .filter(|w| !FILLER.contains(&w.as_str()))
        .count();
    if content <= 2 {
        score -= 3;
    } else if words.len() < 6 {
        score -= 1;
    }
    score
}

/// At most `MAX_LINES_PER_HEADING` of a heading's quotes (given in the
/// model's order): the most relevant, earlier in that order on a tie.
fn keep_most_relevant(heading: &str, quotes: Vec<Quote>) -> Vec<Quote> {
    if quotes.len() <= MAX_LINES_PER_HEADING {
        return quotes;
    }
    let mut ranked: Vec<(i32, usize, Quote)> = quotes
        .into_iter()
        .enumerate()
        .map(|(order, q)| (relevance(heading, &q.text), order, q))
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    ranked.truncate(MAX_LINES_PER_HEADING);
    ranked.into_iter().map(|(_, _, q)| q).collect()
}

/// Every part's quotes, merged: template order, then time order, no repeats,
/// at most `MAX_LINES_PER_HEADING` under each heading.
pub fn merge(parts: Vec<Vec<(String, Vec<Quote>)>>, headings: &[String]) -> String {
    let other = OTHER_HEADING.to_string();
    // A line the model put under two headings is kept under the later one
    // in template order: templates end with the conclusions (Plan, Next
    // steps, Action items), and small models also file those lines under an
    // earlier heading by speaker (measured on a SOAP visit). "Other key
    // lines" comes last on the page but gets a line only if no template
    // heading has it.
    let mut placed: Vec<Quote> = Vec::new();
    let mut sections: Vec<(usize, &String, Vec<Quote>)> = Vec::new();
    let priority = headings
        .iter()
        .enumerate()
        .rev()
        .chain([(headings.len(), &other)]);
    for (position, heading) in priority {
        let mut quotes: Vec<Quote> = parts
            .iter()
            .flat_map(|groups| groups.iter())
            .filter(|(h, _)| h == heading)
            .flat_map(|(_, q)| q.iter().cloned())
            .filter(|q| !placed.contains(q))
            .collect();
        if quotes.is_empty() {
            continue;
        }
        let mut seen = Vec::new();
        quotes.retain(|q| {
            let new = !seen.contains(q);
            seen.push(q.clone());
            new
        });
        let picked = quotes.len();
        let mut quotes = keep_most_relevant(heading, quotes);
        if quotes.len() < picked {
            log::info!(
                "Meeting notes (extract): kept {} of {picked} lines under one heading",
                quotes.len()
            );
        }
        // Only lines kept here are placed: one cut here can still go under
        // an earlier heading the model also put it under.
        placed.extend(quotes.iter().cloned());
        quotes.sort_by_key(|q| q.start_ms);
        sections.push((position, heading, quotes));
    }
    sections.sort_by_key(|(position, _, _)| *position);
    let mut out = Vec::new();
    for (_, heading, quotes) in sections {
        out.push(format!("## {heading}"));
        out.extend(quotes.iter().map(Quote::line));
        out.push(String::new());
    }
    out.join("\n").trim_end().to_string()
}

/// Extract-mode notes: the body (headings and quoted lines), the parts
/// read, the parts whose request failed, and the lines dropped.
pub struct Extracted {
    pub body: String,
    pub windows: usize,
    pub skipped: usize,
    pub dropped: usize,
}

pub fn generate(
    input: &NotesInput,
    budget: NotesBudget,
    ask: &mut Ask,
    progress: &mut dyn FnMut(NotesProgress),
) -> Result<Extracted, String> {
    let turns = turns(input.segments, input.speaker_names);
    if turns.is_empty() {
        return Err("This meeting has no transcript to write notes from.".into());
    }
    let lines: Vec<String> = turns.iter().map(turn_line).collect();
    // The reply repeats much of the transcript: half the window for it.
    let windows = split_into_windows(&lines, (budget.window_chars / 2).max(1_000));
    let headings = input.template.headings();
    let mut parts = Vec::new();
    let mut skipped = 0;
    let mut dropped = 0;
    for window in &windows {
        progress(if windows.len() == 1 {
            NotesProgress::Writing
        } else {
            NotesProgress::Reading {
                done: window.index as u32 - 1,
                total: window.total as u32,
            }
        });
        let part = (windows.len() > 1).then_some((window.index, window.total));
        match ask(build_extract_prompt(&window.text, &headings, part)) {
            Ok(reply) => {
                let reply = super::notes::sanitize_notes(&reply);
                let (groups, gone) = parse_reply(&reply, &turns, &headings);
                dropped += gone;
                parts.push(groups);
            }
            Err(e) => {
                skipped += 1;
                log::warn!(
                    "Meeting notes (extract): part {} of {} failed: {e}",
                    window.index,
                    window.total
                );
            }
        }
    }
    if parts.is_empty() {
        return Err("The AI couldn't read any part of the transcript.".into());
    }
    if dropped > 0 {
        log::info!(
            "Meeting notes (extract): {dropped} lines weren't in the transcript and were dropped"
        );
    }
    let body = merge(parts, &headings);
    let body = if body.is_empty() {
        "Nothing to note.".to_string()
    } else {
        body
    };
    Ok(Extracted {
        body,
        windows: windows.len(),
        skipped,
        dropped,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(sec: i64, speaker: &str, text: &str) -> Turn {
        Turn {
            start_ms: sec * 1000,
            speaker: speaker.into(),
            text: text.into(),
        }
    }

    fn meeting() -> Vec<Turn> {
        vec![
            turn(
                5,
                "You",
                "Okay, let's start. Priya, can you send the crash logs to Tom by Thursday?",
            ),
            turn(12, "Others", "Yes, I'll send them Thursday morning."),
            turn(40, "You", "We're moving the release to February 5th."),
        ]
    }

    fn headings() -> Vec<String> {
        vec!["Decisions".into(), "Action items".into()]
    }

    #[test]
    fn exact_quotes_are_kept_with_the_transcripts_words() {
        let reply = "## Decisions\n- [00:40] You: We're moving the release to February 5th.\n## Action items\n- [00:05] You: Priya, can you send the crash logs to Tom by Thursday?\n- [00:12] Others: I'll send them Thursday morning";
        let (groups, dropped) = parse_reply(reply, &meeting(), &headings());
        assert_eq!(dropped, 0);
        let body = merge(vec![groups], &headings());
        assert_eq!(
            body,
            "## Decisions\n- [00:40] You: We're moving the release to February 5th.\n\n## Action items\n- [00:05] You: Priya, can you send the crash logs to Tom by Thursday?\n- [00:12] Others: I'll send them Thursday morning."
        );
    }

    #[test]
    fn reworded_invented_and_prose_lines_are_dropped() {
        let reply = "## Decisions\n- [00:40] You: The release moves to February 5, 2025.\n- [00:41] Others: Marcus will book the travel.\nThe team agreed on a new date.\n## Action items\n- **Priya** — Send logs to Tom";
        let (groups, dropped) = parse_reply(reply, &meeting(), &headings());
        assert!(groups.iter().all(|(_, q)| q.is_empty()), "{groups:?}");
        assert_eq!(dropped, 4);
    }

    #[test]
    fn a_wrong_time_is_put_right_when_the_words_are_unique() {
        let reply = "## Decisions\n- [12:00] You: moving the release to February 5th";
        let (groups, dropped) = parse_reply(reply, &meeting(), &headings());
        assert_eq!(dropped, 0);
        assert_eq!(groups[0].1[0].start_ms, 40_000);
        assert_eq!(groups[0].1[0].text, "moving the release to February 5th.");
    }

    #[test]
    fn short_fragments_must_be_whole_lines() {
        let (groups, dropped) = parse_reply("- [00:05] You: send the", &meeting(), &headings());
        assert!(groups.is_empty());
        assert_eq!(dropped, 1);
    }

    #[test]
    fn unknown_headings_go_under_other_key_lines_and_parts_merge_in_time_order() {
        let a = parse_reply(
            "## Risks\n- [00:40] You: We're moving the release to February 5th.",
            &meeting(),
            &headings(),
        )
        .0;
        let b = parse_reply(
            "## Action items\n- [00:12] Others: I'll send them Thursday morning.\n## Action items\n- [00:05] You: send the crash logs to Tom by Thursday",
            &meeting(),
            &headings(),
        )
        .0;
        let body = merge(vec![a, b], &headings());
        assert_eq!(
            body,
            "## Action items\n- [00:05] You: send the crash logs to Tom by Thursday?\n- [00:12] Others: I'll send them Thursday morning.\n\n## Other key lines\n- [00:40] You: We're moving the release to February 5th."
        );
    }

    #[test]
    fn a_line_under_two_headings_stays_under_the_later_one() {
        let a = parse_reply(
            "## Decisions\n- [00:40] You: We're moving the release to February 5th.\n- [00:05] You: Priya, can you send the crash logs to Tom by Thursday?\n## Action items\n- [00:05] You: Priya, can you send the crash logs to Tom by Thursday?\n## Risks\n- [00:40] You: We're moving the release to February 5th.",
            &meeting(),
            &headings(),
        )
        .0;
        assert_eq!(
            merge(vec![a], &headings()),
            "## Decisions\n- [00:40] You: We're moving the release to February 5th.\n\n## Action items\n- [00:05] You: Priya, can you send the crash logs to Tom by Thursday?"
        );
    }

    fn quote(sec: i64, text: &str) -> Quote {
        Quote {
            start_ms: sec * 1000,
            speaker: "You".into(),
            text: text.into(),
        }
    }

    #[test]
    fn each_heading_keeps_its_most_relevant_lines_in_time_order() {
        // The model's order, as it copied them under one heading.
        let picked = vec![
            quote(1, "Okay."),
            quote(2, "Yeah, sounds good to me."),
            quote(3, "I'll send the signed lease to Maria by Friday."),
            quote(4, "So that was the whole thing really."),
            quote(5, "Can you call the landlord about the deposit?"),
            quote(6, "We talked about it for a while."),
            quote(7, "Tom will file the claim on March 3rd."),
            quote(8, "Thanks everyone."),
            quote(9, "Please book the follow-up for next week."),
            quote(10, "We need to check the 2024 invoice."),
            quote(11, "Anyway, it is what it is."),
        ];
        let headings = vec!["Action items".to_string()];
        let body = merge(vec![vec![("Action items".into(), picked)]], &headings);
        let lines: Vec<&str> = body.lines().skip(1).collect();
        assert_eq!(lines.len(), MAX_LINES_PER_HEADING, "{body}");
        for kept in [
            "Maria by Friday",
            "the landlord",
            "March 3rd",
            "book the follow-up",
            "2024 invoice",
        ] {
            assert!(body.contains(kept), "{kept} missing from\n{body}");
        }
        for cut in ["Okay.", "Thanks everyone.", "sounds good"] {
            assert!(!body.contains(cut), "{cut} kept in\n{body}");
        }
        // Time order on the page.
        let times: Vec<&str> = lines.iter().map(|l| &l[2..9]).collect();
        let mut sorted = times.clone();
        sorted.sort();
        assert_eq!(times, sorted);
    }

    #[test]
    fn a_line_cut_under_one_heading_can_stay_under_another() {
        let mut decisions: Vec<Quote> = (1..=5)
            .map(|i| quote(i, &format!("We agreed on option {i} for the budget.")))
            .collect();
        decisions.push(quote(20, "Let's go ahead with the vendor."));
        let actions: Vec<Quote> = (30..=36)
            .map(|i| quote(i, &format!("I'll send item {i} by Monday.")))
            .chain([quote(20, "Let's go ahead with the vendor.")])
            .collect();
        let headings = vec!["Decisions".to_string(), "Action items".to_string()];
        let body = merge(
            vec![vec![
                ("Decisions".into(), decisions),
                ("Action items".into(), actions),
            ]],
            &headings,
        );
        let (decision_part, action_part) = body.split_once("## Action items").unwrap();
        assert!(decision_part.contains("go ahead with the vendor"), "{body}");
        assert!(!action_part.contains("vendor"), "{body}");
        assert_eq!(
            action_part.lines().filter(|l| l.starts_with("- ")).count(),
            6
        );
    }

    #[test]
    fn the_prompt_asks_for_a_selection() {
        let short = build_extract_prompt("[00:01] You: hi", &headings(), None);
        assert!(short.contains("at most about 8 lines"), "{short}");
        assert!(
            short.contains("no more than 6 under any one heading"),
            "{short}"
        );
        let long: String = (0..90)
            .map(|i| format!("[00:{i:02}] You: line {i}\n"))
            .collect();
        assert!(build_extract_prompt(&long, &headings(), None).contains("at most about 30 lines"));
    }

    #[test]
    fn model_sizes_come_from_names() {
        assert_eq!(billions_in_name("qwen3:32b"), Some(32.0));
        assert_eq!(billions_in_name("Qwen3.6-35B-A3B-Q4_K_M"), Some(35.0));
        assert_eq!(billions_in_name("llama3.1:8b-instruct-q4"), Some(8.0));
        assert_eq!(billions_in_name("gemma3:4b"), Some(4.0));
        assert_eq!(billions_in_name("mistral-small3.2:24b"), Some(24.0));
        assert_eq!(billions_in_name("gpt-oss:120b"), Some(120.0));
        assert_eq!(billions_in_name("llama3.2"), None);
    }

    #[test]
    fn style_follows_the_model() {
        use crate::meetings::notes::NotesStyle;
        assert_eq!(
            style_for("kusema_local", "qwen3.5-4b", true),
            NotesStyle::Extract
        );
        assert_eq!(
            style_for("kusema_local", "qwen3.6-35b-a3b", true),
            NotesStyle::Full
        );
        assert_eq!(style_for("ollama", "qwen3:32b", true), NotesStyle::Full);
        assert_eq!(style_for("ollama", "qwen3:8b", true), NotesStyle::Extract);
        assert_eq!(style_for("lmstudio", "my-model", true), NotesStyle::Extract);
        assert_eq!(
            style_for("anthropic", "claude-sonnet-5-6", false),
            NotesStyle::Full
        );
    }

    #[test]
    fn the_prompt_forbids_rewording_and_lists_the_headings() {
        let p = build_extract_prompt("[00:05] You: hi", &headings(), Some((2, 3)));
        assert!(p.contains("PART 2 OF 3"));
        assert!(p.contains("WORD FOR WORD"));
        assert!(p.contains("## Decisions\n## Action items\n"));
        assert!(p.ends_with("<transcript>\n[00:05] You: hi\n</transcript>"));
    }
}
