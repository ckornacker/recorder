//! Splits a transcript into overlapping windows that fit the model context.
use super::{prompt::prompt_json, speaker_id};
use crate::speech::Turn;
use serde_json::{Value, json};
use std::ops::Range;

/// Tokens per window, counting one token per escaped byte.
const INPUT_BUDGET: usize = 10_000;
/// Budget for the field names and IDs around the text of one row.
const ROW_OVERHEAD: usize = 32;

/// A turn, or a piece of one that is too long for a single row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row<'a> {
    index: usize,
    text: &'a str,
    cost: usize,
}

#[derive(Default)]
pub(super) struct Window<'a> {
    rows: Vec<Row<'a>>,
    /// Number of leading rows repeated from the previous window.
    context: usize,
}

impl Window<'_> {
    /// Turns that first appear in this window.
    pub fn range(&self) -> Range<usize> {
        let new = &self.rows[self.context..];
        new[0].index..new[new.len() - 1].index + 1
    }

    /// Start the next window with the last two turns of this one.
    fn overlap(&self, available: usize) -> Self {
        let mut rows = vec![];
        for group in self.rows.chunk_by(|a, b| a.index == b.index).rev().take(2) {
            rows.extend(group.iter().rev().copied());
        }
        // If two long turns leave no room for new text, keep the end of each.
        // Rows are at most a third of the budget, so three always fit.
        if rows.iter().map(|r| r.cost).sum::<usize>() > available {
            rows.dedup_by_key(|r| r.index);
        }
        rows.reverse();
        Self {
            context: rows.len(),
            rows,
        }
    }

    /// The rows as model input.
    pub fn data(&self, turns: &[Turn]) -> Vec<Value> {
        self.rows
            .iter()
            .map(|row| {
                let turn = &turns[row.index];
                json!({
                    "id": turn.id,
                    "speaker_id": turn.speaker.map(speaker_id),
                    "text": row.text,
                    "overlap": turn.overlap,
                })
            })
            .collect()
    }

    /// The turns as seen by the model, without text outside the window.
    pub fn visible(&self, turns: &[Turn]) -> Vec<Turn> {
        self.rows
            .chunk_by(|a, b| a.index == b.index)
            .map(|rows| {
                let turn = &turns[rows[0].index];
                Turn {
                    id: turn.id.clone(),
                    text: rows.iter().map(|r| r.text).collect(),
                    ..*turn
                }
            })
            .collect()
    }
}

/// Split turns into rows of at most `limit` tokens, on character boundaries.
fn rows_for(turns: &[Turn], limit: usize) -> Vec<Row<'_>> {
    let mut rows = vec![];
    for (index, turn) in turns.iter().enumerate() {
        let mut text = turn.text.as_str();
        while !text.is_empty() {
            let mut at = text.floor_char_boundary(2048.min(text.len()));
            let cost = loop {
                let cost = prompt_json(&json!(&text[..at])).len() + ROW_OVERHEAD;
                if cost <= limit {
                    break cost;
                }
                at = text.floor_char_boundary(at / 2);
            };
            rows.push(Row {
                index,
                text: &text[..at],
                cost,
            });
            text = &text[at..];
        }
    }
    rows
}

pub(super) fn windows(turns: &[Turn]) -> Vec<Window<'_>> {
    let mut rows = rows_for(turns, usize::MAX);
    // Long rows only need splitting if the meeting takes several windows.
    if rows.iter().any(|r| r.cost > INPUT_BUDGET / 3)
        && rows.iter().map(|r| r.cost).sum::<usize>() > INPUT_BUDGET
    {
        rows = rows_for(turns, INPUT_BUDGET / 3);
    }
    let mut windows = vec![];
    let mut batch = Window::default();
    let mut size = 0;
    for row in rows {
        if size + row.cost > INPUT_BUDGET {
            let next = batch.overlap(INPUT_BUDGET - row.cost);
            windows.push(batch);
            batch = next;
            size = batch.rows.iter().map(|r| r.cost).sum();
        }
        size += row.cost;
        batch.rows.push(row);
    }
    if !batch.rows.is_empty() {
        windows.push(batch);
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::tests::{meeting, turn};

    #[test]
    fn short_turns_share_a_window_without_losing_speaker_or_evidence_ids() {
        let turns = (1..=200)
            .map(|i| Turn {
                id: format!("t{i:03}"),
                overlap: i % 2 == 0,
                ..turn()
            })
            .collect::<Vec<_>>();
        let batches = windows(&turns);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].rows.len(), turns.len());
        assert_eq!(
            batches[0].data(&turns)[199],
            json!({
                "id": "t200", "speaker_id": "s1", "overlap": true, "text": "Ja."
            })
        );
    }

    #[test]
    fn unicode_windows_preserve_all_text() {
        let mut t = turn();
        t.text = "Übergabe 🦆".repeat(3000);
        let escaped = [Turn {
            text: "<".repeat(1660),
            ..turn()
        }];
        let single = windows(&escaped);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].rows.len(), 1);
        let chunks = windows(std::slice::from_ref(&t));
        assert!(chunks.len() > 1);
        assert_eq!(
            chunks
                .iter()
                .flat_map(|w| &w.rows[w.context..])
                .map(|row| row.text)
                .collect::<String>(),
            t.text
        );
    }

    #[test]
    fn overlap_keeps_two_distinct_turns_and_always_advances() {
        let mut turns = meeting();
        let batches = windows(&turns);
        assert_eq!(batches.len(), 3);
        for pair in batches.windows(2) {
            let prev = &pair[0].rows;
            assert_eq!(pair[1].context, 2);
            assert_eq!(pair[1].rows[..2], prev[prev.len() - 2..]);
        }

        turns[1].text = "<\u{1}🦆".repeat(4000);
        let batches = windows(&turns);
        for batch in &batches {
            assert!(batch.rows.len() > batch.context);
            assert!(
                batch
                    .rows
                    .iter()
                    .map(|row| prompt_json(&json!(row.text)).len() + ROW_OVERHEAD)
                    .sum::<usize>()
                    <= INPUT_BUDGET
            );
        }
        assert_eq!(batches[1].rows[0].index, 0);
        assert_eq!(batches[1].rows[1].index, 1);
        let text: String = batches
            .iter()
            .flat_map(|w| &w.rows[w.context..])
            .filter(|row| row.index == 1)
            .map(|row| row.text)
            .collect();
        assert_eq!(text, turns[1].text);
        let visible = batches[0].visible(&turns);
        assert!(visible[1].text.len() < turns[1].text.len());
        assert_eq!(
            visible[1].text,
            batches[0].rows[1..]
                .iter()
                .map(|r| r.text)
                .collect::<String>()
        );
    }
}
