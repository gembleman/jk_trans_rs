use jk_trans_text::hangul::{is_hangul_syllable, jong, last_syllable};
use super::*;
use jk_trans_lexicon::korean_predicate_pos::is_basic_adjective;

const ABSENCE: char = '없';
const ABSENCE_LEMMA_TAIL: &str = "없다";
const OTHER_VERB_TAILS: [char; 4] = ['어', '애', '앴', '앤'];
const BECOMING: [char; 2] = ['지', '졌'];
const COUNTABLE_HEADS: [&str; 2] = ["수", "일"];
const ADNOMINAL_FINALS: [u8; 2] = [jong::N, jong::L];
const THAT: &str = "그";
const AMONG: char = '중';
const AMONG_TAILS: [&str; 6] = ["", "에", "에서", "에서도", "에도", "의"];

fn is_modified(before: &str) -> bool {
    last_syllable(before.trim_end()).is_some_and(|last| ADNOMINAL_FINALS.contains(&last.jong))
}

fn is_absence(word: &str) -> bool {
    let mut tail = word.chars();
    if tail.next() != Some(ABSENCE) {
        return false;
    }
    match (tail.next(), tail.next()) {
        (Some('어'), Some(next)) => !BECOMING.contains(&next),
        (Some(next), _) => next == '어' || !OTHER_VERB_TAILS.contains(&next),
        (None, _) => false,
    }
}

fn is_among(word: &str) -> bool {
    let bare = word.trim_end_matches(|mark: char| !is_hangul_syllable(mark));
    bare.strip_prefix(AMONG).is_some_and(|tail| AMONG_TAILS.contains(&tail))
}

fn is_one_word(before: &str, head: &str, next: &str) -> bool {
    if head == THAT {
        return is_among(next);
    }
    !head.is_empty()
        && is_absence(next)
        && !COUNTABLE_HEADS.contains(&head)
        && !is_modified(before)
        && is_basic_adjective(&format!("{head}{ABSENCE_LEMMA_TAIL}"))
}

pub(super) fn close_word_gaps(text: &str, sink: &mut EditSink) -> Option<String> {
    let mut joined = String::new();
    let mut copied = 0;
    for (gap, _) in text.match_indices(' ') {
        let next = &text[gap + 1..];
        if !next.starts_with([ABSENCE, AMONG]) {
            continue;
        }
        let start = text[..gap]
            .rfind(|mark: char| !is_hangul_syllable(mark))
            .map_or(0, |at| at + text[at..].chars().next().map_or(0, char::len_utf8));
        let next = next.split(' ').next().unwrap_or_default();
        if is_one_word(&text[..start], &text[start..gap], next) {
            joined.push_str(&text[copied..gap]);
            sink.report(Producer::WordGap, gap, 1, "");
            copied = gap + 1;
        }
    }
    if copied == 0 {
        return None;
    }
    joined.push_str(&text[copied..]);
    Some(joined)
}
