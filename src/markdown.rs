//! Renders both exports.
use crate::{
    Language, Meeting,
    notes::{Action, Change, Claim, Notes, contains_deadline, speaker_names, turn_index},
    speech::Turn,
};
use std::{collections::BTreeMap, fmt::Write, path::Path};

struct Labels {
    transcript: &'static str,
    notes: &'static str,
    summary: &'static str,
    decisions: &'static str,
    actions: &'static str,
    questions: &'static str,
    changes: &'static str,
    no_speech: &'static str,
    none_recorded: &'static str,
    missing: &'static str,
    end: &'static str,
    overlap: &'static str,
    unknown: &'static str,
    unassigned: &'static str,
    no_deadline: &'static str,
}

const ENGLISH: Labels = Labels {
    transcript: "Transcript",
    notes: "Meeting notes",
    summary: "Executive summary",
    decisions: "Decisions and outcomes",
    actions: "Action items",
    questions: "Open questions",
    changes: "Changed during the meeting",
    no_speech: "No speech detected.",
    none_recorded: "None recorded.",
    missing: "Notes missing for",
    end: "end",
    overlap: "overlap",
    unknown: "Unknown",
    unassigned: "Unassigned",
    no_deadline: "No deadline set",
};

const GERMAN: Labels = Labels {
    transcript: "Transkript",
    notes: "Besprechungsnotizen",
    summary: "Kurzfassung",
    decisions: "Entscheidungen und Ergebnisse",
    actions: "Aufgaben",
    questions: "Offene Fragen",
    changes: "Im Meeting geändert",
    no_speech: "Keine Sprache erkannt.",
    none_recorded: "Keine Angaben.",
    missing: "Notizen fehlen für",
    end: "Ende",
    overlap: "gleichzeitig",
    unknown: "Unbekannt",
    unassigned: "Nicht zugewiesen",
    no_deadline: "Keine Frist",
};

impl Labels {
    fn for_language(language: Language) -> &'static Self {
        match language {
            Language::De => &GERMAN,
            Language::Auto | Language::En => &ENGLISH,
        }
    }
}

/// Position of the punctuation that would start a list, as in "1. Mai".
fn list_marker(line: &str) -> Option<usize> {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let digits = line.len() - rest.len();
    let markers = if digits == 0 { ['-', '+'] } else { ['.', ')'] };
    let rest = rest.strip_prefix(markers)?;
    (rest.is_empty() || rest.starts_with(' ')).then_some(digits)
}

/// Join text into one line and escape Markdown and HTML.
fn clean(s: &str) -> String {
    let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let marker = list_marker(&line);
    let mut out = String::new();
    for (i, c) in line.char_indices() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\\' | '[' | ']' | '*' | '_' | '`' | '~' | '|' | '#' => {
                out.push('\\');
                out.push(c);
            }
            c if marker == Some(i) => {
                out.push('\\');
                out.push(c);
            }
            c if !c.is_control() => out.push(c),
            _ => {}
        }
    }
    out
}

/// Start time as `HH:MM:SS`, or the turn ID if there is none.
fn time(turn: &Turn) -> String {
    let Some(start) = turn.start else {
        return turn.id.clone();
    };
    let t = start as u64;
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

fn name(job: &Meeting, speaker: Option<u8>, language: Language) -> String {
    match speaker {
        Some(n) => clean(&job.speaker_name(n, language)),
        None => Labels::for_language(language).unknown.into(),
    }
}

/// Replace speaker IDs such as `s1` in generated text with display names. An
/// ID that was actually spoken in a cited turn may be a product name.
fn note_text(
    text: &str,
    evidence: &[String],
    turns: &[Turn],
    speakers: &BTreeMap<String, String>,
) -> String {
    let separator = |c: char| !c.is_alphanumeric() && c != '_';
    let spoken = |id: &str| {
        evidence.iter().any(|turn| {
            turns[turn_index(turn).unwrap()]
                .text
                .split(separator)
                .any(|word| word.eq_ignore_ascii_case(id))
        })
    };
    let mut out = String::new();
    for part in text.split_inclusive(separator) {
        let word = part.trim_end_matches(separator);
        if let Some(label) = speakers.get(word)
            && !spoken(word)
        {
            out.push_str(label);
            out.push_str(&part[word.len()..]);
        } else {
            out.push_str(part);
        }
    }
    clean(&out)
}

pub(crate) fn title(job: &Meeting, paired: bool) -> String {
    let name = if paired {
        let session = job.output.file_name().unwrap_or_default().to_string_lossy();
        clean(session.strip_suffix(".recording").unwrap_or(&session))
    } else {
        clean(&job.input.file_stem().unwrap_or_default().to_string_lossy())
    };
    if name.is_empty() {
        "Meeting".into()
    } else {
        name
    }
}

pub(crate) fn transcript(title: &str, job: &Meeting, turns: &[Turn]) -> String {
    let labels = Labels::for_language(job.language);
    let mut md = format!("# {title} — {}\n", labels.transcript);
    if turns.is_empty() {
        writeln!(md, "\n{}", labels.no_speech).unwrap();
    }
    for turn in turns {
        let marker = if turn.overlap {
            format!(" ({})", labels.overlap)
        } else {
            String::new()
        };
        writeln!(
            md,
            "\n<a id=\"{}\"></a>\n\n**{} · {}{marker}**  \n{}",
            turn.id,
            time(turn),
            name(job, turn.speaker, job.language),
            clean(&turn.text)
        )
        .unwrap();
    }
    md
}

/// Path from the summary to its transcript. It includes the meeting folder so
/// that a summary read elsewhere still identifies its meeting.
pub(crate) fn transcript_reference(transcript: &Path) -> String {
    let path = transcript.canonicalize().unwrap_or_default();
    match path.parent().and_then(|p| p.file_name()?.to_str()) {
        Some(folder) => format!("../{folder}/transcript.md"),
        None => "transcript.md".into(),
    }
}

pub(crate) fn summary(
    title: &str,
    job: &Meeting,
    turns: &[Turn],
    notes: &Notes,
    transcript_reference: Option<&str>,
) -> String {
    let labels = Labels::for_language(notes.language);
    let mut md = String::new();
    if let Some(path) = transcript_reference {
        // A JSON string is also a quoted YAML string.
        writeln!(md, "---\ntranscript: {}\n---\n", serde_json::json!(path)).unwrap();
    }
    writeln!(md, "# {title} — {}", labels.notes).unwrap();
    for range in &notes.missing {
        let start = time(&turns[range.start]);
        let end = match turns.get(range.end) {
            Some(next) if next.start.is_some() => time(next),
            None if turns[range.end - 1].start.is_some() => labels.end.into(),
            _ => time(&turns[range.end - 1]),
        };
        writeln!(md, "\n> **{} {start} – {end}.**", labels.missing).unwrap();
    }
    if transcript_reference.is_some() {
        writeln!(md, "\n[{}](transcript.md)", labels.transcript).unwrap();
    }
    if turns.is_empty() {
        writeln!(md, "\n{}", labels.no_speech).unwrap();
        return md;
    }
    let links = |ids: &[String]| {
        ids.iter()
            .map(|id| {
                let turn = &turns[turn_index(id).unwrap()];
                if transcript_reference.is_some() {
                    format!(" [{}](transcript.md#{id})", time(turn))
                } else if turn.start.is_some() {
                    format!(" ({})", time(turn))
                } else {
                    String::new()
                }
            })
            .collect::<String>()
    };
    let speakers = speaker_names(job, turns, notes.language);
    let text = |s: &str, ids: &[String]| note_text(s, ids, turns, &speakers);
    let claim = |c: &Claim| format!("{}{}", text(&c.text, &c.evidence), links(&c.evidence));
    let action = |a: &Action| {
        let owner = match &a.owner_speaker_id {
            Some(id) => {
                let speaker = id.strip_prefix('s').and_then(|n| n.parse().ok());
                name(job, speaker, notes.language)
            }
            None => labels.unassigned.into(),
        };
        let due = match &a.due_phrase {
            Some(phrase) if contains_deadline(&a.task, phrase) => String::new(),
            Some(phrase) => format!(" ({})", clean(phrase)),
            None => format!(" ({})", labels.no_deadline),
        };
        format!(
            "**{owner}** — {}{due}{}",
            text(&a.task, &a.evidence),
            links(&a.evidence)
        )
    };
    let claims = |items: &[Claim]| items.iter().map(claim).collect::<Vec<_>>();
    for (heading, bullet, items) in [
        (labels.summary, "-", claims(&notes.executive_summary)),
        (labels.decisions, "-", claims(&notes.decisions_and_outcomes)),
        (
            labels.actions,
            "- [ ]",
            notes.actions.iter().map(action).collect(),
        ),
        (labels.questions, "-", claims(&notes.open_questions)),
    ] {
        writeln!(md, "\n## {heading}\n").unwrap();
        if items.is_empty() {
            writeln!(md, "{}", labels.none_recorded).unwrap();
        }
        for item in items {
            writeln!(md, "{bullet} {item}").unwrap();
        }
    }
    if !notes.changes.is_empty() {
        writeln!(md, "\n## {}\n", labels.changes).unwrap();
        for change in &notes.changes {
            let (old, new) = match change {
                Change::Claim(old, new) => (claim(old), claim(new)),
                Change::Action(old, new) => (action(old), action(new)),
            };
            writeln!(md, "- {old} → {new}").unwrap();
        }
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_text_names_participants_but_preserves_spoken_ids() {
        let job = Meeting {
            names: [(1, "A*B".into()), (2, "Absent".into())].into(),
            ..Meeting::default()
        };
        let turns: Vec<_> = [(0, "Test s30."), (1, "Test (s3)."), (3, "Ok.")]
            .into_iter()
            .enumerate()
            .map(|(i, (speaker, text))| Turn {
                id: format!("t{:03}", i + 1),
                speaker: Some(speaker),
                text: text.into(),
                start: None,
                overlap: false,
            })
            .collect();
        let claim = |text: &str, id: &str| Claim {
            text: text.into(),
            evidence: vec![id.into()],
        };
        let task = Action {
            task: "Test s3 (s1)".into(),
            evidence: vec!["t001".into(), "t002".into()],
            owner_speaker_id: Some("s0".into()),
            owner_quote: None,
            due_phrase: None,
        };
        for (language, me, third) in [
            (Language::De, "Ich", "Sprecher 3"),
            (Language::En, "Me", "Speaker 3"),
        ] {
            let notes = Notes {
                language,
                executive_summary: vec![claim("s0, s1 & s3.", "t001")],
                decisions_and_outcomes: vec![claim("S0 s2 xs0 s01 s0_x s0ü s0", "t003")],
                open_questions: vec![claim("s3?", "t002")],
                actions: vec![task.clone()],
                changes: vec![
                    Change::Claim(claim("s3", "t002"), claim("s3", "t001")),
                    Change::Action(
                        task.clone(),
                        Action {
                            evidence: vec!["t003".into()],
                            ..task.clone()
                        },
                    ),
                ],
                ..Notes::default()
            };
            let md = summary("demo", &job, &turns, &notes, None);
            assert!(md.contains(&format!("- {me}, A\\*B &amp; {third}.")));
            assert!(md.contains(&format!("- S0 s2 xs0 s01 s0\\_x s0ü {me}")));
            assert!(md.contains("- s3?"));
            assert!(md.contains(&format!("- [ ] **{me}** — Test s3 (A\\*B)")));
            assert!(md.contains(&format!("- s3 → {third}")));
            assert!(md.contains(&format!("→ **{me}** — Test {third} (A\\*B)")));
        }
    }

    #[test]
    fn changes_use_localized_task_details_and_cite_both_sides() {
        let job = Meeting {
            names: [(16, "A*B".into())].into(),
            ..Meeting::default()
        };
        let turns: Vec<_> = (1..=2)
            .map(|i| Turn {
                id: format!("t{i:03}"),
                start: Some(i as f64),
                speaker: None,
                overlap: false,
                text: "Ok".into(),
            })
            .collect();
        let claim = |text: &str, id: &str| Claim {
            text: text.into(),
            evidence: vec![id.into()],
        };
        let task = |owner: &str, due: Option<&str>, id: &str| Action {
            task: "Send [draft]".into(),
            owner_speaker_id: Some(owner.into()),
            owner_quote: None,
            due_phrase: due.map(String::from),
            evidence: vec![id.into()],
        };
        for (language, questions, heading, me, deadline) in [
            (
                Language::En,
                "Open questions",
                "Changed during the meeting",
                "Me",
                "No deadline set",
            ),
            (
                Language::De,
                "Offene Fragen",
                "Im Meeting geändert",
                "Ich",
                "Keine Frist",
            ),
        ] {
            let mut notes = Notes {
                language,
                ..Notes::default()
            };
            assert!(
                !summary("demo", &job, &turns, &notes, Some("transcript.md")).contains(heading)
            );
            notes.changes = vec![
                Change::Claim(claim("<A>", "t001"), claim("B & C", "t002")),
                Change::Action(
                    task("s16", Some("by *noon*"), "t001"),
                    task("s0", None, "t002"),
                ),
            ];
            for (linked, first, second) in [
                (
                    Some("transcript.md"),
                    "[00:00:01](transcript.md#t001)",
                    "[00:00:02](transcript.md#t002)",
                ),
                (None, "(00:00:01)", "(00:00:02)"),
            ] {
                let md = summary("demo", &job, &turns, &notes, linked);
                let (main, changes) = md.split_once(&format!("## {heading}\n\n")).unwrap();
                assert!(main.contains(&format!("## {questions}\n")));
                assert_eq!(
                    changes,
                    format!(
                        "- &lt;A&gt; {first} → B &amp; C {second}\n\
                     - **A\\*B** — Send \\[draft\\] (by \\*noon\\*) {first} → **{me}** — Send \\[draft\\] ({deadline}) {second}\n"
                    )
                );
            }
        }
    }

    #[test]
    fn microphone_name_is_localized_and_consistent_for_action_owners() {
        let mut job = Meeting {
            language: Language::De,
            ..Meeting::default()
        };
        let notes = Notes {
            language: Language::De,
            actions: vec![Action {
                task: "Bericht senden".into(),
                owner_speaker_id: Some("s0".into()),
                owner_quote: None,
                due_phrase: None,
                evidence: vec!["t001".into()],
            }],
            ..Notes::default()
        };
        let turns = [Turn {
            id: "t001".into(),
            start: Some(0.),
            speaker: Some(0),
            overlap: false,
            text: "Ich sende den Bericht.".into(),
        }];
        assert!(transcript("demo", &job, &turns).contains("· Ich**"));
        assert!(
            summary("demo", &job, &turns, &notes, Some("transcript.md")).contains("[ ] **Ich**")
        );
        let standalone = summary("demo", &job, &turns, &notes, None);
        assert!(standalone.contains("(00:00:00)"));
        assert!(!standalone.contains("transcript.md"));
        job.names.insert(0, "Max".into());
        assert!(transcript("demo", &job, &turns).contains("· Max**"));
        assert!(
            summary("demo", &job, &turns, &notes, Some("transcript.md")).contains("[ ] **Max**")
        );
    }

    #[test]
    fn front_matter_names_the_transcript_only_when_it_is_exported() {
        let job = Meeting::default();
        let turn = Turn {
            id: "t001".into(),
            start: Some(0.),
            speaker: Some(1),
            overlap: false,
            text: "Ok".into(),
        };
        for turns in [vec![], vec![turn]] {
            let md = summary(
                "demo",
                &job,
                &turns,
                &Notes::default(),
                Some("../a: \"b\" #1/transcript.md"),
            );
            assert!(
                md.starts_with("---\ntranscript: \"../a: \\\"b\\\" #1/transcript.md\"\n---\n\n# demo — Meeting notes\n")
            );
            let md = summary("demo", &job, &turns, &Notes::default(), None);
            assert!(md.starts_with("# demo — Meeting notes\n"));
        }
    }

    #[test]
    fn transcript_reference_resolves_from_the_summary() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("2026-01-02 10.30 Übergabe");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("transcript.md");
        std::fs::write(&file, "").unwrap();
        for path in [file.clone(), folder.join("./transcript.md")] {
            let reference = transcript_reference(&path);
            assert_eq!(reference, "../2026-01-02 10.30 Übergabe/transcript.md");
            assert_eq!(
                folder.join(reference).canonicalize().unwrap(),
                file.canonicalize().unwrap()
            );
        }
        assert_eq!(
            transcript_reference(Path::new("missing/transcript.md")),
            "transcript.md"
        );
    }

    #[test]
    fn escapes_transcript_and_names() {
        let job = Meeting {
            input: "demo.wav".into(),
            names: [(1, "**Lea**".into())].into(),
            ..Meeting::default()
        };
        let t = Turn {
            id: "t001".into(),
            start: Some(3602.1),
            speaker: Some(1),
            overlap: false,
            text: "<img> ![x](url)\n# hi".into(),
        };
        let md = transcript("demo", &job, &[t]);
        assert!(md.contains("01:00:02 · \\*\\*Lea"));
        assert!(!md.contains("<img>") && !md.contains("![x]") && !md.contains("\n# hi"));
    }

    #[test]
    fn leading_dates_and_dashes_do_not_become_lists() {
        for (text, expected) in [
            ("1. Mai passt.", "1\\. Mai passt."),
            ("2) Budget", "2\\) Budget"),
            ("- Ja.", "\\- Ja."),
            ("3.5 Prozent", "3.5 Prozent"),
            ("-5 Grad", "-5 Grad"),
            ("Am 1. Mai", "Am 1. Mai"),
        ] {
            assert_eq!(clean(text), expected);
        }
    }

    #[test]
    fn missing_ranges_precede_the_summary_in_the_notes_language() {
        let job = Meeting::default();
        let turns: Vec<_> = (0..4)
            .map(|i| Turn {
                id: format!("t{:03}", i + 1),
                start: (i < 3).then_some(i as f64 * 60.),
                speaker: None,
                overlap: false,
                text: "Ok".into(),
            })
            .collect();
        let mut notes = Notes {
            language: Language::De,
            missing: vec![1..2, 3..4],
            ..Notes::default()
        };
        let md = summary("demo", &job, &turns, &notes, Some("transcript.md"));
        let top = md.split_once("## Kurzfassung").unwrap().0;
        assert!(top.contains("Notizen fehlen für 00:01:00 – 00:02:00"));
        assert!(top.contains("Notizen fehlen für t004"));
        assert!(transcript("demo", &job, &turns).contains("Transcript"));
        notes.language = Language::En;
        let md = summary(
            "demo",
            &job,
            &turns[..2],
            &Notes {
                missing: std::iter::once(1..2).collect(),
                ..notes
            },
            None,
        );
        assert!(md.contains("Notes missing for 00:01:00 – end"));
    }
}
