use crate::control::is_runtime_value;
use crate::data_table::DataTable;
use crate::feature_dump::{
    FeatureSink, KeySet, ScopedSink, collect_ids, offset_column, original_char_spans,
    push_report_row,
};
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::rewrite::Rewrite;
use crate::table_schema::GENITIVE_WEIGHTS;
use crate::teiru_aspect::lexical_key;
use crate::token::{GenitiveMark, Token, pos};
use crate::transfer::normalize::NormalizedToken;
use crate::verb_sense::Sentence;
use jk_trans_text::kana_char::{is_kana_spelling, is_katakana_spelling};

const MODEL_NAME: &str = "genitive";
const REPORT_TAG: &str = "#genitive";
const MODIFIER_SCOPE: &str = "mod:";
const HEAD_SCOPE: &str = "head:";
const BEFORE_SENTENCE: &str = "^";
const AFTER_SENTENCE: &str = "$";
const LENGTH_LABELS: [&str; 5] = ["0", "1", "2", "3", "4"];
const KATAKANA_SCRIPT: &str = "katakana";
const HIRAGANA_SCRIPT: &str = "hiragana";
const OTHER_SCRIPT: &str = "other";

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&GENITIVE_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, MODEL_NAME)
}

pub static MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_model);

fn is_modifier(token: &Token) -> bool {
    token.is(pos::NOUN | pos::PRONOUN | pos::SUFFIX)
}

fn is_head(token: &Token) -> bool {
    token.is(pos::NOUN | pos::PRONOUN | pos::PREFIX)
}

fn is_site<'a>(token_at: impl Fn(usize) -> Option<&'a Token>, index: usize) -> bool {
    token_at(index).is_some_and(Token::is_no_case_particle)
        && index.checked_sub(1).and_then(&token_at).is_some_and(is_modifier)
        && token_at(index + 1).is_some_and(is_head)
}

pub(crate) fn sites(tokens: &[NormalizedToken]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|&index| is_site(|at| tokens.get(at).map(|item| &item.token), index))
        .collect()
}

fn length_label(token: &Token) -> &'static str {
    LENGTH_LABELS[token.surface.chars().count().min(LENGTH_LABELS.len() - 1)]
}

fn script_label(token: &Token) -> &'static str {
    let surface: &str = token.surface.as_ref();
    if is_katakana_spelling(surface) {
        KATAKANA_SCRIPT
    } else if is_kana_spelling(surface) {
        HIRAGANA_SCRIPT
    } else {
        OTHER_SCRIPT
    }
}

fn outer_word<'a>(token: Option<&'a Token>, edge: &'a str) -> (&'a str, &'a str) {
    token.map_or((edge, edge), |found| (lexical_key(found), &*found.pos))
}

fn insert_features(
    keys: &mut impl FeatureSink,
    sentence: &Sentence,
    view: &[&Token],
    index: usize,
) {
    let (modifier_at, head_at) = (index - 1, index + 1);
    let (modifier, head) = (view[modifier_at], view[head_at]);
    sentence.insert_features(&mut ScopedSink::new(keys, MODIFIER_SCOPE), modifier_at);
    sentence.insert_features(&mut ScopedSink::new(keys, HEAD_SCOPE), head_at);
    let (word, next_word) = (lexical_key(modifier), lexical_key(head));
    let (class, next_class) = (&*modifier.pos, &*head.pos);
    keys.insert("mod", &[word]);
    keys.insert("head", &[next_word]);
    keys.insert("pair", &[word, next_word]);
    keys.insert("mod_pos", &[class]);
    keys.insert("head_pos", &[next_class]);
    keys.insert("pos_pair", &[class, next_class]);
    let before = modifier_at.checked_sub(1).map(|at| view[at]);
    let (before_word, before_class) = outer_word(before, BEFORE_SENTENCE);
    keys.insert("before", &[before_word]);
    keys.insert("before_pos", &[before_class]);
    keys.insert("before_mod", &[before_word, word]);
    let (after_word, after_class) = outer_word(view.get(head_at + 1).copied(), AFTER_SENTENCE);
    keys.insert("after", &[after_word]);
    keys.insert("after_pos", &[after_class]);
    keys.insert("head_after", &[next_word, after_word]);
    let (further_word, _) = outer_word(view.get(head_at + 2).copied(), AFTER_SENTENCE);
    keys.insert("further", &[further_word]);
    keys.insert("after_further", &[after_word, further_word]);
    keys.insert("mod_len", &[length_label(modifier)]);
    keys.insert("head_len", &[length_label(head)]);
    keys.insert("mod_script", &[script_label(modifier)]);
    keys.insert("head_script", &[script_label(head)]);
}

pub(crate) fn score_sites(
    sentence: &Sentence,
    view: &[&Token],
    sites: &[usize],
) -> Vec<(usize, GenitiveMark)> {
    if sites.is_empty() {
        return Vec::new();
    }
    let model = MODEL.get();
    sites
        .iter()
        .map(|&index| {
            if is_runtime_value(&view[index - 1].surface) {
                return (index, GenitiveMark::Keep);
            }
            let ids = collect_ids(model.feature_index(), |ids| {
                insert_features(ids, sentence, view, index);
            });
            let keep = model.score_ids(ids).positive;
            (index, if keep { GenitiveMark::Keep } else { GenitiveMark::Drop })
        })
        .collect()
}

pub(crate) fn mark_sites(tokens: &mut [NormalizedToken], marks: Vec<(usize, GenitiveMark)>) {
    for (index, mark) in marks {
        tokens[index].token.mark.genitive = Some(mark);
    }
}

pub fn report_lines(
    line_number: usize,
    line: &str,
    normalized: &[NormalizedToken],
    rewrites: &[Rewrite],
) -> String {
    let found = sites(normalized);
    if found.is_empty() {
        return String::new();
    }
    let view: Vec<&Token> = normalized.iter().map(|item| &item.token).collect();
    let sentence = Sentence::new(&view);
    let spans = original_char_spans(line, rewrites, normalized);
    let mut report = String::new();
    for index in found {
        let mut keys = KeySet::default();
        insert_features(&mut keys, &sentence, &view, index);
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            index,
            [offset_column(spans[index].start), keys.into_keys().join(" ")],
        );
    }
    report
}
