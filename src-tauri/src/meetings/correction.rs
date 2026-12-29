//! Kusema Meetings: the rules a transcript correction pass must pass
//! (decided 2026-12-29). The pass may only fix mishearings: a model
//! returns the same lines with misheard words and names put right, and
//! Kusema checks every change before anyone sees it.
//!
//! - A reply with a different number of lines (dropped or merged lines) is
//!   rejected whole; so is one where most lines lost their time or
//!   speaker (lines reordered).
//! - A line whose time or speaker changed is rejected.
//! - Within a line, words added with nothing replaced, and words deleted
//!   with nothing in their place, are rejected.
//! - A replacement must sound like what it replaces, or like a vocabulary
//!   term: "met for men" → "metformin" passes, "pencil in" → "monofilament"
//!   and "days" → "Ferris Road" don't. Fixes aren't limited to vocabulary
//!   terms, so ordinary mishearings stay fixable.
//!
//! Every change, kept or rejected, is returned for the user to review;
//! nothing is applied without that review (the UI is Stage 3).

use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use specta::Type;

/// How alike a replacement must sound to what it replaces (0..1).
pub const SOUND_ALIKE: f32 = 0.75;
/// The same, when the replacement is a vocabulary term.
pub const SOUND_ALIKE_VOCABULARY: f32 = 0.6;
/// A replacement may not sound far longer or shorter than the original (a
/// phrase cut down to a word). Added words next to a good fix are caught
/// separately; real one-word fixes run to 1.5 ("poetry" → "podiatry").
const MAX_LENGTH_RATIO: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum Rejection {
    /// Lines were dropped, merged or added.
    LinesChanged,
    /// Lines were moved.
    LinesReordered,
    /// A line's time or speaker changed.
    TimeOrSpeakerChanged,
    InsertedWords,
    DeletedWords,
    /// The new words don't sound like the old ones.
    NotSoundAlike,
}

/// One change the pass proposed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct Change {
    /// The line's index.
    pub line: u32,
    pub before: String,
    pub after: String,
    /// None: passed the checks (still for the user to accept).
    pub rejected: Option<Rejection>,
}

/// A checked reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
pub struct Review {
    /// Set when the whole reply was rejected; `changes` is then empty.
    pub rejected: Option<Rejection>,
    pub changes: Vec<Change>,
}

impl Review {
    /// The lines with every change that passed applied (what the user
    /// sees as the suggestion).
    pub fn suggested(&self, original: &[String]) -> Vec<String> {
        let mut out = original.to_vec();
        for (i, line) in out.iter_mut().enumerate() {
            let changes: Vec<&Change> = self
                .changes
                .iter()
                .filter(|c| c.line as usize == i && c.rejected.is_none())
                .collect();
            if changes.is_empty() {
                continue;
            }
            if let Some(parsed) = parse_line(line) {
                let mut text = parsed.text.to_string();
                for c in changes {
                    text = text.replacen(&c.before, &c.after, 1);
                }
                *line = format!("{}{}", parsed.prefix, text);
            }
        }
        out
    }

    pub fn accepted(&self) -> usize {
        self.changes.iter().filter(|c| c.rejected.is_none()).count()
    }
}

static LINE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(\s*\[(\d{1,2}:\d{2}(?::\d{2})?)\]\s*([^:]{1,60}):\s*)(.*)$")
        .expect("valid regex")
});

struct Parsed<'a> {
    prefix: &'a str,
    time: &'a str,
    speaker: &'a str,
    text: &'a str,
}

fn parse_line(line: &str) -> Option<Parsed<'_>> {
    let c = LINE.captures(line)?;
    Some(Parsed {
        prefix: c.get(1)?.as_str(),
        time: c.get(2)?.as_str(),
        speaker: c.get(3)?.as_str().trim(),
        text: c.get(4)?.as_str(),
    })
}

/// Checks a correction reply (`[mm:ss] Speaker: words` lines) against
/// the lines that were sent.
pub fn review(original: &[String], reply: &[String], vocabulary: &[String]) -> Review {
    let reply: Vec<&String> = reply.iter().filter(|l| !l.trim().is_empty()).collect();
    if reply.len() != original.len() {
        return Review {
            rejected: Some(Rejection::LinesChanged),
            changes: Vec::new(),
        };
    }
    let vocabulary: Vec<Vec<String>> = vocabulary
        .iter()
        .map(|v| v.split_whitespace().map(word_key).collect())
        .collect();
    let mut changes = Vec::new();
    let mut moved = 0;
    for (i, (before, after)) in original.iter().zip(&reply).enumerate() {
        let Some(b) = parse_line(before) else {
            continue;
        };
        // Formatting the model added (bold, code) isn't a correction.
        let cleaned = after.replace("**", "").replace('`', "");
        let Some(a) = parse_line(&cleaned) else {
            moved += 1;
            continue;
        };
        if a.time != b.time || a.speaker != b.speaker {
            moved += 1;
            if a.text != b.text {
                changes.push(Change {
                    line: i as u32,
                    before: b.text.to_string(),
                    after: a.text.to_string(),
                    rejected: Some(Rejection::TimeOrSpeakerChanged),
                });
            }
            continue;
        }
        for (old, new) in word_changes(b.text, a.text) {
            let rejected = judge(&old, &new, &vocabulary);
            changes.push(Change {
                line: i as u32,
                before: old,
                after: new,
                rejected,
            });
        }
    }
    if moved * 2 > original.len() {
        return Review {
            rejected: Some(Rejection::LinesReordered),
            changes: Vec::new(),
        };
    }
    Review {
        rejected: None,
        changes,
    }
}

fn judge(old: &str, new: &str, vocabulary: &[Vec<String>]) -> Option<Rejection> {
    if old.trim().is_empty() {
        return Some(Rejection::InsertedWords);
    }
    if new.trim().is_empty() {
        return Some(Rejection::DeletedWords);
    }
    let (ko, kn) = (sound_key(old), sound_key(new));
    if ko.is_empty() || kn.is_empty() {
        return Some(Rejection::NotSoundAlike);
    }
    let threshold = if is_vocabulary(new, vocabulary) {
        SOUND_ALIKE_VOCABULARY
    } else {
        SOUND_ALIKE
    };
    let whole = similarity(&ko, &kn);
    if whole < threshold {
        return Some(Rejection::NotSoundAlike);
    }
    // Added words ride along with a good fix ("Mary Sol" → "Marisol
    // Reyes"): a shorter run of the new words sounds at least as much like
    // the old ones as the whole replacement does.
    let words: Vec<&str> = new.split_whitespace().collect();
    for len in 1..words.len() {
        for run in words.windows(len) {
            let key = sound_key(&run.join(" "));
            if !key.is_empty() && similarity(&ko, &key) >= whole.max(threshold) {
                return Some(Rejection::InsertedWords);
            }
        }
    }
    let ratio = kn.len().max(ko.len()) as f32 / kn.len().min(ko.len()) as f32;
    (ratio > MAX_LENGTH_RATIO && kn.len().max(ko.len()) > 3).then_some(if kn.len() > ko.len() {
        Rejection::InsertedWords
    } else {
        Rejection::DeletedWords
    })
}

/// The new words are a vocabulary term, or a run of words within one.
fn is_vocabulary(new: &str, vocabulary: &[Vec<String>]) -> bool {
    let words: Vec<String> = new.split_whitespace().map(word_key).collect();
    if words.is_empty() {
        return false;
    }
    vocabulary.iter().any(|term| {
        term.len() >= words.len() && term.windows(words.len()).any(|w| w == words.as_slice())
    })
}

fn word_key(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .replace('’', "'")
        .to_lowercase()
}

/// The stretches of words that differ, as (old, new) text, by a
/// longest-common-subsequence diff on words (punctuation and case alone
/// aren't changes, and keep the original's).
pub fn word_changes(before: &str, after: &str) -> Vec<(String, String)> {
    let a: Vec<&str> = before.split_whitespace().collect();
    let b: Vec<&str> = after.split_whitespace().collect();
    let ka: Vec<String> = a.iter().map(|w| word_key(w)).collect();
    let kb: Vec<String> = b.iter().map(|w| word_key(w)).collect();
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if ka[i] == kb[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    let (mut old, mut new): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    let mut flush = |old: &mut Vec<&str>, new: &mut Vec<&str>| {
        if !old.is_empty() || !new.is_empty() {
            out.push((old.join(" "), new.join(" ")));
            old.clear();
            new.clear();
        }
    };
    while i < n || j < m {
        if i < n && j < m && ka[i] == kb[j] {
            flush(&mut old, &mut new);
            i += 1;
            j += 1;
        } else if j < m && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
            new.push(b[j]);
            j += 1;
        } else {
            old.push(a[i]);
            i += 1;
        }
    }
    flush(&mut old, &mut new);
    out
}

/* ─────────────────────────── sounds ─────────────────────────── */

fn number_words(n: u64) -> String {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 10] = [
        "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    match n {
        0..=19 => ONES[n as usize].to_string(),
        20..=99 => format!(
            "{}{}",
            TENS[(n / 10) as usize],
            if !n.is_multiple_of(10) {
                ONES[(n % 10) as usize]
            } else {
                ""
            }
        ),
        100..=999 => format!(
            "{}hundred{}",
            ONES[(n / 100) as usize],
            if !n.is_multiple_of(100) {
                number_words(n % 100)
            } else {
                String::new()
            }
        ),
        _ => n
            .to_string()
            .chars()
            .map(|d| ONES[d.to_digit(10).unwrap_or(0) as usize])
            .collect(),
    }
}

fn letter_name(c: char) -> &'static str {
    match c {
        'a' => "ay",
        'b' => "bee",
        'c' => "see",
        'd' => "dee",
        'e' => "ee",
        'f' => "ef",
        'g' => "jee",
        'h' => "aych",
        'i' => "eye",
        'j' => "jay",
        'k' => "kay",
        'l' => "el",
        'm' => "em",
        'n' => "en",
        'o' => "oh",
        'p' => "pee",
        'q' => "kyu",
        'r' => "ar",
        's' => "es",
        't' => "tee",
        'u' => "you",
        'v' => "vee",
        'w' => "doubleyou",
        'x' => "ex",
        'y' => "why",
        'z' => "zee",
        _ => "",
    }
}

/// How a phrase sounds, roughly: numbers and lone letters spelled out,
/// letters that sound alike merged, vowel runs as one vowel. English-
/// centred; for other languages it still compares spelling.
pub fn sound_key(phrase: &str) -> String {
    static RUN: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+|[^\W\d_]+").expect("valid regex"));
    let lower = phrase.to_lowercase();
    let mut spelled = String::new();
    for m in RUN.find_iter(&lower) {
        let run = m.as_str();
        if run.chars().all(|c| c.is_ascii_digit()) {
            spelled.push_str(&number_words(run.parse().unwrap_or(0)));
        } else if run.chars().count() == 1 {
            let c = run.chars().next().unwrap_or(' ');
            match letter_name(c) {
                "" => spelled.push(c),
                name => spelled.push_str(name),
            }
        } else {
            spelled.push_str(run);
        }
    }
    let s = spelled
        .replace("ph", "f")
        .replace("th", "t")
        .replace("ck", "k")
        .replace("sh", "s")
        .replace("ch", "k")
        .replace("gh", "")
        .replace("qu", "k");
    let chars: Vec<char> = s.chars().collect();
    let mut key = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let next = chars.get(i + 1).copied();
        let mapped = match c {
            'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'w' | 'h' => 'a',
            'c' if matches!(next, Some('e' | 'i' | 'y')) => 's',
            'c' | 'q' | 'g' => 'k',
            'x' => {
                key.push('k');
                's'
            }
            'z' => 's',
            'd' => 't',
            'b' => 'p',
            'v' => 'f',
            c if c.is_alphabetic() => c,
            _ => continue,
        };
        if key.ends_with(mapped) {
            continue;
        }
        key.push(mapped);
    }
    if key.len() > 2 && key.ends_with('a') {
        key.pop();
    }
    key
}

fn similarity(a: &str, b: &str) -> f32 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    1.0 - prev[b.len()] as f32 / a.len().max(b.len()).max(1) as f32
}

#[cfg(test)]
#[path = "correction_tests.rs"]
mod tests;
