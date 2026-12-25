//! Generates structured notes and checks them against the transcript.
mod merge;
mod prompt;
#[cfg(test)]
mod tests;
mod windows;

use crate::{
    Event, Language, Meeting, Recorder, SummaryModel,
    assets::SummaryAssets,
    process::ToolError,
    speech::{Turn, speaker_id},
    text::{contains_deadline, contains_words, is_question, word_count},
};
use anyhow::{Context, Result, ensure};
use prompt::{Pass, Request, prompt, prompt_file, prompt_json};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, fs, ops::Range, path::Path, process::Command};
use windows::windows;

/// Matches `maxItems` for the executive summary in `notes.schema.json`.
const MAX_SUMMARY_POINTS: usize = 4;
/// Escaped bytes of merged notes, counted as one token each. With up to 2,304
/// generated tokens, a context of 16,384 leaves 1,080 for the instructions.
const CONSOLIDATION_BUDGET: usize = 13_000;
/// Turns, and bytes of each, for language detection.
const SAMPLE_TURNS: usize = 20;
const SAMPLE_BYTES: usize = 200;

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Notes {
    /// Turns whose window produced no valid notes.
    #[serde(skip)]
    pub missing: Vec<Range<usize>>,
    /// Items that a later one replaced, as old and new versions.
    #[serde(skip)]
    pub changes: Vec<Change>,
    pub language: Language,
    pub executive_summary: Vec<Claim>,
    pub decisions_and_outcomes: Vec<Claim>,
    pub actions: Vec<Action>,
    pub open_questions: Vec<Claim>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Claim {
    pub text: String,
    pub evidence: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Action {
    pub task: String,
    pub owner_quote: Option<String>,
    pub owner_speaker_id: Option<String>,
    pub due_phrase: Option<String>,
    pub evidence: Vec<String>,
}

#[derive(Debug)]
pub(super) enum Change {
    Claim(Claim, Claim),
    Action(Action, Action),
}

impl Action {
    /// Find the owner through the turn that contains the quoted commitment. The
    /// model often names the person who asked instead.
    fn resolve_owner(&self, cited: &[&Turn], job: &Meeting, spoken: Language) -> Option<Owner> {
        let quote = self.owner_quote.as_deref()?;
        // These languages always state the subject. Elsewhere "i" can be another
        // word, and a single verb such as "Wyślę" can accept a task.
        let states_subject = matches!(spoken, Language::De | Language::En);
        if is_question(quote) || states_subject && word_count(quote) < 2 {
            return None;
        }
        let mut matches = cited.iter().filter(|t| contains_words(&t.text, quote));
        let turn = matches.next()?;
        if matches.next().is_some() || turn.overlap {
            return None;
        }
        let speaker = turn.speaker.map(speaker_id);
        let has = |words: [&str; 2]| words.iter().any(|word| contains_words(quote, word));
        if states_subject && has(["I", "ich"]) {
            return speaker.map(Owner::Certain);
        }
        let id = self.owner_speaker_id.clone()?;
        let named = job
            .names
            .iter()
            .any(|(&n, name)| speaker_id(n) == id && contains_words(quote, name));
        if states_subject {
            // "We'll send Lea the draft" names a recipient.
            return (named && !has(["we", "wir"])).then_some(Owner::Certain(id));
        }
        if speaker.as_ref() == Some(&id) {
            return Some(Owner::Speaker(id));
        }
        named.then_some(Owner::Named(id))
    }
}

/// A task owner, and how the quote supports them.
enum Owner {
    Certain(String),
    /// Speaks the quote, but may be talking about someone else.
    Speaker(String),
    /// Is named in the quote, but may only receive something.
    Named(String),
}

/// An owner who depends on the grammatical person of the quote.
struct Unconfirmed {
    action: usize,
    quote: String,
    is_speaker: bool,
}

/// The grammatical person who will do the task in a statement.
#[derive(Deserialize, Clone, Copy, PartialEq)]
enum Person {
    #[serde(rename = "first_person")]
    First,
    #[serde(rename = "second_person")]
    Second,
    #[serde(rename = "third_person")]
    Third,
    #[serde(rename = "unclear")]
    Unclear,
}

/// Position of a turn from its ID. `t001` is the first.
pub(super) fn turn_index(id: &str) -> Option<usize> {
    let n: usize = id.strip_prefix('t')?.parse().ok()?;
    n.checked_sub(1)
}

/// Display names of everyone who speaks, by speaker ID.
pub(super) fn speaker_names(
    job: &Meeting,
    turns: &[Turn],
    language: Language,
) -> BTreeMap<String, String> {
    turns
        .iter()
        .filter_map(|t| t.speaker)
        .map(|n| (speaker_id(n), job.speaker_name(n, language)))
        .collect()
}

impl Notes {
    /// Drop owners and deadlines that the cited turns do not support. Returns
    /// the owners that still need confirmation.
    fn ground_actions(
        &mut self,
        turns: &[Turn],
        job: &Meeting,
        spoken: Language,
    ) -> Vec<Unconfirmed> {
        let mut unconfirmed = vec![];
        for (i, action) in self.actions.iter_mut().enumerate() {
            let cited: Vec<_> = action
                .evidence
                .iter()
                .filter_map(|id| turns.iter().find(|t| t.id == *id))
                .collect();
            let owner = action.resolve_owner(&cited, job, spoken);
            let is_speaker = matches!(owner, Some(Owner::Speaker(_)));
            if is_speaker || matches!(owner, Some(Owner::Named(_))) {
                unconfirmed.push(Unconfirmed {
                    action: i,
                    quote: action.owner_quote.clone().unwrap_or_default(),
                    is_speaker,
                });
            }
            action.owner_speaker_id = owner.map(|owner| match owner {
                Owner::Certain(id) | Owner::Speaker(id) | Owner::Named(id) => id,
            });
            if action
                .due_phrase
                .as_ref()
                .is_some_and(|due| !cited.iter().any(|t| contains_deadline(&t.text, due)))
            {
                action.due_phrase = None;
            }
        }
        unconfirmed
    }

    fn validate(
        &self,
        turns: &[Turn],
        speakers: &BTreeMap<String, String>,
        language: Language,
    ) -> Result<()> {
        ensure!(self.language == language, "wrong summary language");
        ensure!(
            self.executive_summary.len() <= MAX_SUMMARY_POINTS,
            "executive summary is too long"
        );
        let check = |text: &str, ids: &[String]| {
            check_claim(text, ids, |id| turns.iter().any(|t| t.id == id))
        };
        for c in self
            .executive_summary
            .iter()
            .chain(&self.decisions_and_outcomes)
            .chain(&self.open_questions)
        {
            check(&c.text, &c.evidence)?;
        }
        for a in &self.actions {
            check(&a.task, &a.evidence)?;
            if let Some(owner) = &a.owner_speaker_id {
                // Others can name an owner who is silent in this window.
                ensure!(speakers.contains_key(owner), "unknown action owner");
            }
        }
        Ok(())
    }
}

fn check_claim(text: &str, ids: &[String], known: impl Fn(&str) -> bool) -> Result<()> {
    ensure!(
        !text.trim().is_empty() && !ids.is_empty(),
        "empty claim or citation"
    );
    ensure!(
        ids.iter().all(|id| known(id)),
        "citation references an unknown turn"
    );
    Ok(())
}

/// The notes follow the spoken language unless selected otherwise.
fn notes_language(job: &Meeting, spoken: Language) -> Language {
    match job.summary_language {
        Language::Auto => spoken,
        language => language,
    }
}

/// Up to `SAMPLE_TURNS` turns, taken in neighboring pairs across the meeting. A
/// fixed step could skip one side of a conversation.
fn sample(turns: &[Turn]) -> Vec<&Turn> {
    if turns.len() <= SAMPLE_TURNS {
        return turns.iter().collect();
    }
    let pairs = SAMPLE_TURNS / 2;
    (0..pairs)
        .flat_map(|pair| {
            let start = pair * (turns.len() - 1) / pairs;
            &turns[start..start + 2]
        })
        .collect()
}

/// `a` to `z`, then `aa`, `ab` and so on.
fn letter_key(index: usize) -> String {
    let letter = char::from(b'a' + (index % 26) as u8);
    match index / 26 {
        0 => letter.into(),
        n => format!("{}{letter}", letter_key(n - 1)),
    }
}

/// Limit citations in a claim or action schema to the given turn IDs.
fn restrict_evidence(definition: &mut Value, ids: impl Serialize) {
    definition["properties"]["evidence"]["items"] = json!({"type":"string","enum":ids});
}

/// Whether `/proc/meminfo` reports less than 28 GiB in total.
fn low_memory(meminfo: &str) -> bool {
    meminfo
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|value| value.trim().strip_suffix("kB"))
        .and_then(|kb| kb.trim().parse::<u64>().ok())
        .is_some_and(|kb| kb < 28 * 1024 * 1024)
}

/// Read the first JSON value. Errors omit the input, which can quote the meeting.
fn parse<T: DeserializeOwned>(output: &[u8]) -> Result<T> {
    let mut stream = serde_json::Deserializer::from_slice(output).into_iter::<T>();
    stream.next().context("no notes generated")?.map_err(|e| {
        let reason = match e.classify() {
            serde_json::error::Category::Data => "unexpected JSON fields or types",
            serde_json::error::Category::Eof => "incomplete JSON",
            _ => "invalid JSON",
        };
        anyhow::anyhow!("{reason} at line {}, column {}", e.line(), e.column())
    })
}

/// Model output after at most one retry.
enum Validation<T> {
    Valid(T),
    Invalid(anyhow::Error),
}

impl<F: Fn(Event)> Recorder<F> {
    pub(super) fn summarize(
        &self,
        assets: &SummaryAssets,
        work: &Path,
        job: &Meeting,
        turns: &[Turn],
    ) -> Result<Notes> {
        // Only Linux has this file, so other systems never warn.
        if !turns.is_empty()
            && self.settings.writer() == SummaryModel::Qwen4_35bA3b
            && fs::read_to_string("/proc/meminfo").is_ok_and(|info| low_memory(&info))
        {
            self.warn("Qwen4 35B-A3B needs about 24 GB of memory and may be very slow. Try --summary-model gemma4-e4b on this machine");
        }
        let schema = work.join("schema.json");
        let input = work.join("prompt.txt");
        let mut writer_gpu = assets.vulkan.as_ref();
        let mut reviewer_gpu = assets.vulkan.as_ref();
        self.summarize_with(job, turns, |request| {
            let (weights, gpu) = if request.pass == Pass::Corrections {
                (
                    assets.reviewer.as_ref().context("missing reviewer")?,
                    &mut reviewer_gpu,
                )
            } else {
                (&assets.writer, &mut writer_gpu)
            };
            fs::write(&schema, serde_json::to_vec(request.schema)?)?;
            fs::write(&input, prompt_file(prompt(&request)))?;
            let mut cmd = Command::new(&assets.llama);
            cmd.arg("-m")
                .arg(weights)
                .args([
                    "--offline",
                    "--no-conversation",
                    "--no-display-prompt",
                    "--no-warmup",
                    "--no-escape",
                    "--no-context-shift",
                    "--simple-io",
                    "--color",
                    "off",
                    "-c",
                    "16384",
                    "-n",
                    "2304",
                    "--temp",
                    if request.retry { "0.25" } else { "0" },
                    "--seed",
                    "42",
                ])
                .arg("--json-schema-file")
                .arg(&schema)
                .arg("--file")
                .arg(&input);
            if gpu.is_some() {
                // Offload as many layers as fit, leaving 512 MiB of VRAM free.
                cmd.args(["--fit-target", "512"]);
            }
            self.inference(cmd, gpu)
        })
    }

    /// Generate output and check it, retrying once if it is invalid. Errors are
    /// failed or cancelled processes.
    fn validated<T>(
        &self,
        mut generate: impl FnMut(bool) -> Result<Vec<u8>>,
        check: impl Fn(&[u8]) -> Result<T>,
    ) -> Result<Validation<T>> {
        let mut run = |retry| -> Result<_> {
            self.cancel.check()?;
            let output = generate(retry)?;
            self.cancel.check()?;
            Ok(output)
        };
        match check(&run(false)?) {
            Ok(value) => return Ok(Validation::Valid(value)),
            Err(e) => self.warn(format!("Retrying notes after validation error: {e}")),
        }
        Ok(match check(&run(true)?) {
            Ok(value) => Validation::Valid(value),
            Err(e) => Validation::Invalid(e),
        })
    }

    /// Ask the writer to label each statement in one call. Small models answer
    /// such a narrow question more reliably than as part of the extraction. They
    /// need a telling `key`, and letters that tie the answers to the statements.
    fn classify<T: DeserializeOwned>(
        &self,
        pass: Pass,
        key: &str,
        statements: &[&str],
        labels: &Value,
        generate: &mut impl FnMut(Request) -> Result<Vec<u8>>,
    ) -> Result<Validation<Vec<T>>> {
        let letters: Vec<_> = (0..statements.len()).map(letter_key).collect();
        let by_letter =
            |values: Vec<Value>| -> Map<_, _> { letters.iter().cloned().zip(values).collect() };
        let answer = json!({"type": "string", "enum": labels});
        let schema = json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                key: {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": by_letter(vec![answer; statements.len()]),
                    "required": letters,
                },
            },
            "required": [key],
        });
        let statements = statements.iter().map(|&text| text.into()).collect();
        let data = json!({"statements": by_letter(statements)});
        self.validated(
            |retry| {
                generate(Request {
                    model: self.settings.writer(),
                    pass,
                    schema: &schema,
                    data: &data,
                    retry,
                })
            },
            |out| {
                let mut output: BTreeMap<String, BTreeMap<String, T>> = parse(out)?;
                let mut answers = output.remove(key).context("missing answers")?;
                letters
                    .iter()
                    .map(|letter| answers.remove(letter))
                    .collect::<Option<_>>()
                    .context("expected one answer per statement")
            },
        )
    }

    /// Find the spoken language with the most text in a sample across the
    /// meeting, or `Auto` if that fails. Leaving the choice to the extraction can
    /// produce notes that claim one language and use another.
    fn detect_language(
        &self,
        turns: &[Turn],
        languages: &Value,
        generate: &mut impl FnMut(Request) -> Result<Vec<u8>>,
    ) -> Result<Language> {
        let sample: Vec<_> = sample(turns)
            .into_iter()
            .map(|turn| &turn.text[..turn.text.floor_char_boundary(SAMPLE_BYTES)])
            .collect();
        let answers =
            match self.classify(Pass::Language, "languages", &sample, languages, generate)? {
                Validation::Valid(answers) => answers,
                Validation::Invalid(e) => {
                    self.warn(format!("Could not detect the spoken language: {e}"));
                    return Ok(Language::Auto);
                }
            };
        let mut bytes = BTreeMap::new();
        for (language, text) in answers.into_iter().zip(sample) {
            if language != Language::Auto {
                *bytes.entry(language).or_insert(0) += text.len();
            }
        }
        let main = bytes.into_iter().max_by_key(|&(_, bytes)| bytes);
        Ok(main.map_or(Language::Auto, |(language, _)| language))
    }

    /// Drop speakers who are not talking about themselves, and named people if
    /// the speaker does the task instead.
    fn confirm_owners(
        &self,
        notes: &mut Notes,
        unconfirmed: &[Unconfirmed],
        generate: &mut impl FnMut(Request) -> Result<Vec<u8>>,
    ) -> Result<()> {
        if unconfirmed.is_empty() {
            return Ok(());
        }
        let quotes: Vec<_> = unconfirmed.iter().map(|u| u.quote.as_str()).collect();
        let labels = json!(["first_person", "second_person", "third_person", "unclear"]);
        let persons = match self.classify(Pass::Owners, "persons", &quotes, &labels, generate)? {
            Validation::Valid(persons) => persons
                .into_iter()
                .map(Some)
                .collect::<Vec<Option<Person>>>(),
            Validation::Invalid(e) => {
                self.warn(format!(
                    "Could not confirm task owners: {e}. Leaving them unassigned"
                ));
                vec![None; unconfirmed.len()]
            }
        };
        for (owner, person) in unconfirmed.iter().zip(persons) {
            let confirmed =
                person.is_some_and(|person| (person == Person::First) == owner.is_speaker);
            if !confirmed {
                notes.actions[owner.action].owner_speaker_id = None;
            }
        }
        Ok(())
    }

    /// Extract notes window by window, then consolidate them. `generate` runs
    /// the model.
    fn summarize_with(
        &self,
        job: &Meeting,
        turns: &[Turn],
        mut generate: impl FnMut(Request) -> Result<Vec<u8>>,
    ) -> Result<Notes> {
        if turns.is_empty() {
            return Ok(Notes {
                language: notes_language(job, job.language),
                ..Notes::default()
            });
        }
        let mut schema: Value = serde_json::from_str(include_str!("../notes.schema.json"))?;
        // The small writer tends to fill every available slot, repeating
        // tasks and overstating tentative remarks on very short calls.
        if turns.len() <= 8 {
            schema["properties"]["executive_summary"]["maxItems"] = json!(2);
        }
        let spoken = match job.language {
            Language::Auto => {
                let languages = &schema["properties"]["language"]["enum"];
                self.detect_language(turns, languages, &mut generate)?
            }
            language => language,
        };
        let language = match notes_language(job, spoken) {
            Language::Auto => {
                self.warn("Writing the notes in English");
                Language::En
            }
            language => language,
        };
        schema["properties"]["language"]["enum"] = json!([language]);
        let speakers = speaker_names(job, turns, language);
        let mut notes = Notes {
            language,
            ..Notes::default()
        };
        let batches = windows(turns);
        let count = batches.len();
        let writer = self.settings.writer();
        let reviewer = self.settings.reviewer();
        let total = if count > 1 {
            count + 1 + usize::from(reviewer.is_some())
        } else {
            count
        };
        for (i, batch) in batches.into_iter().enumerate() {
            self.cancel.check()?;
            self.emit(Event::Summarizing { part: i + 1, total });
            let range = batch.range();
            let visible = batch.visible(turns);
            let ids: Vec<_> = visible.iter().map(|t| &t.id).collect();
            for kind in ["claim", "action"] {
                restrict_evidence(&mut schema["$defs"][kind], &ids);
            }
            let data = json!({
                "requested_language": language,
                "speakers": speakers,
                "turns": batch.data(turns),
            });
            let window = self.validated(
                |retry| {
                    generate(Request {
                        model: writer,
                        pass: Pass::Extraction,
                        schema: &schema,
                        data: &data,
                        retry,
                    })
                },
                |out| {
                    let mut window: Notes = parse(out)?;
                    let unconfirmed = window.ground_actions(&visible, job, spoken);
                    window.validate(&visible, &speakers, language)?;
                    Ok((window, unconfirmed))
                },
            )?;
            match window {
                Validation::Valid((mut window, unconfirmed)) => {
                    self.confirm_owners(&mut window, &unconfirmed, &mut generate)?;
                    if count == 1 {
                        return Ok(window);
                    }
                    notes.merge(window);
                }
                Validation::Invalid(e) => {
                    self.warn(format!(
                        "Skipping notes window {} of {count} after two invalid outputs: {e}",
                        i + 1
                    ));
                    notes.missing.push(range);
                }
            }
        }
        ensure!(
            notes.missing.len() < count,
            "invalid notes output for every window"
        );
        self.consolidate(notes, total, reviewer.is_some(), |pass, items, retry| {
            let model = if pass == Pass::Corrections {
                reviewer.context("missing reviewer model")?
            } else {
                writer
            };
            generate(Request {
                model,
                pass,
                schema: &items.schema(&schema, pass),
                data: &items.data,
                retry,
            })
        })
    }

    /// Ask the reviewer for corrections. Its failure is not fatal.
    fn review(
        &self,
        items: &merge::Items,
        generate: impl FnMut(bool) -> Result<Vec<u8>>,
    ) -> Result<merge::Corrections> {
        let result = self.validated(generate, |out| items.review(out));
        self.cancel.check()?;
        let reason = match result {
            Ok(Validation::Valid(corrections)) => return Ok(corrections),
            Ok(Validation::Invalid(e)) => format!("validation failed twice: {e}"),
            Err(e) => match e.downcast_ref::<ToolError>() {
                // Its stderr could quote the meeting.
                Some(error) => format!("{} failed ({})", error.tool, error.status),
                None => e.to_string(),
            },
        };
        self.warn(format!(
            "Correction review failed: {reason}. Keeping all items"
        ));
        Ok(merge::Corrections::default())
    }

    /// Apply corrections and write the executive summary across all windows.
    fn consolidate(
        &self,
        mut notes: Notes,
        total: usize,
        review: bool,
        mut generate: impl FnMut(Pass, &merge::Items, bool) -> Result<Vec<u8>>,
    ) -> Result<Notes> {
        self.cancel.check()?;
        notes.order_items();
        let items = merge::Items::new(&notes);
        let oversized = prompt_json(&items.data).len() > CONSOLIDATION_BUDGET;
        if items.is_empty() || oversized {
            // Keep the points from the windows.
            self.emit(Event::Summarizing { part: total, total });
            if oversized {
                self.warn("Merged notes exceed the consolidation budget. Keeping all items and using window summaries");
            }
            notes.executive_summary = items.fallback(&notes);
            return Ok(notes);
        }
        let (pass, items) = if review {
            self.emit(Event::Summarizing {
                part: total - 1,
                total,
            });
            let corrections =
                self.review(&items, |retry| generate(Pass::Corrections, &items, retry))?;
            notes.apply_corrections(corrections);
            (Pass::Summary, merge::Items::new(&notes))
        } else {
            (Pass::Combined, items)
        };
        self.cancel.check()?;
        self.emit(Event::Summarizing { part: total, total });
        match self.validated(
            |retry| generate(pass, &items, retry),
            |out| items.validate(out, pass),
        )? {
            Validation::Valid(result) => {
                notes.apply_corrections(result.corrections);
                notes.executive_summary = result.executive_summary;
            }
            Validation::Invalid(e) => {
                let step = if review {
                    "Executive summary"
                } else {
                    "Notes consolidation"
                };
                self.warn(format!(
                    "{step} failed validation twice: {e}. Keeping all items and using window summaries"
                ));
                notes.executive_summary = items.fallback(&notes);
            }
        }
        Ok(notes)
    }
}
