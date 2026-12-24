use crate::data_table::{self, DataTable, Row};
use crate::feature_dump::{
    Around, FeatureSink, KeySet, collect_ids, escaped, offset_column, original_char_offsets,
    push_report_row,
};
use crate::ja_form::JaForm;
use crate::linear_model::{BinaryModel, BinaryScore, LinearModels, binary_model};
use crate::rewrite::Rewrite;
use crate::table_schema::{HOU_PERSON_MARK, HOU_PERSON_WEIGHTS};
use crate::token::{HouSense, HouSource, PosClass, Token, pos};
use crate::transfer::normalize::NormalizedToken;

const KIND_COLUMN: usize = 0;
const TEXT_COLUMN: usize = 1;
const LINE_KIND: &str = "line";
const POLITE_KIND: &str = "polite";
const PREFIX_KIND: &str = "prefix";
const KIND_REASON: &str = "kind must be one of line, polite, prefix";
const CUE_REASON: &str = "text must be a sequence of lemma[/part-of-speech prefix] joined by single spaces";
const CUE_ELEMENT_SEPARATOR: char = ' ';
const CUE_POS_SEPARATOR: char = '/';

const PERSON_MODEL_NAME: &str = "hou_person";

const HOU_LEMMA: &str = "方";
const GENITIVE_LEMMA: &str = "の";
const REPEAT_MARK: &str = "々";

const CONTEXT_OFFSETS: [isize; 7] = [-3, -2, -1, 0, 1, 2, 3];
const LEFT_BAG_OFFSETS: [isize; 3] = [-3, -2, -1];
const RIGHT_BAG_OFFSETS: [isize; 3] = [1, 2, 3];
const FOLLOWING_PAIR_OFFSETS: [isize; 2] = [1, 2];
const POLITE_KEY: &str = "polite";
const PREFIX_KEY: &str = "prefix";
const LINE_KEY: &str = "line";
const SURFACE_KEY: &str = "s";
const LEMMA_KEY: &str = "l";
const POS_KEY: &str = "p";
const POS_HEAD_KEY: &str = "p1";
const NEIGHBOR_LEMMA_PAIR_KEY: &str = "c1l";
const NEIGHBOR_POS_PAIR_KEY: &str = "c1p";
const FOLLOWING_LEMMA_PAIR_KEY: &str = "c2l";
const GENITIVE_HOST_LEMMA_KEY: &str = "nol";
const GENITIVE_HOST_POS_KEY: &str = "nolp";
const RIGHT_BAG_KEY: &str = "rb";
const LEFT_BAG_KEY: &str = "lb";

const REPORT_TAG: &str = "#hou";

struct CueElement {
    lemma: &'static str,
    pos: Option<PosClass>,
}

impl CueElement {
    fn parse(text: &'static str) -> Option<Self> {
        let (lemma, pos) = match text.split_once(CUE_POS_SEPARATOR) {
            Some((lemma, pos)) => (lemma, Some(PosClass::of_prefix(pos)?)),
            None => (text, None),
        };
        (!lemma.is_empty()).then_some(Self { lemma, pos })
    }

    fn matches(&self, token: &Token) -> bool {
        token.lemma.as_str() == self.lemma && self.pos.is_none_or(|class| token.is(class))
    }
}

struct LemmaCue {
    text: &'static str,
    elements: Vec<CueElement>,
}

impl LemmaCue {
    fn parse(text: &'static str) -> Option<Self> {
        let elements = text
            .split(CUE_ELEMENT_SEPARATOR)
            .map(CueElement::parse)
            .collect::<Option<Vec<_>>>()?;
        Some(Self { text, elements })
    }

    fn matches_at(&self, tokens: &[&Token], start: usize) -> bool {
        tokens.get(start..start + self.elements.len()).is_some_and(|run| {
            run.iter().zip(&self.elements).all(|(token, element)| element.matches(token))
        })
    }
}

#[derive(Default)]
pub struct HouPersonMarks {
    line: Vec<LemmaCue>,
    polite: Vec<LemmaCue>,
    prefix: Vec<&'static str>,
}

fn load_cue(row: &Row<'static>) -> Result<LemmaCue, String> {
    LemmaCue::parse(row.cell(TEXT_COLUMN)).ok_or_else(|| row.cell_error(TEXT_COLUMN, CUE_REASON))
}

fn load_marks() -> Result<HouPersonMarks, String> {
    let mut marks = HouPersonMarks::default();
    for row in data_table::load_rows(&HOU_PERSON_MARK)? {
        match row.cell(KIND_COLUMN) {
            LINE_KIND => marks.line.push(load_cue(&row)?),
            POLITE_KIND => marks.polite.push(load_cue(&row)?),
            PREFIX_KIND => marks.prefix.push(row.cell(TEXT_COLUMN)),
            _ => return Err(row.cell_error(KIND_COLUMN, KIND_REASON)),
        }
    }
    Ok(marks)
}

pub static MARKS: DataTable<HouPersonMarks> = DataTable::new(load_marks);

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&HOU_PERSON_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_person_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, PERSON_MODEL_NAME)
}

pub static PERSON_MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_person_model);

pub fn score_keys(keys: &[String]) -> BinaryScore {
    PERSON_MODEL.get().score(keys.iter().map(String::as_str))
}

fn follows_compound_stem(before: &Token) -> bool {
    let continuative_predicate = (before.is(pos::VERB) || before.is(pos::ADJECTIVE))
        && before.form.function == JaForm::Continuative;
    continuative_predicate || before.is(pos::NOUN) || before.is(pos::SUFFIX) || before.is(pos::PRONOUN)
}

fn precedes_compound_member(after: &Token) -> bool {
    after.surface.as_ref() == REPEAT_MARK || after.is(pos::NOUN) || after.is(pos::SUFFIX)
}

fn is_hou_noun(token: &Token) -> bool {
    token.is(pos::NOUN) && token.lemma.as_ref() == HOU_LEMMA
}

pub fn is_standalone_hou_noun(tokens: &[&Token], index: usize) -> bool {
    let around = Around::new(tokens, index);
    is_hou_noun(tokens[index])
        && !around.at(-1).is_some_and(follows_compound_stem)
        && !around.at(1).is_some_and(precedes_compound_member)
}

pub fn standalone_hou_indices(tokens: &[&Token]) -> Vec<usize> {
    (0..tokens.len()).filter(|&index| is_standalone_hou_noun(tokens, index)).collect()
}

pub fn feature_keys(tokens: &[&Token], index: usize) -> Vec<String> {
    let mut keys = KeySet::default();
    insert_features(&mut keys, tokens, index);
    keys.into_keys()
}

fn score_features(tokens: &[&Token], index: usize) -> BinaryScore {
    let model = PERSON_MODEL.get();
    model.score_ids(collect_ids(model.feature_index(), |ids| insert_features(ids, tokens, index)))
}

fn is_within_sentence(around: &Around<'_>, offset: isize) -> bool {
    let direction = offset.signum();
    (1..offset.abs())
        .all(|distance| !around.at(direction * distance).is_some_and(Token::is_sentence_end_mark))
}

fn insert_features(keys: &mut impl FeatureSink, tokens: &[&Token], index: usize) {
    let around = Around::new(tokens, index);
    let marks = MARKS.get();
    let in_sentence = |offset: isize| is_within_sentence(&around, offset);
    for offset in CONTEXT_OFFSETS.into_iter().filter(|&offset| in_sentence(offset)) {
        keys.insert_offset(SURFACE_KEY, offset, true, &[around.surface(offset)]);
        keys.insert_offset(LEMMA_KEY, offset, true, &[around.lemma(offset)]);
        keys.insert_offset(POS_KEY, offset, true, &[around.pos_two_levels(offset)]);
        keys.insert_offset(POS_HEAD_KEY, offset, true, &[around.pos_first_level(offset)]);
    }
    keys.insert(NEIGHBOR_LEMMA_PAIR_KEY, &[around.lemma(-1), around.lemma(1)]);
    keys.insert(NEIGHBOR_POS_PAIR_KEY, &[around.pos_two_levels(-1), around.pos_two_levels(1)]);
    if FOLLOWING_PAIR_OFFSETS.into_iter().all(in_sentence) {
        let following = FOLLOWING_PAIR_OFFSETS.map(|offset| around.lemma(offset));
        keys.insert(FOLLOWING_LEMMA_PAIR_KEY, &following);
    }
    if around.lemma(-1) == GENITIVE_LEMMA {
        keys.insert(GENITIVE_HOST_LEMMA_KEY, &[around.lemma(-2)]);
        keys.insert(GENITIVE_HOST_POS_KEY, &[around.pos_two_levels(-2)]);
    }
    for offset in RIGHT_BAG_OFFSETS.into_iter().filter(|&offset| in_sentence(offset)) {
        keys.insert(RIGHT_BAG_KEY, &[around.lemma(offset)]);
    }
    for offset in LEFT_BAG_OFFSETS.into_iter().filter(|&offset| in_sentence(offset)) {
        keys.insert(LEFT_BAG_KEY, &[around.lemma(offset)]);
    }
    for start in 0..tokens.len() {
        for cue in marks.line.iter().filter(|cue| cue.matches_at(tokens, start)) {
            keys.insert(LINE_KEY, &[cue.text]);
        }
    }
    if (0..tokens.len()).any(|start| marks.polite.iter().any(|cue| cue.matches_at(tokens, start))) {
        keys.insert_flag(POLITE_KEY);
    }
    let before_surface = around.surface(-1);
    if marks.prefix.contains(&before_surface) {
        keys.insert_flag(PREFIX_KEY);
    }
}

fn after_adnominal(tokens: &[&Token], index: usize) -> bool {
    Around::new(tokens, index).at(-1).is_some_and(|before| before.is(pos::ADNOMINAL))
}

pub fn mark_person_hou(tokens: &mut [NormalizedToken]) {
    if !tokens.iter().any(|normalized| is_hou_noun(&normalized.token)) {
        return;
    }
    let persons: Vec<usize> = {
        let view: Vec<&Token> = tokens.iter().map(|normalized| &normalized.token).collect();
        standalone_hou_indices(&view)
            .into_iter()
            .filter(|&index| view[index].mark.hou() == HouSense::Unknown)
            .filter(|&index| !after_adnominal(&view, index))
            .filter(|&index| score_features(&view, index).positive)
            .collect()
    };
    for index in persons {
        tokens[index].token.mark.set_hou(HouSense::Person, HouSource::Classifier);
    }
}

pub fn report_lines(
    line_number: usize,
    line: &str,
    normalized: &[NormalizedToken],
    rewrites: &[Rewrite],
) -> String {
    let tokens: Vec<&Token> = normalized.iter().map(|item| &item.token).collect();
    let indices = standalone_hou_indices(&tokens);
    if indices.is_empty() {
        return String::new();
    }
    let offsets = original_char_offsets(line, rewrites, normalized);
    let mut report = String::new();
    for index in indices {
        let token = tokens[index];
        let keys = feature_keys(&tokens, index);
        let score = score_keys(&keys);
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            index,
            [
                offset_column(offsets[index]),
                escaped(token.surface.as_ref()),
                format!("{:?}", token.mark.hou()),
                score.logit.to_string(),
                u8::from(score.positive).to_string(),
                keys.join(" "),
            ],
        );
    }
    report
}
