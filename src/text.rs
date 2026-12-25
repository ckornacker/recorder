//! Word matching that also works for scripts without spaces.

/// Han, kana and Hangul. Chinese and Japanese put no spaces between words, and
/// Korean attaches particles to names.
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{3005}'
        | '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{3ffff}')
}

struct Word {
    text: String,
    /// Follows the previous word without a space or punctuation.
    joined: bool,
}

/// Lowercase words without punctuation. Each CJK character counts as a word.
fn words(text: &str) -> Vec<Word> {
    let mut words = vec![];
    for run in text.split(|c: char| !c.is_alphanumeric()) {
        let mut rest = run;
        while let Some(first) = rest.chars().next() {
            let end = if is_cjk(first) {
                first.len_utf8()
            } else {
                rest.find(is_cjk).unwrap_or(rest.len())
            };
            words.push(Word {
                text: rest[..end].to_lowercase(),
                joined: rest.len() < run.len(),
            });
            rest = &rest[end..];
        }
    }
    words
}

pub(crate) fn word_count(text: &str) -> usize {
    words(text).len()
}

fn matches(words: &[Word], phrase: &[Word]) -> bool {
    words
        .iter()
        .map(|w| &w.text)
        .eq(phrase.iter().map(|w| &w.text))
}

/// Match whole words, ignoring case and punctuation.
pub(crate) fn contains_words(text: &str, phrase: &str) -> bool {
    let phrase = words(phrase);
    !phrase.is_empty()
        && words(text)
            .windows(phrase.len())
            .any(|w| matches(w, &phrase))
}

/// Like [`contains_words`], but reject a match that leaves out a part of the
/// date and so changes it.
pub(crate) fn contains_deadline(text: &str, deadline: &str) -> bool {
    let (text, deadline) = (words(text), words(deadline));
    !deadline.is_empty()
        && (0..text.len()).any(|start| {
            let (before, rest) = text.split_at(start);
            rest.len() >= deadline.len()
                && matches(&rest[..deadline.len()], &deadline)
                && !changes_date(before, &rest[0], &rest[deadline.len()..])
        })
}

/// Whether the words around a date shift it, as in "the Friday after next".
fn changes_date(before: &[Word], first: &Word, after: &[Word]) -> bool {
    const BEFORE: [&str; 7] = [
        "after",
        "nach",
        "not before",
        "nicht vor",
        "übernächste",
        "übernächsten",
        "übernächster",
    ];
    // "十一月" contains "一月", and "下下周" contains "下周".
    let continues = |last: &Word| {
        first.joined && (last.text == first.text || is_numeral(last) && is_numeral(first))
    };
    before.last().is_some_and(continues)
        || matches(&after[..after.len().min(2)], &words("after next"))
        || BEFORE.iter().any(|shift| {
            let shift = words(shift);
            before.len() >= shift.len() && matches(&before[before.len() - shift.len()..], &shift)
        })
}

/// Chinese, Japanese and Korean numerals.
fn is_numeral(word: &Word) -> bool {
    const NUMERALS: &str = "〇零一二三四五六七八九十百千两廿卅일이삼사오육칠팔구십백";
    NUMERALS.contains(&word.text)
}

/// Whether the text contains a question mark. Greek uses a semicolon.
pub(crate) fn is_question(text: &str) -> bool {
    text.contains(['?', '？', '؟', '\u{37e}'])
        || text.contains(';') && text.chars().any(|c| matches!(c, '\u{370}'..='\u{3ff}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_phrases_in_scripts_with_and_without_spaces() {
        for (text, phrase, found) in [
            ("Ja, ich sende es morgen.", "ICH SENDE", true),
            ("Ja, ich sende es morgen.", "ich send", false),
            ("好的，我明天中午之前发送邀请。", "明天中午之前", true),
            ("好的，我明天中午之前发送邀请。", "明天晚上", false),
            ("はい、金曜日までに送ります。", "金曜日までに", true),
            ("민수가 내일까지 보내겠습니다.", "민수", true),
            ("ΤΟΥΣ ΟΡΟΥΣ", "τους ορους", true),
            ("سأرسل الدعوات غدًا.", "الدعوات غدًا", true),
            ("text", "", false),
        ] {
            assert_eq!(contains_words(text, phrase), found, "{text} / {phrase}");
        }
    }

    #[test]
    fn deadlines_must_not_lose_a_part_that_changes_the_date() {
        for (text, deadline, found) in [
            ("十一月までに送ります。", "十一月までに", true),
            ("十一月までに送ります。", "一月までに", false),
            ("我会在下下周五之前发送。", "下下周五之前", true),
            ("我会在下下周五之前发送。", "下周五之前", false),
            ("我会在下周五之前发送。", "下周五之前", true),
            ("십일월까지 보내겠습니다.", "일월까지", false),
            ("다다음 주까지 보낼게요.", "다음 주까지", false),
            ("내일 오전까지 보낼게요.", "오전까지", true),
            ("I will send it by Friday.", "by Friday", true),
            ("I will send it the Friday after next.", "Friday", false),
            ("Not before Monday, I think.", "Monday", false),
            ("Ich schicke es übernächsten Freitag.", "Freitag", false),
            ("Das mache ich nach Montag.", "Montag", false),
            ("Das mache ich bis Montag.", "bis Montag", true),
            // One unchanged mention is enough.
            ("Not before Monday. Then Monday it is.", "Monday", true),
            ("text", "", false),
        ] {
            assert_eq!(
                contains_deadline(text, deadline),
                found,
                "{text} / {deadline}"
            );
        }
    }

    #[test]
    fn recognizes_question_marks_of_every_language() {
        for text in [
            "Really?",
            "可以吗？",
            "هل يمكنك؟",
            "Μπορείς;",
            "Μπορείς\u{37e}",
        ] {
            assert!(is_question(text), "{text}");
        }
        assert!(!is_question("Send it; then call."));
    }
}
