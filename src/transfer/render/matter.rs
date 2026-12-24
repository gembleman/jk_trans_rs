use jk_trans_text::hangul;
use super::*;
use super::geot::{ends_with_formal_word, is_sentence_end_mark};

const JOINED_MATTER: &str = " 것이고,";
const JOINED_ENDING: &str = "이고";
const STATED_ENDING: &str = "으로";
const LIKENESS_ADNOMINAL: &str = "같은";

pub(super) fn joins_matter(tokens: &[Token]) -> bool {
    tokens.windows(2).any(|pair| pair[0].is_lemma(pos::NOUN, "物") && pair[1].is_da_aux())
}

pub(super) fn state_formal_matter(text: &str, polite: PoliteStyle, sink: &mut EditSink) -> Option<String> {
    let mut result = None::<String>;
    for (at, _) in text.match_indices(JOINED_MATTER) {
        let after = &text[at + JOINED_MATTER.len()..];
        let sentence = after.find(is_sentence_end_mark).map_or(after, |end| &after[..end]);
        if follows_adnominal(&text[..at])
            && ends_with_formal_word(sentence, polite)
            && !names_another_topic(sentence)
        {
            let ending = at + JOINED_MATTER.len() - JOINED_ENDING.len() - ",".len();
            result
                .get_or_insert_with(|| text.to_string())
                .replace_range(ending..ending + JOINED_ENDING.len(), STATED_ENDING);
            sink.report(Producer::Matter, ending, JOINED_ENDING.len(), STATED_ENDING);
        }
    }
    result
}

fn follows_adnominal(before: &str) -> bool {
    let word = before.split_whitespace().next_back().unwrap_or_default();
    let adnominal = hangul::last_syllable(word)
        .is_some_and(|last| matches!(last.jong, hangul::jong::N | hangul::jong::L));
    adnominal && word != LIKENESS_ADNOMINAL
}

fn names_another_topic(clause: &str) -> bool {
    clause.split_whitespace().next().is_some_and(|word| word.ends_with(['은', '는']))
}
