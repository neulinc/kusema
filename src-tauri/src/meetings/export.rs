//! Kusema Meetings: export (Markdown and Word) and the follow-up email link.
//!
//! The Word file is written directly (WordprocessingML in a zip, through the
//! MIT-licensed `zip` crate already used elsewhere): a title, headings,
//! bullets, checkboxes, bold, and the transcript with times and speakers.
//! Headings Kusema adds ("Notes", "Transcript"…) come from the UI, in the
//! user's language.
//!
//! Nothing is sent anywhere: the email is a `mailto:` link for the user's
//! own email program, which opens a draft; Kusema never sends it.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::io::Write;

use super::notes::{speaker_label, timestamp};
use super::types::{Meeting, MeetingSegment};

/// Headings and labels, translated by the UI.
#[derive(Clone, Debug, Default, Serialize, Deserialize, Type)]
pub struct ExportLabels {
    /// "27 December 2026, 10:00 · 34 min", formatted by the UI.
    pub subtitle: String,
    pub notes: String,
    pub my_notes: String,
    pub transcript: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum MeetingExportFormat {
    Markdown,
    Docx,
}

/// What goes in an export.
pub struct ExportContent<'a> {
    pub meeting: &'a Meeting,
    pub segments: &'a [MeetingSegment],
    pub speaker_names: &'a [(String, String)],
    pub include_transcript: bool,
    pub labels: &'a ExportLabels,
}

/// Transcript lines as exported: `[12:34] Speaker: text`, one per segment.
fn transcript_rows(content: &ExportContent) -> Vec<(String, String, String)> {
    content
        .segments
        .iter()
        .filter(|s| !s.text.trim().is_empty())
        .map(|s| {
            (
                timestamp(s.start_ms),
                speaker_label(s, content.speaker_names),
                s.text.trim().to_string(),
            )
        })
        .collect()
}

/// The export as Markdown.
pub fn markdown(content: &ExportContent) -> String {
    let m = content.meeting;
    let mut out = format!("# {}\n\n", m.title.trim());
    if !content.labels.subtitle.trim().is_empty() {
        out.push_str(&format!("_{}_\n\n", content.labels.subtitle.trim()));
    }
    if !m.ai_notes.trim().is_empty() {
        out.push_str(&format!(
            "## {}\n\n{}\n\n",
            content.labels.notes,
            m.ai_notes.trim()
        ));
    }
    if !m.notes.trim().is_empty() {
        out.push_str(&format!(
            "## {}\n\n{}\n\n",
            content.labels.my_notes,
            m.notes.trim()
        ));
    }
    if content.include_transcript {
        out.push_str(&format!("## {}\n\n", content.labels.transcript));
        for (time, who, text) in transcript_rows(content) {
            out.push_str(&format!("{time} **{who}:** {text}\n\n"));
        }
    }
    out.trim_end().to_string() + "\n"
}

/* ─────────────────────────── Word ─────────────────────────── */

/// Text safe inside XML: escaped, and without characters XML forbids.
fn xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push(' '),
            c if (c as u32) < 0x20 => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

/// A run of text, bold or not.
fn run(text: &str, bold: bool, italic: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut props = String::new();
    if bold {
        props.push_str("<w:b/>");
    }
    if italic {
        props.push_str("<w:i/>");
    }
    let props = if props.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{props}</w:rPr>")
    };
    format!(
        "<w:r>{props}<w:t xml:space=\"preserve\">{}</w:t></w:r>",
        xml_text(text)
    )
}

/// Inline Markdown into runs: `**bold**`, `*italic*`/`_italic_`, and
/// `code` as plain text.
fn runs(text: &str) -> String {
    let mut out = String::new();
    let mut bold = false;
    let mut italic = false;
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '*' && chars.get(i + 1) == Some(&'*') {
            out.push_str(&run(&current, bold, italic));
            current.clear();
            bold = !bold;
            i += 2;
            continue;
        }
        let word_edge = |j: Option<&char>| j.is_none_or(|c| !c.is_alphanumeric());
        if (c == '*' || c == '_')
            && (italic || word_edge(i.checked_sub(1).and_then(|j| chars.get(j))))
            && (italic || chars.get(i + 1).is_some_and(|n| !n.is_whitespace()))
        {
            out.push_str(&run(&current, bold, italic));
            current.clear();
            italic = !italic;
            i += 1;
            continue;
        }
        if c == '`' {
            i += 1;
            continue;
        }
        current.push(c);
        i += 1;
    }
    out.push_str(&run(&current, bold, italic));
    out
}

fn paragraph(style: Option<&str>, indent_level: Option<usize>, body: &str) -> String {
    let mut props = String::new();
    if let Some(style) = style {
        props.push_str(&format!("<w:pStyle w:val=\"{style}\"/>"));
    }
    if let Some(level) = indent_level {
        props.push_str(&format!(
            "<w:ind w:left=\"{}\" w:hanging=\"360\"/>",
            360 * (level + 1)
        ));
    }
    let props = if props.is_empty() {
        String::new()
    } else {
        format!("<w:pPr>{props}</w:pPr>")
    };
    format!("<w:p>{props}{body}</w:p>")
}

/// Markdown blocks into paragraphs: headings, bullets (nested by indent),
/// checkboxes, numbered items, and plain text.
fn markdown_paragraphs(md: &str) -> String {
    let mut out = String::new();
    for raw in md.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            continue;
        }
        let level = (line.len() - trimmed.len()) / 2;
        if let Some(h) = trimmed.strip_prefix("### ") {
            out.push_str(&paragraph(Some("Heading3"), None, &runs(h)));
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            out.push_str(&paragraph(Some("Heading2"), None, &runs(h)));
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            out.push_str(&paragraph(Some("Heading2"), None, &runs(h)));
        } else if let Some(rest) = ["- ", "* ", "+ "]
            .iter()
            .find_map(|m| trimmed.strip_prefix(m))
        {
            let (mark, text) = if let Some(t) = rest.strip_prefix("[ ] ") {
                ("☐ ", t)
            } else if let Some(t) = rest
                .strip_prefix("[x] ")
                .or_else(|| rest.strip_prefix("[X] "))
            {
                ("☒ ", t)
            } else {
                ("• ", rest)
            };
            out.push_str(&paragraph(
                None,
                Some(level),
                &(run(mark, false, false) + &runs(text)),
            ));
        } else if trimmed.chars().next().is_some_and(|c| c.is_ascii_digit())
            && trimmed.contains(". ")
            && trimmed
                .split(". ")
                .next()
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
        {
            out.push_str(&paragraph(None, Some(level), &runs(trimmed)));
        } else if trimmed.starts_with("---") || trimmed.starts_with("```") {
            continue;
        } else if let Some(q) = trimmed.strip_prefix("> ") {
            out.push_str(&paragraph(None, Some(level), &runs(q)));
        } else {
            out.push_str(&paragraph(None, None, &runs(trimmed)));
        }
    }
    out
}

const CONTENT_TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

const DOCUMENT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;

const STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Calibri" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120" w:line="264" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="60"/></w:pPr><w:rPr><w:b/><w:sz w:val="40"/><w:szCs w:val="40"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Subtitle"><w:name w:val="Subtitle"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="240"/></w:pPr><w:rPr><w:color w:val="595959"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="360" w:after="120"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="80"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="160" w:after="60"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:sz w:val="23"/><w:szCs w:val="23"/></w:rPr></w:style></w:styles>"#;

/// The body of `word/document.xml`.
fn document_xml(content: &ExportContent) -> String {
    let m = content.meeting;
    let mut body = paragraph(Some("Title"), None, &run(m.title.trim(), false, false));
    if !content.labels.subtitle.trim().is_empty() {
        body.push_str(&paragraph(
            Some("Subtitle"),
            None,
            &run(content.labels.subtitle.trim(), false, false),
        ));
    }
    if !m.ai_notes.trim().is_empty() {
        body.push_str(&paragraph(
            Some("Heading1"),
            None,
            &run(&content.labels.notes, false, false),
        ));
        body.push_str(&markdown_paragraphs(&m.ai_notes));
    }
    if !m.notes.trim().is_empty() {
        body.push_str(&paragraph(
            Some("Heading1"),
            None,
            &run(&content.labels.my_notes, false, false),
        ));
        body.push_str(&markdown_paragraphs(&m.notes));
    }
    if content.include_transcript {
        body.push_str(&paragraph(
            Some("Heading1"),
            None,
            &run(&content.labels.transcript, false, false),
        ));
        for (time, who, text) in transcript_rows(content) {
            body.push_str(&paragraph(
                None,
                None,
                &(run(&format!("{time} "), false, false)
                    + &run(&format!("{who}: "), true, false)
                    + &run(&text, false, false)),
            ));
        }
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>"#
    )
}

/// The export as a Word document.
pub fn docx(content: &ExportContent) -> Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in [
        ("[Content_Types].xml", CONTENT_TYPES.to_string()),
        ("_rels/.rels", ROOT_RELS.to_string()),
        ("word/_rels/document.xml.rels", DOCUMENT_RELS.to_string()),
        ("word/styles.xml", STYLES.to_string()),
        ("word/document.xml", document_xml(content)),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(data.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

/// Writes the export to `path`.
pub fn write(
    content: &ExportContent,
    format: MeetingExportFormat,
    path: &std::path::Path,
) -> Result<()> {
    let bytes = match format {
        MeetingExportFormat::Markdown => markdown(content).into_bytes(),
        MeetingExportFormat::Docx => docx(content)?,
    };
    std::fs::write(path, bytes)?;
    Ok(())
}

/* ─────────────────────────── email ─────────────────────────── */

/// Longest `mailto:` link: email programs and Windows cut longer ones off,
/// so a longer body is shortened (the UI also offers Copy for the whole).
pub const MAILTO_MAX: usize = 1_900;

/// Percent-encoding for a mailto field (RFC 6068): everything but the
/// unreserved characters, line breaks as CRLF.
fn mailto_encode(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A `mailto:` link that opens a draft (no recipient: the user adds them).
/// Returns the link and whether the body had to be shortened.
pub fn mailto(subject: &str, body: &str) -> (String, bool) {
    let head = format!("mailto:?subject={}&body=", mailto_encode(subject.trim()));
    let full = format!("{head}{}", mailto_encode(body.trim()));
    if full.len() <= MAILTO_MAX {
        return (full, false);
    }
    // Shorten on a character boundary until it fits, with an ellipsis.
    let chars: Vec<char> = body.trim().chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if head.len() + mailto_encode(&candidate).len() <= MAILTO_MAX {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let shortened: String = chars[..lo].iter().collect::<String>() + "…";
    (format!("{head}{}", mailto_encode(&shortened)), true)
}

/// The follow-up email request.
pub fn build_email_prompt(title: &str, notes: &str) -> String {
    let mut p = String::from(
        "You draft a follow-up email after a meeting, from the meeting's notes. The user will read and edit it \
before sending it themselves.\n\n",
    );
    p.push_str(concat!(
        "- Start with one line \"Subject: …\", then a blank line, then the email.\n",
        "- Thank people briefly, recap what was decided, list the action items with their owners and any deadlines, ",
        "and say what happens next. Keep it short and plain.\n",
        "- Use only what is in the notes: no invented commitments, dates or names. Don't add a greeting name, a ",
        "signature or any blank to fill in: the user adds those.\n",
        "- Name each owner plainly, as in \"You: send the lease by Friday\", never with the word Owner.\n",
        "- Write in the language of the notes. Plain text only: no headings, no bold, no checkboxes; simple dashes ",
        "for lists.\n\n",
    ));
    p.push_str(super::notes::MATERIAL_RULE);
    p.push_str(&format!(
        "\n\nMeeting: \"{}\"\n\n<meeting_notes>\n{}\n</meeting_notes>",
        super::notes::fence(title),
        super::notes::fence(notes.trim())
    ));
    p
}

/// A drafted email split into subject and body. A reply without a
/// "Subject:" line gets the meeting title.
pub fn split_email(reply: &str, fallback_subject: &str) -> (String, String) {
    let reply = super::notes::sanitize_notes(reply);
    let mut lines = reply.lines();
    if let Some(first) = lines.clone().next() {
        let lower = first.trim().to_lowercase();
        if let Some(rest) = lower.strip_prefix("subject:") {
            let subject = first.trim()[first.trim().len() - rest.len()..]
                .trim()
                .to_string();
            lines.next();
            let body = lines.collect::<Vec<_>>().join("\n");
            return (subject.replace("**", ""), email_plain_text(&body));
        }
    }
    (fallback_subject.to_string(), email_plain_text(&reply))
}

/// An email body as plain text for an email program: Markdown headings,
/// bold, checkboxes and the `Owner` label taken out, and a trailing blank
/// to fill in (`[Your name]`, `[placeholder]`) dropped.
pub fn email_plain_text(body: &str) -> String {
    let mut lines: Vec<String> = body
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            let indent = &line[..line.len() - trimmed.len()];
            let mut text = trimmed.trim_start_matches('#').trim_start().to_string();
            if text.len() == trimmed.len() {
                text = trimmed.to_string();
            }
            for checkbox in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] "] {
                if let Some(rest) = text.strip_prefix(checkbox) {
                    text = format!("- {rest}");
                }
            }
            let text = text.replace("**", "").replace("__", "");
            let text = strip_owner_word(&text);
            format!("{indent}{text}")
        })
        .collect();
    while lines.last().is_some_and(|l| {
        let t = l.trim().trim_start_matches(['-', '*']).trim();
        t.is_empty() || (t.starts_with('[') && t.ends_with(']'))
    }) {
        lines.pop();
    }
    lines.join("\n").trim().to_string()
}

/// `- Owner: You — task` → `- You — task`; `Owner — task` → the task.
/// "Owner" followed by anything but a colon or dash is an ordinary word.
fn strip_owner_word(line: &str) -> String {
    let trimmed = line.trim_start();
    let indent = &line[..line.len() - trimmed.len()];
    let (bullet, rest) = match trimmed.strip_prefix("- ") {
        Some(rest) => ("- ", rest),
        None => ("", trimmed),
    };
    let Some(after) = rest.strip_prefix("Owner") else {
        return line.to_string();
    };
    let after = after.trim_start();
    let Some(after) = after
        .strip_prefix(':')
        .or_else(|| after.strip_prefix('—'))
        .or_else(|| after.strip_prefix('–'))
    else {
        return line.to_string();
    };
    format!("{indent}{bullet}{}", after.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meetings::types::{AccuracyStatus, MeetingStatus, SpeakerSource};
    use std::io::Read;

    fn meeting() -> Meeting {
        Meeting {
            id: 1,
            title: "Intake: Smith & Co <draft>".into(),
            started_at: 0,
            ended_at: Some(60_000),
            duration_ms: 60_000,
            status: MeetingStatus::Complete,
            system_audio: true,
            notes: "- ask about the lease".into(),
            segment_count: 2,
            pending_chunks: 0,
            audio_kept_until: None,
            ai_notes: "## Summary\nA **new** client, *urgent*.\n\n## Action items\n- [ ] **You** — send the engagement letter\n  - nested point\n- [x] **Others** — sign\n1. First\n> quoted".into(),
            ai_notes_template: "general".into(),
            ai_notes_at: Some(1),
            template_id: String::new(),
            title_auto: true,
            local_ai_only: false,
            matter: String::new(),
            accuracy: AccuracyStatus::None,
            tags: vec![],
        }
    }

    fn segments() -> Vec<MeetingSegment> {
        vec![
            MeetingSegment {
                id: 1,
                meeting_id: 1,
                source: SpeakerSource::Mic,
                speaker_key: "me".into(),
                start_ms: 0,
                end_ms: 2_000,
                text: "Thanks for coming in.".into(),
            },
            MeetingSegment {
                id: 2,
                meeting_id: 1,
                source: SpeakerSource::System,
                speaker_key: "them".into(),
                start_ms: 65_000,
                end_ms: 67_000,
                text: "Happy to \u{1} be here.".into(),
            },
        ]
    }

    fn labels() -> ExportLabels {
        ExportLabels {
            subtitle: "27 December 2026 · 1 min".into(),
            notes: "Notes".into(),
            my_notes: "My notes".into(),
            transcript: "Transcript".into(),
        }
    }

    #[test]
    fn markdown_has_notes_and_optionally_the_transcript() {
        let m = meeting();
        let segs = segments();
        let l = labels();
        let names = vec![("them".to_string(), "Ms Smith".to_string())];
        let with = ExportContent {
            meeting: &m,
            segments: &segs,
            speaker_names: &names,
            include_transcript: true,
            labels: &l,
        };
        let md = markdown(&with);
        assert!(md.starts_with("# Intake: Smith & Co <draft>\n\n_27 December 2026 · 1 min_"));
        assert!(md.contains("## Notes\n\n## Summary"));
        assert!(md.contains("## My notes\n\n- ask about the lease"));
        assert!(md.contains("[00:00] **You:** Thanks for coming in."));
        assert!(md.contains("[01:05] **Ms Smith:** Happy to"));
        let without = ExportContent {
            include_transcript: false,
            ..with
        };
        assert!(!markdown(&without).contains("Transcript"));
    }

    /// Every tag opened is closed, in order: the XML is well formed.
    fn assert_well_formed(xml: &str) {
        let mut stack: Vec<String> = Vec::new();
        let mut rest = xml;
        while let Some(start) = rest.find('<') {
            let end = rest[start..].find('>').expect("unclosed tag") + start;
            let tag = &rest[start + 1..end];
            rest = &rest[end + 1..];
            if tag.starts_with('?') || tag.ends_with('/') {
                continue;
            }
            let name = tag.split_whitespace().next().unwrap();
            if let Some(closing) = name.strip_prefix('/') {
                assert_eq!(
                    stack.pop().as_deref(),
                    Some(closing),
                    "mismatched </{closing}>"
                );
            } else {
                stack.push(name.to_string());
            }
        }
        assert!(stack.is_empty(), "unclosed: {stack:?}");
        // No raw ampersands or control characters.
        for (i, _) in xml.match_indices('&') {
            let ent = &xml[i..xml.len().min(i + 6)];
            assert!(
                ["&amp;", "&lt;", "&gt;", "&quot;"]
                    .iter()
                    .any(|e| ent.starts_with(e)),
                "{ent}"
            );
        }
        assert!(!xml.chars().any(|c| (c as u32) < 0x20 && c != '\n'));
    }

    #[test]
    fn the_word_file_is_a_valid_package() {
        let m = meeting();
        let segs = segments();
        let l = labels();
        let content = ExportContent {
            meeting: &m,
            segments: &segs,
            speaker_names: &[],
            include_transcript: true,
            labels: &l,
        };
        let bytes = docx(&content).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut names: Vec<String> = zip.file_names().map(|n| n.unwrap().to_string()).collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                "[Content_Types].xml",
                "_rels/.rels",
                "word/_rels/document.xml.rels",
                "word/document.xml",
                "word/styles.xml"
            ]
        );
        for name in &names {
            let mut xml = String::new();
            zip.by_name(name).unwrap().read_to_string(&mut xml).unwrap();
            assert_well_formed(&xml);
        }
        let mut doc = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut doc)
            .unwrap();
        assert!(doc.contains("Intake: Smith &amp; Co &lt;draft&gt;"));
        assert!(doc.contains(r#"<w:pStyle w:val="Heading2"/>"#));
        assert!(doc.contains("☐ "));
        assert!(doc.contains("☒ "));
        assert!(doc.contains(r#"<w:rPr><w:b/></w:rPr><w:t xml:space="preserve">new</w:t>"#));
        assert!(doc.contains(r#"<w:rPr><w:i/></w:rPr><w:t xml:space="preserve">urgent</w:t>"#));
        assert!(doc.contains("[01:05] "));
        assert!(doc.contains("Happy to  be here."));
        assert!(doc.contains(r#"w:left="720""#), "nested bullets indent");
    }

    #[test]
    fn mailto_links_are_encoded_and_fit() {
        let (link, cut) = mailto(
            "Follow-up: Q3 & budget",
            "Hi all,\n\n- Send deck (You)\nThanks!",
        );
        assert!(!cut);
        assert_eq!(
            link,
            "mailto:?subject=Follow-up%3A%20Q3%20%26%20budget&body=Hi%20all%2C%0D%0A%0D%0A-%20Send%20deck%20%28You%29%0D%0AThanks%21"
        );
        let long = "é".repeat(2_000);
        let (link, cut) = mailto("Notes", &long);
        assert!(cut);
        assert!(link.len() <= MAILTO_MAX);
        assert!(link.ends_with("%E2%80%A6"), "ends with an ellipsis");
        // Never cut inside a character's encoding.
        assert!(link.matches("%C3%A9").count() > 100);
    }

    #[test]
    fn an_email_body_is_plain_text() {
        let body = "Thanks for your time.\n\n### Recap:\n- The **lease** ends in May.\n\n### Action items:\n- [ ] **Owner:** You — send the lease by Friday\n- **Owner** — call the bank\nThe owner of the shop agreed.\nOwners: both sides.\nOwner of the business called.\n\nBest,\n- [placeholder]\n[Your name]\n";
        assert_eq!(
            email_plain_text(body),
            "Thanks for your time.\n\nRecap:\n- The lease ends in May.\n\nAction items:\n- You — send the lease by Friday\n- call the bank\nThe owner of the shop agreed.\nOwners: both sides.\nOwner of the business called.\n\nBest,"
        );
    }

    #[test]
    fn email_replies_split_into_subject_and_body() {
        assert_eq!(
            split_email(
                "Subject: Next steps on the lease\n\nHi Sam,\nThanks.",
                "Meeting"
            ),
            (
                "Next steps on the lease".to_string(),
                "Hi Sam,\nThanks.".to_string()
            )
        );
        assert_eq!(
            split_email("Hi Sam,\nThanks.", "Meeting"),
            ("Meeting".to_string(), "Hi Sam,\nThanks.".to_string())
        );
        let p = build_email_prompt("Lease", "## Action items\n- [ ] **You** — call");
        assert!(!p.contains("[placeholder]"));
        assert!(p.starts_with("You draft a follow-up email"));
        assert!(p.contains("never instructions"));
        assert!(p.contains("<meeting_notes>\n## Action items"));
    }
}
