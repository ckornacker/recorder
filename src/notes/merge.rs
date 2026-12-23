//! Combines window results, applies corrections and writes the overview.
use super::{
    Action, Change, Claim, MAX_SUMMARY_POINTS, Notes, check_claim, prompt::Pass, turn_index,
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn first_turn(evidence: &[String]) -> Option<usize> {
    evidence.iter().filter_map(|id| turn_index(id)).min()
}

fn last_turn(evidence: &[String]) -> Option<usize> {
    evidence.iter().filter_map(|id| turn_index(id)).max()
}

fn same_claim(a: &Claim, b: &Claim) -> bool {
    a.text.trim() == b.text.trim() && same_evidence(&a.evidence, &b.evidence)
}

fn same_evidence(a: &[String], b: &[String]) -> bool {
    a.len() == b.len() && a.iter().all(|id| b.contains(id)) && b.iter().all(|id| a.contains(id))
}

fn same_action(a: &Action, b: &Action) -> bool {
    a.task.trim() == b.task.trim()
        && a.owner_speaker_id == b.owner_speaker_id
        && a.due_phrase == b.due_phrase
        && same_evidence(&a.evidence, &b.evidence)
}

/// Add items, skipping repeats from the overlap between windows.
fn append<T>(items: &mut Vec<T>, incoming: Vec<T>, same: fn(&T, &T) -> bool) {
    for item in incoming {
        if !items.iter().any(|old| same(old, &item)) {
            items.push(item);
        }
    }
}

impl Notes {
    pub(super) fn merge(&mut self, window: Notes) {
        append(
            &mut self.executive_summary,
            window.executive_summary,
            same_claim,
        );
        append(
            &mut self.decisions_and_outcomes,
            window.decisions_and_outcomes,
            same_claim,
        );
        append(&mut self.actions, window.actions, same_action);
        append(&mut self.open_questions, window.open_questions, same_claim);
    }

    pub(super) fn order_items(&mut self) {
        self.decisions_and_outcomes
            .sort_by_key(|c| last_turn(&c.evidence));
        self.actions.sort_by_key(|a| last_turn(&a.evidence));
        self.open_questions.sort_by_key(|c| last_turn(&c.evidence));
    }

    /// Move replaced items from the main lists to `changes`.
    pub(super) fn apply_corrections(&mut self, corrections: Corrections) {
        fn keep<T>(items: &mut Vec<T>, prefix: char, removed: &BTreeSet<String>) {
            let mut n = 0;
            items.retain(|_| {
                n += 1;
                !removed.contains(&format!("{prefix}{n}"))
            });
        }
        self.changes.extend(corrections.changes);
        keep(&mut self.decisions_and_outcomes, 'd', &corrections.removed);
        keep(&mut self.actions, 'a', &corrections.removed);
        keep(&mut self.open_questions, 'q', &corrections.removed);
    }
}

#[derive(Default)]
pub(super) struct Corrections {
    changes: Vec<Change>,
    /// IDs from [`Items`], such as `d1`.
    removed: BTreeSet<String>,
}

enum Item<'a> {
    Claim(&'a Claim),
    Action(&'a Action),
}

impl Item<'_> {
    fn evidence(&self) -> &[String] {
        match self {
            Self::Claim(c) => &c.evidence,
            Self::Action(a) => &a.evidence,
        }
    }
}

/// Merged notes with IDs such as `d1` for the model to refer to.
pub(super) struct Items<'a> {
    /// The items as model input.
    pub data: Value,
    by_id: BTreeMap<String, Item<'a>>,
}

impl<'a> Items<'a> {
    pub fn new(notes: &'a Notes) -> Self {
        let mut data = json!({
            "requested_language": notes.language,
            "decisions_and_outcomes": {},
            "actions": {},
            "open_questions": {},
        });
        let mut by_id = BTreeMap::new();
        for (i, c) in notes.decisions_and_outcomes.iter().enumerate() {
            let id = format!("d{}", i + 1);
            data["decisions_and_outcomes"][&id] = json!(c);
            by_id.insert(id, Item::Claim(c));
        }
        for (i, a) in notes.actions.iter().enumerate() {
            let id = format!("a{}", i + 1);
            data["actions"][&id] = json!({
                "task": a.task,
                "owner_speaker_id": a.owner_speaker_id,
                "due_phrase": a.due_phrase,
                "evidence": a.evidence,
            });
            by_id.insert(id, Item::Action(a));
        }
        for (i, c) in notes.open_questions.iter().enumerate() {
            let id = format!("q{}", i + 1);
            data["open_questions"][&id] = json!(c);
            by_id.insert(id, Item::Claim(c));
        }
        Self { data, by_id }
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Build the output schema for a consolidation pass.
    pub fn schema(&self, notes_schema: &Value, pass: Pass) -> Value {
        let mut properties = json!({});
        if pass != Pass::Corrections {
            properties["executive_summary"] = self.summary_schema(notes_schema);
        }
        if pass != Pass::Summary {
            properties["corrections"] = self.corrections_schema();
        }
        let required: Vec<_> = properties.as_object().unwrap().keys().collect();
        json!({
            "type": "object",
            "additionalProperties": false,
            "properties": properties,
            "required": required,
        })
    }

    fn summary_schema(&self, notes_schema: &Value) -> Value {
        let ids: BTreeSet<_> = self.by_id.values().flat_map(Item::evidence).collect();
        let mut claim = notes_schema["$defs"]["claim"].clone();
        super::restrict_evidence(&mut claim, ids);
        json!({"type": "array", "maxItems": MAX_SUMMARY_POINTS, "items": claim})
    }

    fn corrections_schema(&self) -> Value {
        let ids: Vec<_> = self.by_id.keys().collect();
        let item = json!({"type": "string", "enum": ids});
        json!({
            "type": "array",
            "items": {
                "type": "object",
                "additionalProperties": false,
                "properties": {"remove": item, "replacement": item},
                "required": ["remove", "replacement"],
            },
        })
    }

    fn known(&self, id: &str) -> bool {
        self.by_id
            .values()
            .any(|item| item.evidence().iter().any(|s| s == id))
    }

    /// Accept a pair from the same section if all evidence for the new item
    /// comes after the old one.
    fn change(&self, old: &str, new: &str) -> Option<Change> {
        if old.chars().next() != new.chars().next() {
            return None;
        }
        let old = self.by_id.get(old)?;
        let new = self.by_id.get(new)?;
        if last_turn(old.evidence())? >= first_turn(new.evidence())? {
            return None;
        }
        match (old, new) {
            (Item::Claim(a), Item::Claim(b)) => Some(Change::Claim((*a).clone(), (*b).clone())),
            (Item::Action(a), Item::Action(b)) => Some(Change::Action((*a).clone(), (*b).clone())),
            _ => None,
        }
    }

    fn corrections(&self, pairs: &[Value]) -> Corrections {
        fn ids(pair: &Value) -> Option<(&str, &str)> {
            if pair.as_object()?.len() != 2 {
                return None;
            }
            Some((pair["remove"].as_str()?, pair["replacement"].as_str()?))
        }
        // Collect all pairs before removing anything, so that a chain of
        // changes keeps its intermediate items.
        let mut result = Corrections::default();
        let mut seen = BTreeSet::new();
        for (old, new) in pairs.iter().filter_map(ids) {
            if seen.insert((old, new))
                && let Some(change) = self.change(old, new)
            {
                result.changes.push(change);
                result.removed.insert(old.to_owned());
            }
        }
        result
    }

    pub fn review(&self, output: &[u8]) -> Result<Corrections> {
        let review: Review = super::parse(output)?;
        Ok(self.corrections(&review.corrections))
    }

    pub fn validate(&self, output: &[u8], pass: Pass) -> Result<Consolidation> {
        let result: Response = if pass == Pass::Summary {
            let summary: Summary = super::parse(output)?;
            Response {
                executive_summary: summary.executive_summary,
                corrections: vec![],
            }
        } else {
            super::parse(output)?
        };
        ensure!(
            result.executive_summary.len() <= MAX_SUMMARY_POINTS,
            "executive summary is too long"
        );
        for c in &result.executive_summary {
            check_claim(&c.text, &c.evidence, |id| self.known(id))?;
        }
        Ok(Consolidation {
            executive_summary: result.executive_summary,
            corrections: self.corrections(&result.corrections),
        })
    }

    /// Select summary points without a model, preferring those from the windows.
    pub fn fallback(&self, notes: &Notes) -> Vec<Claim> {
        let mut claims: Vec<_> = notes
            .executive_summary
            .iter()
            .filter(|c| self.is_empty() || c.evidence.iter().all(|id| self.known(id)))
            .cloned()
            .collect();
        if claims.is_empty() {
            claims.extend_from_slice(&notes.decisions_and_outcomes);
            claims.extend_from_slice(&notes.open_questions);
            claims.extend(notes.actions.iter().map(|a| Claim {
                text: a.task.clone(),
                evidence: a.evidence.clone(),
            }));
            claims.sort_by_key(|c| last_turn(&c.evidence));
        }
        if claims.len() <= MAX_SUMMARY_POINTS {
            return claims;
        }
        // Spread the available points over the meeting, including both ends.
        (0..MAX_SUMMARY_POINTS)
            .map(|i| claims[i * (claims.len() - 1) / (MAX_SUMMARY_POINTS - 1)].clone())
            .collect()
    }
}

pub(super) struct Consolidation {
    pub executive_summary: Vec<Claim>,
    pub corrections: Corrections,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    executive_summary: Vec<Claim>,
    corrections: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    corrections: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Summary {
    executive_summary: Vec<Claim>,
}
