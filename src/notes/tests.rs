use super::*;
use crate::{Cancellation, Profile, Settings, ToolError};
use std::{
    cell::{Cell, RefCell},
    os::unix::process::ExitStatusExt,
    process::ExitStatus,
};

pub(super) fn turn() -> Turn {
    Turn {
        id: "t001".into(),
        speaker: Some(1),
        start: Some(0.),
        overlap: false,
        text: "Ja.".into(),
    }
}

#[test]
fn grounds_ownership_in_a_unique_acceptance_and_rejects_invented_dates() {
    let a = Turn {
        text: "Kannst du die Einladungen verschicken?".into(),
        ..turn()
    };
    let b = Turn {
        id: "t002".into(),
        speaker: Some(2),
        text: "Ja, ich werde die Einladungen morgen verschicken.".into(),
        ..turn()
    };
    let turns = [a, b];
    let mut notes = Notes {
        language: Language::De,
        actions: vec![Action {
            task: "Einladungen verschicken".into(),
            owner_quote: Some("Ich werde die Einladungen morgen verschicken".into()),
            owner_speaker_id: Some("s1".into()),
            due_phrase: Some("Friday".into()),
            evidence: vec!["t001".into(), "t002".into()],
        }],
        ..Notes::default()
    };
    let job = english();
    notes.ground_actions(&turns, &job, Language::De);
    assert_eq!(notes.actions[0].owner_speaker_id.as_deref(), Some("s2"));
    assert!(notes.actions[0].due_phrase.is_none());
    notes.actions[0].owner_quote = Some(turns[0].text.clone());
    notes.ground_actions(&turns, &job, Language::De);
    assert!(notes.actions[0].owner_speaker_id.is_none());
    notes.actions[0].owner_quote = Some("I will send the invitations".into());
    notes.ground_actions(&turns, &job, Language::De);
    assert!(notes.actions[0].owner_speaker_id.is_none());
}

#[test]
fn owners_need_a_pronoun_or_confirmation() {
    use Language::{Auto, De, El, En, It, Ja, Pl, Zh};
    let job = Meeting {
        names: [(2, "Lea".into())].into(),
        ..Meeting::default()
    };
    let accepts = "Sì, mando gli inviti entro domani.";
    for (language, text, owner, expected) in [
        (It, accepts, "s1", "speaker s1"),
        // The model contradicts the transcript.
        (It, accepts, "s2", "none"),
        // "i" is an article here, not a pronoun.
        (It, "Marco manda i documenti.", "s1", "speaker s1"),
        (It, "Lea manda i documenti.", "s2", "named s2"),
        (It, "Lea manda i documenti.", "s1", "speaker s1"),
        // Mentioning a recipient does not disqualify the speaker.
        (It, "Mando i documenti a Lea.", "s1", "speaker s1"),
        (It, "Mando i documenti a Lea.", "s2", "named s2"),
        (Pl, "Wyślę.", "s1", "speaker s1"),
        (Pl, "Wyślę?", "s1", "none"),
        (Auto, accepts, "s1", "speaker s1"),
        (Zh, "好的，我明天发送邀请。", "s1", "speaker s1"),
        (Zh, "你能发送邀请吗？", "s1", "none"),
        (Ja, "はい、送ります。", "s1", "speaker s1"),
        (El, "Μπορείς να στείλεις τις προσκλήσεις;", "s1", "none"),
        // German and English state the subject, so its absence is a warning.
        (En, "We will send the invitations.", "s1", "none"),
        (En, "Agreed.", "s1", "none"),
        (En, "Lea will send the draft.", "s2", "certain s2"),
        (En, "We'll send Lea the draft.", "s2", "none"),
        (De, "Wir schicken Lea die Unterlagen.", "s2", "none"),
        (
            De,
            "Dann schicke ich Lea die Unterlagen.",
            "s2",
            "certain s1",
        ),
    ] {
        let cited = Turn {
            text: text.into(),
            ..turn()
        };
        let action = Action {
            task: "Task".into(),
            owner_quote: Some(text.into()),
            owner_speaker_id: Some(owner.into()),
            due_phrase: None,
            evidence: vec!["t001".into()],
        };
        let resolved = match action.resolve_owner(&[&cited], &job, language) {
            None => "none".into(),
            Some(Owner::Certain(id)) => format!("certain {id}"),
            Some(Owner::Speaker(id)) => format!("speaker {id}"),
            Some(Owner::Named(id)) => format!("named {id}"),
        };
        assert_eq!(resolved, expected, "{text} ({owner})");
    }
}

#[test]
fn unconfirmed_owners_depend_on_who_the_quote_is_about() {
    let quotes = [
        "Mando gli inviti.",
        "Marco prepara tutto.",
        "Mando i documenti a Lea.",
        "Lea chiama il cliente.",
    ];
    let turns = [
        Turn {
            text: quotes.join(" "),
            ..turn()
        },
        Turn {
            id: "t002".into(),
            speaker: Some(2),
            ..turn()
        },
    ];
    let job = Meeting {
        language: Language::It,
        names: [(2, "Lea".into())].into(),
        ..Meeting::default()
    };
    let actions = [0, 1, 2, 3].map(|i| {
        let owner = if i < 2 { "s1" } else { "s2" };
        json!({"task":quotes[i],"owner_quote":quotes[i],"owner_speaker_id":owner,
            "due_phrase":null,"evidence":["t001"]})
    });
    // The keys tie the answers to the quotes in any order.
    let complete = json!({"persons": {"d": "third_person", "c": "first_person",
        "b": "third_person", "a": "first_person"}});
    let partial = json!({"persons": {"a": "first_person"}});
    let confirmed = [Some("s1"), None, None, Some("s2")];
    for (replies, owners, warnings) in [
        (vec![&complete], confirmed, &[][..]),
        (vec![&partial, &complete], confirmed, &["Retrying notes"]),
        (
            vec![&partial, &partial],
            [None; 4],
            &["Retrying notes", "Could not confirm task owners"],
        ),
    ] {
        let warned = RefCell::new(vec![]);
        let mut calls = 0;
        let notes = recorder(|event| {
            if let Event::Warning { message } = event {
                warned.borrow_mut().push(message);
            }
        })
        .summarize_with(&job, &turns, |request| {
            let out = match request.pass {
                Pass::Extraction => json!({"language":"it","executive_summary":[],
                    "decisions_and_outcomes":[],"actions":actions,"open_questions":[]}),
                Pass::Owners => {
                    assert_eq!(request.data["statements"]["c"], quotes[2]);
                    calls += 1;
                    replies[calls - 1].clone()
                }
                pass => panic!("unexpected {pass:?} pass"),
            };
            Ok(serde_json::to_vec(&out)?)
        })
        .unwrap();
        assert_eq!(calls, replies.len());
        let resolved = notes.actions.iter().map(|a| a.owner_speaker_id.as_deref());
        assert!(resolved.eq(owners));
        let warned = warned.take();
        assert_eq!(warned.len(), warnings.len(), "{warned:?}");
        for (message, start) in warned.iter().zip(warnings) {
            assert!(message.starts_with(start), "{message}");
        }
    }
}

#[test]
fn rejects_wrong_languages_and_nonexistent_evidence_or_speakers() {
    let mut item = Notes {
        language: Language::En,
        actions: vec![Action {
            task: "Test".into(),
            owner_quote: None,
            owner_speaker_id: Some("s1".into()),
            due_phrase: None,
            evidence: vec!["t001".into()],
        }],
        ..Notes::default()
    };
    let speakers = speaker_names(&english(), &[turn()], Language::En);
    let valid = |item: &Notes| item.validate(&[turn()], &speakers, Language::En).is_ok();
    assert!(valid(&item));
    item.language = Language::De;
    assert!(!valid(&item));
    item.language = Language::En;
    item.actions[0].owner_speaker_id = Some("s2".into());
    assert!(!valid(&item));
    item.actions[0].owner_speaker_id = None;
    item.actions[0].evidence = vec!["t000".into()];
    assert!(!valid(&item));
}
#[test]
fn memory_warning_uses_total_ram_below_28_gib() {
    assert!(low_memory("MemTotal:       29360127 kB\nMemFree: 42 kB\n"));
    assert!(!low_memory("MemTotal: 29360128 kB\nMemAvailable: 1 kB"));
    assert!(!low_memory("MemTotal: 67108864 kB"));
    assert!(!low_memory("MemFree: 123 kB"));
    assert!(!low_memory("MemTotal: unknown kB"));
}

pub(super) fn meeting() -> Vec<Turn> {
    (1..=16)
        .map(|i| Turn {
            id: format!("t{i:03}"),
            text: "x".repeat(1100),
            start: Some(i as f64 * 10.),
            ..turn()
        })
        .collect()
}

fn english() -> Meeting {
    Meeting {
        language: Language::En,
        ..Meeting::default()
    }
}

fn recorder(on_event: impl Fn(Event)) -> Recorder<impl Fn(Event)> {
    Recorder::new(Settings::new("cache"), Cancellation::default(), on_event)
}

fn window_notes(id: &str) -> Value {
    let claim = json!({"text":format!("Decision {id}"),"evidence":[id]});
    json!({"language":"en","executive_summary":[claim],"decisions_and_outcomes":[claim],
        "actions":[],"open_questions":[]})
}

#[test]
fn notes_language_follows_the_spoken_one_unless_selected() {
    use Language::{Auto, De, En};
    for (selected, spoken, expected) in [(Auto, De, De), (Auto, Auto, Auto), (En, De, En)] {
        let job = Meeting {
            summary_language: selected,
            ..Meeting::default()
        };
        assert_eq!(notes_language(&job, spoken), expected);
    }
}

#[test]
fn spoken_language_decides_owners_even_if_the_notes_use_another() {
    let turns = [Turn {
        text: "Ich schicke die Einladungen.".into(),
        ..turn()
    }];
    let job = Meeting {
        summary_language: Language::En,
        ..Meeting::default()
    };
    // Without a detected language, the pronoun is no proof of ownership.
    for (answers, expected) in [
        (json!({"languages":{"a":"de"}}), Some("s1")),
        (json!({"languages":{"a":"it"}}), None),
        (json!({}), None),
    ] {
        let notes = recorder(|_| {})
            .summarize_with(&job, &turns, |request| {
                let out = match request.pass {
                    Pass::Language => answers.clone(),
                    Pass::Extraction => {
                        assert_eq!(request.data["requested_language"], "en");
                        // The model names someone who did not speak here.
                        json!({"language":"en","executive_summary":[],
                            "decisions_and_outcomes":[],"open_questions":[],
                            "actions":[{"task":"Send invitations",
                                "owner_quote":"Ich schicke die Einladungen",
                                "owner_speaker_id":"s2","due_phrase":null,
                                "evidence":["t001"]}]})
                    }
                    pass => panic!("unexpected {pass:?} pass"),
                };
                Ok(serde_json::to_vec(&out)?)
            })
            .unwrap();
        assert_eq!(notes.language, Language::En);
        assert_eq!(notes.actions[0].owner_speaker_id.as_deref(), expected);
    }
}

/// Answer a language request from the statements it contains.
fn languages(request: &Request, language_of: impl Fn(&str) -> &'static str) -> Value {
    let statements = request.data["statements"].as_object().unwrap();
    let answers: Map<_, _> = statements
        .iter()
        .map(|(letter, text)| (letter.clone(), language_of(text.as_str().unwrap()).into()))
        .collect();
    json!({"languages": answers})
}

#[test]
fn automatic_language_is_the_one_with_the_most_text() {
    let mut turns = meeting();
    for turn in &mut turns[..9] {
        turn.text = "Hello everyone!".into();
    }
    let mut passes = vec![];
    let notes = recorder(|_| {})
        .summarize_with(&Meeting::default(), &turns, |request| {
            passes.push(request.pass);
            let out = match request.pass {
                Pass::Language => {
                    let sample = request.data["statements"].as_object().unwrap();
                    assert_eq!(sample.len(), 16);
                    assert_eq!(sample["p"].as_str().unwrap().len(), SAMPLE_BYTES);
                    let answers = &request.schema["properties"]["languages"]["properties"];
                    assert_eq!(answers["p"]["enum"].as_array().unwrap().len(), 14);
                    languages(&request, |text| {
                        if text.starts_with("Hello") {
                            "en"
                        } else {
                            "it"
                        }
                    })
                }
                Pass::Extraction => {
                    assert_eq!(request.data["requested_language"], "it");
                    assert_eq!(request.data["speakers"]["s1"], "Interlocutore 1");
                    let id = request.data["turns"][0]["id"].as_str().unwrap();
                    let mut out = window_notes(id);
                    out["language"] = json!("it");
                    out
                }
                Pass::Corrections => json!({"corrections":[]}),
                _ => json!({"executive_summary":[]}),
            };
            Ok(serde_json::to_vec(&out)?)
        })
        .unwrap();
    assert_eq!(notes.language, Language::It);
    assert_eq!(passes[..2], [Pass::Language, Pass::Extraction]);
    assert_eq!(passes.iter().filter(|&&p| p == Pass::Language).count(), 1);
}

#[test]
fn sampling_hears_both_sides_of_a_conversation() {
    let german = "Ich werde die Einladungen verschicken und den Termin bestätigen.";
    for (count, german_first) in [
        (21, true),
        (22, false),
        (40, true),
        (40, false),
        (101, false),
    ] {
        let turns: Vec<_> = (0..count)
            .map(|i| Turn {
                id: format!("t{:03}", i + 1),
                text: if (i % 2 == 0) == german_first {
                    german
                } else {
                    "Yes, thanks."
                }
                .into(),
                ..turn()
            })
            .collect();
        let notes = recorder(|_| {})
            .summarize_with(&Meeting::default(), &turns, |request| {
                let out = match request.pass {
                    Pass::Language => {
                        let sample = &request.data["statements"];
                        assert_eq!(sample.as_object().unwrap().len(), SAMPLE_TURNS);
                        languages(&request, |text| if text == german { "de" } else { "en" })
                    }
                    Pass::Extraction => json!({"language":"de","executive_summary":[],
                        "decisions_and_outcomes":[],"actions":[],"open_questions":[]}),
                    pass => panic!("unexpected {pass:?} pass"),
                };
                Ok(serde_json::to_vec(&out)?)
            })
            .unwrap();
        assert_eq!(notes.language, Language::De, "{count} turns");
    }
}

#[test]
fn undetected_language_only_changes_automatic_notes() {
    for (selected, expected, fallback) in [
        (Language::Auto, Language::En, true),
        (Language::Fr, Language::Fr, false),
    ] {
        let warnings = RefCell::new(vec![]);
        let job = Meeting {
            summary_language: selected,
            ..Meeting::default()
        };
        let notes = recorder(|event| {
            if let Event::Warning { message } = event {
                warnings.borrow_mut().push(message);
            }
        })
        .summarize_with(&job, &[turn()], |request| {
            let out = match request.pass {
                Pass::Language => json!({}),
                _ => {
                    let mut out = window_notes("t001");
                    out["language"] = request.data["requested_language"].clone();
                    out
                }
            };
            Ok(serde_json::to_vec(&out)?)
        })
        .unwrap();
        assert_eq!(notes.language, expected);
        let warnings = warnings.take().join("\n");
        assert!(warnings.contains("Could not detect the spoken language"));
        assert_eq!(warnings.contains("English"), fallback);
        assert!(!warnings.contains("Ja."));
    }
}

#[test]
fn statement_letters_stay_unique_beyond_the_alphabet() {
    let keys: Vec<_> = [0, 25, 26, 51, 52, 701, 702].map(letter_key).into();
    assert_eq!(keys, ["a", "z", "aa", "az", "ba", "zz", "aaa"]);
}

#[test]
fn one_window_has_one_pass_and_keeps_its_summary() {
    let mut calls = 0;
    let notes =
        recorder(|event| assert!(matches!(event, Event::Summarizing { part: 1, total: 1 })))
            .summarize_with(
                &Meeting {
                    language: Language::De,
                    ..Meeting::default()
                },
                &[turn()],
                |Request {
                     model,
                     pass,
                     schema,
                     data,
                     retry,
                 }| {
                    assert_eq!((model, pass), (SummaryModel::Gemma4E4b, Pass::Extraction));
                    calls += 1;
                    assert!(!retry);
                    assert_eq!(schema["properties"]["language"]["enum"], json!(["de"]));
                    assert_eq!(schema["properties"]["executive_summary"]["maxItems"], 2);
                    assert_eq!(data["requested_language"], "de");
                    assert_eq!(data["speakers"]["s1"], "Sprecher 1");
                    assert_eq!(data.as_object().unwrap().len(), 3);
                    let mut out = window_notes("t001");
                    out["language"] = json!("de");
                    out["decisions_and_outcomes"] = json!([]);
                    Ok(serde_json::to_vec(&out)?)
                },
            )
            .unwrap();
    assert_eq!(calls, 1);
    assert_eq!(notes.executive_summary.len(), 1);
}

#[test]
fn a_named_owner_can_be_silent_in_the_window_that_assigns_the_task() {
    for (speaker, label) in [(0, "Alex"), (2, "Daniel")] {
        let quote = format!("{label} will send the slides");
        let mut turns = meeting();
        turns[0].speaker = Some(speaker);
        turns[11].text = format!("{quote} tomorrow. {}", "x".repeat(1060));
        let job = Meeting {
            names: [(speaker, label.into())].into(),
            ..english()
        };
        let r = recorder(|e| assert!(!matches!(e, Event::Warning { .. }), "{e:?}"));
        let mut window = 0;
        let notes = r
            .summarize_with(&job, &turns, |Request { pass, data, .. }| {
                let out = match pass {
                    Pass::Extraction => {
                        window += 1;
                        let rows = data["turns"].as_array().unwrap();
                        let mut out = window_notes(rows.last().unwrap()["id"].as_str().unwrap());
                        if window == 2 {
                            let owner = speaker_id(speaker);
                            assert_eq!(data["speakers"][&owner], label);
                            assert!(rows.iter().all(|row| row["speaker_id"] != owner));
                            out["actions"] = json!([{"task":"Send the slides",
                                "owner_quote":quote,"owner_speaker_id":owner,
                                "due_phrase":"tomorrow","evidence":["t012"]}]);
                        }
                        out
                    }
                    Pass::Corrections => json!({"corrections":[]}),
                    _ => json!({"executive_summary":[]}),
                };
                Ok(serde_json::to_vec(&out)?)
            })
            .unwrap();
        assert_eq!(window, 3);
        assert!(notes.missing.is_empty());
        assert_eq!(notes.decisions_and_outcomes.len(), 3);
        assert_eq!(notes.actions[0].owner_speaker_id, Some(speaker_id(speaker)));
    }
}

#[test]
fn windows_without_items_keep_their_summary_points() {
    for (profile, selected) in [
        (Profile::Recommended, None),
        (Profile::HighAccuracy, None),
        (Profile::Lightweight, None),
        (Profile::Recommended, Some(SummaryModel::Gemma4E4b)),
    ] {
        let progress = Cell::new((0, 0));
        let mut r = recorder(|e| match e {
            Event::Summarizing { part, total } => progress.set((part, total)),
            e => panic!("{e:?}"),
        });
        r.settings.profile = profile;
        r.settings.summary_model = selected;
        let mut ids = vec![];
        let notes = r
            .summarize_with(&english(), &meeting(), |Request { pass, data, .. }| {
                assert_eq!(pass, Pass::Extraction);
                let id = data["turns"].as_array().unwrap().last().unwrap()["id"].clone();
                let mut out = window_notes(id.as_str().unwrap());
                out["decisions_and_outcomes"] = json!([]);
                ids.push(id);
                Ok(serde_json::to_vec(&out)?)
            })
            .unwrap();
        assert_eq!(ids.len(), 3);
        assert_eq!(
            json!(
                notes
                    .executive_summary
                    .iter()
                    .map(|c| &c.evidence[0])
                    .collect::<Vec<_>>()
            ),
            json!(ids)
        );
        let (part, total) = progress.get();
        assert_eq!(part, total);
    }
}

#[test]
fn schemas_cover_visible_turns_once() {
    let mut turns = meeting();
    turns[2].text = "x".repeat(4200);
    for profile in [
        Profile::Recommended,
        Profile::Lightweight,
        Profile::HighAccuracy,
    ] {
        let mut r = recorder(|_| {});
        r.settings.profile = profile;
        let mut windows = 0;
        let mut last_ids = vec![];
        r.summarize_with(
            &english(),
            &turns,
            |Request {
                 pass,
                 schema,
                 data,
                 retry,
                 ..
             }| {
                assert!(!retry);
                assert_eq!(pass, Pass::Extraction);
                let mut ids: Vec<_> = data["turns"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|row| row["id"].clone())
                    .collect();
                ids.dedup();
                if windows > 0 {
                    assert_eq!(ids[..2], last_ids[last_ids.len() - 2..]);
                }
                for kind in ["claim", "action"] {
                    assert_eq!(
                        schema["$defs"][kind]["properties"]["evidence"]["items"],
                        json!({"type":"string","enum":ids})
                    );
                }
                last_ids = ids;
                windows += 1;
                let out = json!({"language":"en","executive_summary":[],"decisions_and_outcomes":[],
                    "actions":[],"open_questions":[]});
                Ok(serde_json::to_vec(&out)?)
            },
        )
        .unwrap();
        assert!(windows > 1);
    }
}

#[test]
fn one_model_writes_and_corrects_in_a_combined_pass() {
    use SummaryModel::{Gemma4E4b, Qwen3_5_4b};
    for (profile, selected, writer) in [
        (Profile::Lightweight, None, Qwen3_5_4b),
        (Profile::Recommended, Some(Gemma4E4b), Gemma4E4b),
    ] {
        let mut r = recorder(|e| assert!(matches!(e, Event::Summarizing { total: 3, .. })));
        r.settings.profile = profile;
        r.settings.summary_model = selected;
        let mut passes = vec![];
        r.summarize_with(&english(), &meeting()[..10], |request| {
            assert_eq!(request.model, writer);
            assert!(!request.retry);
            passes.push(request.pass);
            let out = match request.pass {
                Pass::Extraction => window_notes(request.data["turns"][0]["id"].as_str().unwrap()),
                Pass::Combined => {
                    assert_eq!(
                        request.schema["required"],
                        json!(["executive_summary", "corrections"])
                    );
                    json!({"executive_summary":[],"corrections":[]})
                }
                pass => panic!("unexpected {pass:?} pass"),
            };
            Ok(serde_json::to_vec(&out)?)
        })
        .unwrap();
        assert_eq!(passes, [Pass::Extraction, Pass::Extraction, Pass::Combined]);
    }
}

#[test]
fn high_accuracy_uses_qwen4_for_separate_review_and_summary() {
    let mut r = recorder(|event| assert!(matches!(event, Event::Summarizing { total: 4, .. })));
    r.settings.profile = Profile::HighAccuracy;
    let mut passes = vec![];
    let notes = r
        .summarize_with(
            &english(),
            &meeting()[..10],
            |Request {
                 model,
                 pass,
                 data,
                 retry,
                 ..
             }| {
                assert!(!retry);
                assert_eq!(model, SummaryModel::Qwen4_35bA3b);
                passes.push(pass);
                let out = match pass {
                    Pass::Extraction => window_notes(data["turns"][0]["id"].as_str().unwrap()),
                    Pass::Corrections => {
                        json!({"corrections":[{"remove":"d1","replacement":"d2"}]})
                    }
                    Pass::Summary => {
                        assert!(!data.to_string().contains("t001"));
                        json!({"executive_summary":[{"text":"Latest","evidence":["t007"]}]})
                    }
                    _ => panic!("unexpected {pass:?} pass"),
                };
                Ok(serde_json::to_vec(&out)?)
            },
        )
        .unwrap();
    assert_eq!(
        passes,
        [
            Pass::Extraction,
            Pass::Extraction,
            Pass::Corrections,
            Pass::Summary
        ]
    );
    assert_eq!(notes.changes.len(), 1);
    assert_eq!(notes.executive_summary[0].text, "Latest");
}

#[test]
fn recommended_reviews_once_then_summarizes_only_remaining_evidence() {
    let progress = RefCell::new(vec![]);
    let r = recorder(|event| {
        if let Event::Summarizing { part, total } = event {
            progress.borrow_mut().push((part, total));
        }
    });
    let mut reviews = 0;
    let mut summaries = 0;
    let notes = r
        .summarize_with(&english(), &meeting()[..10], |request| {
            let input = prompt(&request);
            let Request {
                model,
                pass,
                schema,
                data,
                retry,
            } = request;
            let output = match pass {
                Pass::Extraction => {
                    assert_eq!(model, SummaryModel::Gemma4E4b);
                    window_notes(data["turns"][0]["id"].as_str().unwrap())
                }
                Pass::Corrections => {
                    reviews += 1;
                    assert_eq!(model, SummaryModel::Qwen3_5_9b);
                    assert_eq!(schema["required"], json!(["corrections"]));
                    assert_eq!(schema["properties"].as_object().unwrap().len(), 1);
                    let rules = prompt::instruction("## Corrections instruction");
                    assert!(input.starts_with(&format!("<|im_start|>system\n{rules}<|im_end|>")));
                    assert!(!input.contains("executive_summary"));
                    assert!(data.get("turns").is_none());
                    assert_eq!(data["decisions_and_outcomes"].as_object().unwrap().len(), 2);
                    json!({"corrections":[
                        {"remove":"d1","replacement":"d2"},
                        {"remove":"d2","replacement":"d1"}
                    ]})
                }
                Pass::Summary => {
                    summaries += 1;
                    assert_eq!(model, SummaryModel::Gemma4E4b);
                    assert_eq!(schema["required"], json!(["executive_summary"]));
                    assert_eq!(schema["properties"].as_object().unwrap().len(), 1);
                    assert!(input.starts_with("<|turn>system\nWrite the executive summary"));
                    assert!(!input.contains("corrections"));
                    assert!(!input.contains("t001"));
                    assert_eq!(data["decisions_and_outcomes"].as_object().unwrap().len(), 1);
                    let id = if retry { "t007" } else { "t001" };
                    json!({"executive_summary":[{"text":"Latest", "evidence":[id]}]})
                }
                _ => panic!("unexpected {pass:?} pass"),
            };
            Ok(serde_json::to_vec(&output)?)
        })
        .unwrap();
    assert_eq!((reviews, summaries), (1, 2));
    assert_eq!(notes.decisions_and_outcomes.len(), 1);
    assert_eq!(notes.decisions_and_outcomes[0].evidence, ["t007"]);
    assert_eq!(notes.executive_summary[0].text, "Latest");
    assert_eq!(progress.take(), [(1, 4), (2, 4), (3, 4), (4, 4)]);
}

#[test]
fn both_passes_keep_every_window_item_visible_through_correction_chains() {
    let job = english();
    let turns = meeting();
    for profile in [Profile::Recommended, Profile::Lightweight] {
        let mut r = recorder(|_| {});
        r.settings.profile = profile;
        let mut ids = ["t001", "t009", "t015"].into_iter();
        let notes = r
            .summarize_with(
                &job,
                &turns,
                |Request {
                     pass,
                     schema,
                     data,
                     retry,
                     ..
                 }| {
                    assert!(!retry);
                    let fields = &schema["properties"];
                    if matches!(pass, Pass::Combined | Pass::Summary) {
                        let evidence =
                            &fields["executive_summary"]["items"]["properties"]["evidence"];
                        let expected = if pass == Pass::Summary {
                            json!(["t009", "t015"])
                        } else {
                            json!(["t001", "t009", "t015"])
                        };
                        assert_eq!(evidence["items"], json!({"type":"string","enum":expected}));
                    }
                    let output = match pass {
                        Pass::Language | Pass::Owners => panic!("unexpected {pass:?} pass"),
                        Pass::Extraction => {
                            let id = ids.next().unwrap();
                            let mut out = window_notes(id);
                            out["actions"] = json!([{"task":format!("Task {id}"),"evidence":[id]}]);
                            out["open_questions"] =
                                json!([{"text":format!("Question {id}"),"evidence":[id]}]);
                            out
                        }
                        Pass::Corrections | Pass::Combined => {
                            let pair = &fields["corrections"]["items"]["properties"];
                            for key in ["remove", "replacement"] {
                                assert_eq!(
                                    pair[key]["enum"],
                                    json!(["a1", "a2", "a3", "d1", "d2", "d3", "q1", "q2", "q3"])
                                );
                            }
                            let mut out = json!({"corrections":[
                                {"remove":"d1","replacement":"d2"},
                                {"remove":"d2","replacement":"d3"},
                                {"remove":"a1","replacement":"a2"},
                                {"remove":"q1","replacement":"q3"},
                                {"remove":"a1","replacement":"a2"},
                                {"remove":"d3","replacement":"q3"}
                            ]});
                            if pass == Pass::Combined {
                                out["executive_summary"] = json!([]);
                            }
                            out
                        }
                        Pass::Summary => {
                            let input = data.to_string();
                            assert!(!input.contains("t001"));
                            assert!(!input.contains("Decision t009"));
                            assert!(input.contains("Decision t015"));
                            json!({"executive_summary":[]})
                        }
                    };
                    Ok(serde_json::to_vec(&output)?)
                },
            )
            .unwrap();
        let md = crate::markdown::summary("demo", &job, &turns, &notes, None);
        let (main, changes) = md.split_once("## Changed during the meeting\n\n").unwrap();
        assert_eq!(changes.lines().count(), 4);
        assert!(changes.contains("- Decision t001 (00:00:10) → Decision t009 (00:01:30)"));
        assert!(changes.contains("- Decision t009 (00:01:30) → Decision t015 (00:02:30)"));
        assert!(!main.contains("t001"));
        assert!(!main.contains("Decision t009"));
        assert!(main.contains("Decision t015"));
        for kind in ["Decision", "Task", "Question"] {
            for id in ["t001", "t009", "t015"] {
                assert!(md.contains(&format!("{kind} {id}")));
            }
        }
    }
}

#[test]
fn invalid_or_failed_review_keeps_all_items_and_runs_the_writer() {
    for process_error in [false, true] {
        let warnings = RefCell::new(vec![]);
        let r = recorder(|event| {
            if let Event::Warning { message } = event {
                warnings.borrow_mut().push(message);
            }
        });
        let mut reviews = 0;
        let notes = r.summarize_with(&english(), &meeting()[..10], |Request { pass, data, retry, .. }| {
            let out = match pass {
                Pass::Extraction => window_notes(data["turns"][0]["id"].as_str().unwrap()),
                Pass::Corrections => {
                    reviews += 1;
                    if process_error {
                        return Err(ToolError {
                            tool: "llama".into(),
                            status: ExitStatus::from_raw(1 << 8),
                            stderr: "private stderr".into(),
                        }
                        .into());
                    }
                    if retry {
                        return Ok(vec![]);
                    }
                    json!({"corrections":[{"remove":"d1","replacement":"d2"}],
                        "executive_summary":[]})
                }
                Pass::Summary => {
                    assert_eq!(data["decisions_and_outcomes"].as_object().unwrap().len(), 2);
                    json!({"executive_summary":[{"text":"Both","evidence":["t001","t007"]}]})
                }
                _ => panic!("unexpected {pass:?} pass"),
            };
            Ok(serde_json::to_vec(&out)?)
        }).unwrap();
        assert_eq!(notes.decisions_and_outcomes.len(), 2);
        assert_eq!(notes.executive_summary[0].text, "Both");
        let (attempts, reason) = if process_error {
            (1, "exit status: 1")
        } else {
            (2, "no notes generated")
        };
        assert_eq!(reviews, attempts);
        let warning = warnings.take().pop().unwrap();
        assert!(warning.contains("Correction review failed") && warning.contains(reason));
        assert!(!warning.contains("private stderr"));
    }
}

#[test]
fn cancellation_during_review_aborts_before_summary() {
    let r = recorder(|e| assert!(!matches!(e, Event::Warning { .. })));
    let result = r.summarize_with(
        &english(),
        &meeting()[..10],
        |Request { pass, data, .. }| match pass {
            Pass::Extraction => Ok(serde_json::to_vec(&window_notes(
                data["turns"][0]["id"].as_str().unwrap(),
            ))?),
            Pass::Corrections => {
                r.cancel.cancel();
                anyhow::bail!("interrupted process")
            }
            _ => panic!("continued after cancellation"),
        },
    );
    assert_eq!(result.unwrap_err().to_string(), "cancelled");
}

#[test]
fn independent_windows_keep_valid_neighbors_and_fall_back_after_bad_consolidation() {
    let events = RefCell::new(vec![]);
    let mut calls = 0;
    let mut turns = meeting();
    turns[0].text.push_str(" Ja, wir haben die");
    turns[15]
        .text
        .push_str(" We have the answer and I will send it tomorrow.");
    let [first, middle, last] =
        [0, 1, 2].map(|window| windows(&turns)[window].visible(&turns)[0].id.clone());
    let mut r = recorder(|e| events.borrow_mut().push(e));
    r.settings.profile = Profile::Lightweight;
    let notes = r
        .summarize_with(&english(), &turns, |request| {
            calls += 1;
            let data = request.data;
            assert_eq!(data["requested_language"], "en");
            if request.pass == Pass::Extraction {
                assert_eq!(
                    request.schema["properties"]["language"]["enum"],
                    json!(["en"])
                );
                assert_eq!(data["speakers"]["s1"], "Speaker 1");
                assert_eq!(data.as_object().unwrap().len(), 3);
            }
            let unexpected_field = json!({"I will send it tomorrow": true});
            let output = match (request.pass, data["turns"][0]["id"].as_str(), request.retry) {
                (Pass::Extraction, Some(id), false) if id == first => window_notes(id),
                (Pass::Extraction, Some(id), false) if id == middle => unexpected_field,
                // Valid in the transcript, outside this window.
                (Pass::Extraction, Some(id), true) if id == middle => window_notes(&first),
                (Pass::Extraction, Some(id), false) if id == last => {
                    let mut out = window_notes(id);
                    out["actions"] = json!([{"task":"Send it","owner_speaker_id":"s0",
                        "owner_quote":"I will send it", "due_phrase":"tomorrow",
                        "evidence":[id, "t016"]}]);
                    out
                }
                (Pass::Combined, None, false) => unexpected_field,
                (Pass::Combined, None, true) => {
                    assert_eq!(data["decisions_and_outcomes"].as_object().unwrap().len(), 2);
                    assert_eq!(data["actions"]["a1"]["due_phrase"], "tomorrow");
                    assert_eq!(data["actions"]["a1"]["owner_speaker_id"], "s1");
                    assert!(data["actions"]["a1"].get("owner_quote").is_none());
                    assert!(request.schema["properties"]["corrections"].is_object());
                    json!({"executive_summary":[{"text":"Unseen","evidence":["t002"]}],
                        "corrections":[{"remove":"d1","replacement":"d2"}]})
                }
                call => panic!("unexpected call {call:?}"),
            };
            Ok(serde_json::to_vec(&output)?)
        })
        .unwrap();
    assert_eq!(calls, 6);
    assert_eq!(notes.missing, [windows(&turns)[1].range()]);
    assert_eq!(notes.decisions_and_outcomes.len(), 2);
    assert_eq!(notes.actions.len(), 1);
    assert_eq!(
        notes.actions[0].owner_quote.as_deref(),
        Some("I will send it")
    );
    assert_eq!(notes.executive_summary.len(), 2);
    assert_eq!(notes.executive_summary[0].evidence, ["t001"]);
    let mut progress = vec![];
    let mut warnings = vec![];
    for event in events.take() {
        match event {
            Event::Summarizing { part, total } => progress.push((part, total)),
            Event::Warning { message } => warnings.push(message),
            _ => panic!("unexpected event"),
        }
    }
    assert_eq!(progress, [(1, 4), (2, 4), (3, 4), (4, 4)]);
    assert_eq!(warnings.len(), 4);
    assert!(warnings.iter().all(|w| !w.contains("I will send it")));
    assert!(warnings[0].contains("unexpected JSON fields or types"));
    assert!(warnings[1].contains("Skipping notes window 2 of 3"));
    assert!(warnings[1].contains("citation references an unknown turn"));
    assert!(warnings[2].contains("unexpected JSON fields or types"));
    assert!(warnings[3].contains("consolidation failed validation twice"));
    assert!(warnings[3].contains("citation references an unknown turn"));
}

#[test]
fn consolidation_accepts_13000_escaped_bytes_without_owner_quotes() {
    let mut notes: Notes = serde_json::from_value(window_notes("t001")).unwrap();
    notes.actions.push(Action {
        task: "Send <draft>".into(),
        owner_quote: Some("I will send it".into()),
        owner_speaker_id: Some("s1".into()),
        due_phrase: None,
        evidence: vec!["t001".into()],
    });
    let padding = 13_000 - prompt_json(&merge::Items::new(&notes).data).len();
    notes.decisions_and_outcomes[0]
        .text
        .push_str(&"x".repeat(padding));
    let mut notes = recorder(|e| assert!(matches!(e, Event::Summarizing { part: 3, total: 3 })))
        .consolidate(notes, 3, false, |_, items, retry| {
            let data = &items.data;
            assert!(!retry);
            assert_eq!(prompt_json(data).len(), 13_000);
            assert!(data["actions"]["a1"].get("owner_quote").is_none());
            Ok(br#"{"executive_summary":[],"corrections":[]}"#.to_vec())
        })
        .unwrap();
    assert!(notes.executive_summary.is_empty());
    assert_eq!(
        notes.actions[0].owner_quote.as_deref(),
        Some("I will send it")
    );
    notes.decisions_and_outcomes[0].text.push('x');
    recorder(|_| {})
        .consolidate(notes, 3, false, |_, _, _| {
            panic!("13,001 escaped bytes exceed the limit")
        })
        .unwrap();
}

#[test]
fn oversized_merged_input_keeps_all_items_without_an_oversized_call() {
    let mut calls = 0;
    let warned = Cell::new(false);
    let notes = recorder(|e| {
        if let Event::Warning { message } = e {
            warned.set(message.contains("budget"));
        }
    })
    .summarize_with(&english(), &meeting(), |Request { data, .. }| {
        calls += 1;
        let mut out = window_notes(data["turns"][0]["id"].as_str().unwrap());
        out["decisions_and_outcomes"][0]["text"] = json!("<".repeat(750));
        Ok(serde_json::to_vec(&out)?)
    })
    .unwrap();
    assert_eq!(calls, 3);
    assert!(warned.get());
    assert_eq!(notes.decisions_and_outcomes.len(), 3);
    assert_eq!(notes.executive_summary.len(), 3);
    assert!(notes.missing.is_empty());
}

#[test]
fn all_invalid_windows_fail_and_process_errors_and_cancellation_propagate() {
    let r = recorder(|_| {});
    let mut calls = 0;
    let result = r.summarize_with(&english(), &meeting(), |_| {
        calls += 1;
        Ok(vec![])
    });
    assert!(result.is_err());
    assert_eq!(calls, 6);
    let result = r.summarize_with(&english(), &meeting(), |Request { retry, .. }| {
        assert!(!retry);
        anyhow::bail!("process failed")
    });
    assert_eq!(result.unwrap_err().to_string(), "process failed");
    let result = r.summarize_with(&english(), &meeting(), |Request { retry, .. }| {
        assert!(!retry);
        r.cancel.cancel();
        Ok(vec![])
    });
    assert_eq!(result.unwrap_err().to_string(), "cancelled");
}

#[test]
fn overlap_deduplicates_by_content_and_only_later_same_kind_items_can_replace() {
    let mut calls = 0;
    let mut r = recorder(|_| {});
    r.settings.profile = Profile::Lightweight;
    let job = english();
    let notes = r
        .summarize_with(&job, &meeting()[..10], |Request { data, retry, .. }| {
            assert!(!retry);
            calls += 1;
            let out = if calls <= 2 {
                let mut out = window_notes("t007");
                out["actions"] = json!([
                    {"task":"Send agenda", "evidence":["t008"]},
                    {"task":"Book room", "evidence":["t008"]}
                ]);
                out["open_questions"] = json!([{"text":"Cost?", "evidence":["t007","t008"]}]);
                if calls == 1 {
                    out["decisions_and_outcomes"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"text":"First", "evidence":["t001"]}));
                } else {
                    out["decisions_and_outcomes"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"text":"Correction", "evidence":["t009"]}));
                    out["open_questions"][0]["evidence"] = json!(["t008", "t007"]);
                    out["open_questions"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"text":"Timing?", "evidence":["t010","t008"]}));
                }
                out
            } else {
                assert_eq!(data["decisions_and_outcomes"]["d1"]["text"], "First");
                assert_eq!(data["decisions_and_outcomes"]["d3"]["text"], "Correction");
                json!({"executive_summary":[{"text":"Final", "evidence":["t009"]}],
                "corrections":[
                  {"remove":"d2","replacement":"d3"},
                  {"remove":"d3","replacement":"d1"},
                  {"remove":"d1","replacement":"a2"},
                  {"remove":"a1","replacement":"a2"},
                  {"remove":"q1","replacement":"q2"},
                  {"remove":"q2","replacement":"q9"},
                  {"remove":"d0","replacement":"d3"},
                  {"remove":"a2"}, null
                ]})
            };
            Ok(serde_json::to_vec(&out)?)
        })
        .unwrap();
    assert_eq!(calls, 3);
    assert_eq!(notes.executive_summary[0].text, "Final");
    assert_eq!(notes.changes.len(), 1);
    assert_eq!(
        notes
            .decisions_and_outcomes
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>(),
        ["First", "Correction"]
    );
    assert_eq!(notes.actions.len(), 2);
    assert_eq!(notes.actions[0].task, "Send agenda");
    assert_eq!(notes.actions[1].task, "Book room");
    assert_eq!(notes.open_questions.len(), 2);
}

#[test]
fn fallback_samples_at_most_four_supported_claims_across_the_meeting() {
    let mut notes = Notes::default();
    for n in 1..=8 {
        let window = serde_json::from_value(window_notes(&format!("t{n:03}"))).unwrap();
        notes.merge(window);
    }
    let items = merge::Items::new(&notes);
    let invalid = json!({"executive_summary":notes.executive_summary, "corrections":[]});
    assert!(
        items
            .validate(&serde_json::to_vec(&invalid).unwrap(), Pass::Combined)
            .is_err()
    );
    let claims = items.fallback(&notes);
    assert_eq!(claims.len(), 4);
    assert_eq!(claims[0].evidence, ["t001"]);
    assert_eq!(claims[3].evidence, ["t008"]);
}

#[test]
fn examples_match_what_recorder_writes() {
    let transcript = include_str!("../../examples/transcript.md");
    let job = Meeting {
        names: [(1, "Lea".into())].into(),
        ..english()
    };
    let turns: Vec<_> = transcript
        .split("\n<a id=\"")
        .skip(1)
        .map(|block| {
            let (id, rest) = block.split_once('"').unwrap();
            let mut lines = rest.lines().skip(2);
            let heading = lines.next().unwrap().trim_matches(['*', ' ']);
            let (time, name) = heading.split_once(" · ").unwrap();
            Turn {
                id: id.into(),
                start: Some(time[6..].parse().unwrap()),
                speaker: (0..=2).find(|n| job.speaker_name(*n, Language::En) == name),
                overlap: false,
                text: lines.next().unwrap().into(),
            }
        })
        .collect();
    let mut notes: Notes = serde_json::from_str(include_str!("../../examples/notes.json")).unwrap();
    let actions = json!(notes.actions);
    notes.ground_actions(&turns, &job, Language::En);
    assert_eq!(json!(notes.actions), actions);
    notes
        .validate(
            &turns,
            &speaker_names(&job, &turns, Language::En),
            Language::En,
        )
        .unwrap();
    let title = "Invoice export pilot";
    assert_eq!(crate::markdown::transcript(title, &job, &turns), transcript);
    assert_eq!(
        crate::markdown::summary(
            title,
            &job,
            &turns,
            &notes,
            Some(&crate::markdown::transcript_reference(Path::new(
                "examples/transcript.md"
            )))
        ),
        include_str!("../../examples/summary.md")
    );
}
