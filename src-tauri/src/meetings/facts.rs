//! Kusema Meetings: the facts check every set of AI notes goes through,
//! whatever wrote them. Each date, year, number, amount, phone number, email
//! address and name in the notes must appear in what the notes came from
//! (the transcript, the user's own notes, the speakers' names), as said or
//! in a plain normalized form ("five thousand" for 5,000, "fifth" for 5th).
//! Anything that doesn't is marked "(not in transcript)" where it stands,
//! so the reader sees it before relying on it.
//!
//! Found in the benchmark (docs/smart-setup-benchmark.md): every model
//! added years nobody said ("November 2024"), and some turned "Thursday"
//! into a calendar date. A month or weekday that wasn't said is caught as a
//! name; a year as a number.

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;

pub const FLAG: &str = "_(not in transcript)_";

/// What the notes may draw on, prepared once.
pub struct Sources {
    /// Every word, lowercased, without surrounding punctuation.
    words: HashSet<String>,
    /// Every number, digits only ("5000", "12.5", "2024"), number words
    /// included.
    numbers: HashSet<String>,
    /// All digits in order, per line, for phone numbers said in parts.
    digit_runs: Vec<String>,
    /// Lowercased text, for email addresses.
    lower: String,
}

static EMAIL: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[\w.+-]+@[\w-]+(?:\.[\w-]+)+").expect("valid regex"));
static PHONE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?:\+\d{1,3}[\s.-]?)?(?:\(\d{2,4}\)[\s.-]?)?\d{2,4}(?:[\s.-]\d{2,4}){1,3}")
        .expect("valid regex")
});
/// A number: optional currency, digits with thousands separators, a
/// decimal part, a percent or an ordinal ending.
/// An ordered-list marker at the start of a line ("1. "), not a fact.
static LIST_MARKER: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\s*\d+[.)]\s").expect("valid regex"));
static NUMBER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)[$€£]?\d[\d,]*(?:\.\d+)?(?:%|st|nd|rd|th|k)?\b").expect("valid regex")
});
/// `[12:34]` citations and `[1:02:03]`: Kusema's own, checked elsewhere.
static CITATION: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[\d{1,2}:\d{2}(?::\d{2})?\]").expect("valid regex"));
/// A clock time, `3:30`.
static CLOCK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\b(\d{1,2}):(\d{2})\b").expect("valid regex"));
/// An action item's owner: `**Name** —`.
static OWNER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\*\*([^*\n]{1,60})\*\*\s*[—–-]").expect("valid regex"));
static WORD: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[\p{L}][\p{L}\p{M}'’-]*").expect("valid regex"));

fn bare(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .replace('’', "'")
        .to_lowercase()
}

fn digits_of(number: &str) -> String {
    let lower = number.to_lowercase();
    let core = lower
        .trim_start_matches(['$', '€', '£'])
        .trim_end_matches(['%', 'k'])
        .trim_end_matches("st")
        .trim_end_matches("nd")
        .trim_end_matches("rd")
        .trim_end_matches("th");
    let mut out = core.replace(',', "");
    // 12.50 and 12.5 are the same amount.
    if out.contains('.') {
        out = out.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if lower.ends_with('k') && !out.contains('.') {
        out.push_str("000");
    }
    out
}

fn unit(word: &str) -> Option<u64> {
    Some(match word {
        "zero" | "oh" => 0,
        "one" | "first" => 1,
        "two" | "second" => 2,
        "three" | "third" => 3,
        "four" | "fourth" => 4,
        "five" | "fifth" => 5,
        "six" | "sixth" => 6,
        "seven" | "seventh" => 7,
        "eight" | "eighth" => 8,
        "nine" | "ninth" => 9,
        "ten" | "tenth" => 10,
        "eleven" | "eleventh" => 11,
        "twelve" | "twelfth" => 12,
        "thirteen" | "thirteenth" => 13,
        "fourteen" | "fourteenth" => 14,
        "fifteen" | "fifteenth" => 15,
        "sixteen" | "sixteenth" => 16,
        "seventeen" | "seventeenth" => 17,
        "eighteen" | "eighteenth" => 18,
        "nineteen" | "nineteenth" => 19,
        _ => return None,
    })
}

fn tens(word: &str) -> Option<u64> {
    Some(match word {
        "twenty" | "twentieth" => 20,
        "thirty" | "thirtieth" => 30,
        "forty" | "fortieth" => 40,
        "fifty" | "fiftieth" => 50,
        "sixty" | "sixtieth" => 60,
        "seventy" | "seventieth" => 70,
        "eighty" | "eightieth" => 80,
        "ninety" | "ninetieth" => 90,
        _ => return None,
    })
}

/// The numbers spoken as words in `text`: "five thousand" → 5000,
/// "twenty-five" → 25, "twenty twenty-four" → 2024 (a year), and every
/// single number word on its own too ("two" in "two thousand" is also 2).
fn spoken_numbers(text: &str) -> Vec<u64> {
    let words: Vec<String> = text
        .split(|c: char| c.is_whitespace() || c == '-')
        .map(bare)
        .filter(|w| !w.is_empty())
        .collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < words.len() {
        // A run of number words.
        let mut total: u64 = 0;
        let mut current: u64 = 0;
        let mut groups: Vec<u64> = Vec::new();
        let mut j = i;
        let mut any = false;
        while j < words.len() {
            let w = words[j].as_str();
            if let Some(u) = unit(w) {
                found.push(u);
                // A unit after a unit ("five five five"): a new group.
                if any && (!current.is_multiple_of(10) || (10..20).contains(&(current % 100))) {
                    groups.push(total + current);
                    total = 0;
                    current = 0;
                }
                current += u;
            } else if let Some(t) = tens(w) {
                found.push(t);
                // Tens after tens or a teen ("twenty twenty", "nineteen
                // ninety"): a new group, as in a year.
                if any && !current.is_multiple_of(100) {
                    groups.push(total + current);
                    total = 0;
                    current = 0;
                }
                current += t;
            } else if w == "hundred" {
                current = current.max(1) * 100;
            } else if w == "thousand" {
                total += current.max(1) * 1_000;
                current = 0;
            } else if w == "million" {
                total += current.max(1) * 1_000_000;
                current = 0;
            } else if w == "and" && any {
                j += 1;
                continue;
            } else {
                break;
            }
            any = true;
            j += 1;
        }
        if any {
            groups.push(total + current);
            for g in &groups {
                found.push(*g);
            }
            // "twenty twenty-four": two-digit groups read as a year.
            if groups.len() == 2 && groups.iter().all(|g| *g < 100) {
                found.push(groups[0] * 100 + groups[1]);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    found
}

impl Sources {
    pub fn new<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        let mut words = HashSet::new();
        let mut numbers = HashSet::new();
        let mut digit_runs = Vec::new();
        let mut lower = String::new();
        for text in texts {
            lower.push_str(&text.to_lowercase());
            lower.push('\n');
            for line in text.lines() {
                for w in WORD.find_iter(line) {
                    let b = bare(w.as_str());
                    // "Smith's" also counts as "Smith".
                    if let Some(stem) = b.strip_suffix("'s") {
                        words.insert(stem.to_string());
                    }
                    words.insert(b);
                }
                for n in NUMBER.find_iter(line) {
                    numbers.insert(digits_of(n.as_str()));
                }
                let spoken = spoken_numbers(line);
                for n in &spoken {
                    numbers.insert(n.to_string());
                }
                // Digits in order, written or spoken one by one.
                let mut run = String::new();
                for token in line.split(|c: char| c.is_whitespace() || c == ',') {
                    let b = bare(token);
                    if let Some(u) = unit(&b).filter(|u| *u < 10) {
                        run.push_str(&u.to_string());
                    } else {
                        run.extend(token.chars().filter(char::is_ascii_digit));
                    }
                }
                digit_runs.push(run);
            }
        }
        Self {
            words,
            numbers,
            digit_runs,
            lower,
        }
    }

    fn has_word(&self, word: &str) -> bool {
        let b = bare(word);
        self.words.contains(&b) || b.strip_suffix("'s").is_some_and(|s| self.words.contains(s))
    }

    fn has_number(&self, number: &str) -> bool {
        self.numbers.contains(&digits_of(number))
    }

    fn has_phone(&self, phone: &str) -> bool {
        let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
        self.digit_runs.iter().any(|run| run.contains(&digits))
    }
}

/// Words the notes may use that aren't claims: Kusema's own labels, and
/// words of the template's instructions (its headings and role names).
fn allowed_words(extra: &str) -> HashSet<String> {
    let mut allowed: HashSet<String> = [
        "you",
        "others",
        "unassigned",
        "not",
        "discussed",
        "draft",
        "note",
        "kusema",
        "title",
        "none",
        "named",
        "client",
        "patient",
        "clinician",
        "lawyer",
        "also",
        "part",
        "parts",
        "transcript",
        "unclear",
        "corrected",
        "mine",
    ]
    .iter()
    .map(|w| w.to_string())
    .collect();
    for w in WORD.find_iter(extra) {
        allowed.insert(bare(w.as_str()));
    }
    allowed
}

/// Where a sentence starts: a capital there proves nothing.
fn sentence_starts(line: &str) -> HashSet<usize> {
    let mut starts = HashSet::new();
    // The first word after markdown markers.
    if let Some(m) = WORD.find(line) {
        starts.insert(m.start());
    }
    let bytes: Vec<(usize, char)> = line.char_indices().collect();
    for (k, (_, c)) in bytes.iter().enumerate() {
        if matches!(c, '.' | '!' | '?' | ':' | '—' | '–' | '(' | '"' | '“' | ';') {
            // The next word after this mark.
            if let Some(m) = WORD.find_at(line, bytes.get(k + 1).map_or(line.len(), |(i, _)| *i)) {
                starts.insert(m.start());
            }
        }
    }
    starts
}

/// Checks `notes`; returns them with every unsupported fact marked, and
/// how many were marked. Headings and Kusema's own lines aren't checked.
pub fn check(notes: &str, sources: &Sources, template_words: &str) -> (String, usize) {
    let allowed = allowed_words(template_words);
    let mut flagged = 0;
    let mut out = Vec::new();
    for line in notes.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#')
            || trimmed.starts_with("_Note:")
            || trimmed.starts_with("**Draft")
        {
            out.push(line.to_string());
            continue;
        }
        // (byte position after the fact, so marks go in right after it).
        let mut marks: Vec<usize> = Vec::new();
        let mut covered: Vec<(usize, usize)> = CITATION
            .find_iter(line)
            .map(|m| (m.start(), m.end()))
            .collect();
        let is_covered = |covered: &[(usize, usize)], s: usize, e: usize| {
            covered.iter().any(|(a, b)| s < *b && e > *a)
        };
        for m in EMAIL.find_iter(line) {
            covered.push((m.start(), m.end()));
            if !sources.lower.contains(&m.as_str().to_lowercase()) {
                marks.push(m.end());
            }
        }
        for m in PHONE.find_iter(line) {
            let digits = m.as_str().chars().filter(char::is_ascii_digit).count();
            if digits < 7 || is_covered(&covered, m.start(), m.end()) {
                continue;
            }
            covered.push((m.start(), m.end()));
            if !sources.has_phone(m.as_str()) {
                marks.push(m.end());
            }
        }
        for c in CLOCK.captures_iter(line) {
            let whole = c.get(0).expect("match");
            if is_covered(&covered, whole.start(), whole.end()) {
                continue;
            }
            covered.push((whole.start(), whole.end()));
            let minutes = c[2].trim_start_matches('0');
            let ok = sources.has_number(&c[1])
                && (minutes.is_empty() || sources.has_number(minutes) || sources.has_number(&c[2]));
            if !ok {
                marks.push(whole.end());
            }
        }
        // An owner is a name even at the start of the line.
        for c in OWNER.captures_iter(line) {
            let whole = c.get(0).expect("match");
            let name = c.get(1).expect("group");
            covered.push((name.start(), name.end()));
            let unknown = WORD.find_iter(name.as_str()).any(|w| {
                let b = bare(w.as_str());
                !allowed.contains(&b) && !sources.has_word(w.as_str())
            });
            if unknown {
                // Right after the closing `**`.
                marks.push(name.end() + 2);
            }
            let _ = whole;
        }
        let skip_to = LIST_MARKER.find(line).map_or(0, |m| m.end());
        for m in NUMBER.find_iter(line) {
            if m.start() < skip_to || is_covered(&covered, m.start(), m.end()) {
                continue;
            }
            if !sources.has_number(m.as_str()) {
                marks.push(m.end());
            }
        }
        let starts = sentence_starts(line);
        for m in WORD.find_iter(line) {
            let word = m.as_str();
            let first = word.chars().next().unwrap_or('a');
            if !first.is_uppercase()
                || word.chars().count() < 2
                || starts.contains(&m.start())
                || is_covered(&covered, m.start(), m.end())
            {
                continue;
            }
            let b = bare(word);
            if allowed.contains(&b) || sources.has_word(word) {
                continue;
            }
            marks.push(m.end());
        }
        if marks.is_empty() {
            out.push(line.to_string());
            continue;
        }
        marks.sort_unstable();
        marks.dedup();
        flagged += marks.len();
        let mut marked = String::with_capacity(line.len() + marks.len() * 24);
        let mut last = 0;
        for at in marks {
            marked.push_str(&line[last..at]);
            marked.push(' ');
            marked.push_str(FLAG);
            last = at;
        }
        marked.push_str(&line[last..]);
        out.push(marked);
    }
    (out.join("\n"), flagged)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(notes: &str, transcript: &str) -> (String, usize) {
        check(
            notes,
            &Sources::new([transcript]),
            "## Summary\n## Action items",
        )
    }

    #[test]
    fn invented_years_and_dates_are_marked() {
        let transcript = "You: Let's move the release to February fifth.\nOthers: Thursday works for the review.";
        let (notes, n) = run(
            "- Release moved to February 5th.\n- Review on Thursday, January 2, 2024.",
            transcript,
        );
        assert_eq!(n, 3, "{notes}");
        assert!(notes.contains("February 5th.\n"));
        assert!(notes.contains(&format!("January {FLAG}")));
        assert!(notes.contains(&format!("2 {FLAG}")));
        assert!(notes.contains(&format!("2024 {FLAG}")));
        assert!(notes.contains("Thursday,"));
    }

    #[test]
    fn spoken_numbers_count() {
        let transcript = "Others: The retainer is five thousand dollars, and we want twenty twenty-six. Call me at five five five, two one two, nine nine eight seven.";
        let (notes, n) = run(
            "- Retainer: $5,000; target 2026; phone 555-212-9987.",
            transcript,
        );
        assert_eq!(n, 0, "{notes}");
        let (notes, n) = run("- Retainer: $7,500.", transcript);
        assert_eq!(n, 1, "{notes}");
    }

    #[test]
    fn invented_names_and_contacts_are_marked() {
        let transcript =
            "You: Priya will send the logs to Tom.\nOthers: Email me at tom@example.com.";
        let (notes, n) = run(
            "## Action items\n- [ ] **Priya** — Send the logs to Tom (tom@example.com).\n- [ ] **Marcus** — Book travel; email marcus@example.org.",
            transcript,
        );
        assert_eq!(n, 2, "{notes}");
        assert!(
            notes.contains(&format!("Marcus {FLAG}"))
                || notes.contains(&format!("Marcus** {FLAG}"))
        );
        assert!(notes.contains(&format!("marcus@example.org {FLAG}")));
        assert!(!notes.contains(&format!("Tom {FLAG}")));
    }

    #[test]
    fn labels_headings_citations_and_sentence_starts_pass() {
        let transcript = "You: We agreed on the budget.";
        let (notes, n) = run(
            "## Summary\nThe team agreed on the budget. Not discussed: dates.\n- [ ] **Unassigned** — Confirm the budget [00:12].\n1. Budget agreed.",
            transcript,
        );
        assert_eq!(n, 0, "{notes}");
    }

    #[test]
    fn amounts_in_other_forms_match() {
        let transcript = "Others: It's twelve fifty an hour, 3:30 on Friday, 15% off.";
        let (_, n) = run("- $12.50 an hour; 3:30 Friday; 15% discount.", transcript);
        // "twelve fifty" is 12 and 50, not 12.5: the amount is marked, the rest passes.
        assert_eq!(n, 1);
        let (_, n) = run("- 3:30 Friday; 15% discount.", transcript);
        assert_eq!(n, 0);
    }
}
