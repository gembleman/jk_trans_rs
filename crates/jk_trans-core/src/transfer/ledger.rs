use crate::conjugate::{LexVia, Stem};
use crate::layer::{Layer, LayerOp};
use crate::sense_keys;
use crate::token::{ctype, pos};
use crate::ja_form::{CForm, JaForm};
use crate::fast_hash::{HashMap, HashSet};
use crate::hangul::{Syllable, jong};
use std::sync::LazyLock;

use super::boundary::MarkEvidence;
use super::grammar::nominal_chain::NominalTail;
use super::inflection::{Inflection, Polarity, Tense};
use super::ir::{Frame, ModalKind, Rel};
use super::line::Line;
use super::punct::{self, LateDrops, PUNCT_REASONS, PunctDrop, PunctReason};
use super::scope::{self, Op};
use super::{NodeTag, PlanNodeKind, PlanOrigin, korean_punctuation};
use crate::data_table;
use crate::table_schema::LEDGER_EXCLUDE;
use crate::transfer::context::punct::{QUESTION_MARKS, TEXT_QUESTION_MARKS};
use crate::token::Token;
use crate::semantic_class::{self, SemClass};

pub mod evaluate;

pub use self::evaluate::evaluate;

#[derive(Clone)]
pub enum Reason {
    Inflection(&'static str),
    Punct,
    NameSeparator,
    Suggestion,
    Phrase(&'static str),
    Idiom(&'static str),
    Lexical(String),
    AdnominalState(&'static str),
    BakedPast,
    Request,
    Reminder,
    Concessive,
    TrailingQuestionMark,
    Necessity,
    Demand,
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reason::Inflection(rule) => write!(f, "infl:{rule}"),
            Reason::Punct => f.write_str("punct"),
            Reason::NameSeparator => f.write_str("absorbed:name_separator"),
            Reason::Suggestion => f.write_str("absorbed:suggestion"),
            Reason::Phrase(rule) => write!(f, "absorbed:phrase({rule})"),
            Reason::Idiom(name) => write!(f, "absorbed:idiom({name})"),
            Reason::Lexical(form) => write!(f, "absorbed:lexical({form})"),
            Reason::AdnominalState(rule) => write!(f, "absorbed:adnominal_state({rule})"),
            Reason::BakedPast => f.write_str("absorbed:baked_past"),
            Reason::Request => f.write_str("absorbed:request"),
            Reason::Reminder => f.write_str("absorbed:reminder"),
            Reason::Concessive => f.write_str("absorbed:concessive"),
            Reason::TrailingQuestionMark => f.write_str("absorbed:trailing_question_mark"),
            Reason::Necessity => f.write_str("absorbed:necessity"),
            Reason::Demand => f.write_str("absorbed:demand"),
        }
    }
}

pub const LEDGER_KINDS: [&str; 5] = ["부호", "부정", "과거", "의문", "금지"];
const KIND_COUNT: usize = LEDGER_KINDS.len();
const KIND_PUNCT: usize = 0;
const KIND_NEGATION: usize = 1;
const KIND_PAST: usize = 2;
const KIND_QUESTION: usize = 3;
const KIND_PROHIBIT: usize = 4;

const A_ROW_KANA: &str = "あかがさざただなばぱまやらわ";
const NON_A_ROW_KANA: &str = "うくぐすずつづぬふぶぷむゆるおこごそぞとどのほぼぽもよろを";
const NON_PAST_SSANG_SIOT_SYLLABLES: [char; 3] = ['겠', '있', '밌'];
const FOLDED_PAST_PIECES: [&str; 13] = [
    "적이 없",
    "적 없",
    "적도 없",
    "적은 없",
    "적이 있",
    "적 있",
    "적도 있",
    "적은 있",
    "것 같",
    "것처럼",
    "다행",
    "알겠",
    "던가",
];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LedgerSummary {
    pub reflected: [usize; KIND_COUNT],
    pub total: [usize; KIND_COUNT],
    pub raw: [usize; KIND_COUNT],
    pub excluded: [usize; KIND_COUNT],
    pub deleted: [usize; PUNCT_REASONS.len()],
}

impl LedgerSummary {
    pub fn missed(&self, kind: usize) -> usize {
        self.total[kind].saturating_sub(self.reflected[kind] + self.raw[kind])
    }

    pub fn add(&mut self, other: &LedgerSummary) {
        for kind in 0..KIND_COUNT {
            self.reflected[kind] += other.reflected[kind];
            self.total[kind] += other.total[kind];
            self.raw[kind] += other.raw[kind];
            self.excluded[kind] += other.excluded[kind];
        }
        for (mine, theirs) in self.deleted.iter_mut().zip(&other.deleted) {
            *mine += theirs;
        }
    }

    pub fn render(&self) -> String {
        let mut text = String::new();
        for (kind, label) in LEDGER_KINDS.iter().enumerate() {
            if kind > 0 {
                text.push(' ');
            }
            text.push_str(&format!("{label} {}/{}", self.reflected[kind], self.total[kind]));
            if self.raw[kind] > 0 {
                text.push_str(&format!(" raw {}", self.raw[kind]));
            }
            let deleted: usize = self.deleted.iter().sum();
            if kind == KIND_PUNCT && deleted > 0 {
                let reasons: Vec<(&str, usize)> = PUNCT_REASONS
                    .iter()
                    .zip(&self.deleted)
                    .filter(|&(_, &count)| count > 0)
                    .map(|(reason, &count)| (*reason, count))
                    .collect();
                let detail = match reasons.as_slice() {
                    [(reason, _)] => (*reason).to_owned(),
                    many => {
                        many.iter().map(|(reason, count)| format!("{reason} {count}")).collect::<Vec<_>>().join(",")
                    }
                };
                text.push_str(&format!(" deleted {deleted}({detail})"));
            }
        }
        text
    }
}

fn token_drop_reason(token: &Token) -> Option<usize> {
    PunctReason::from_drop_name(MarkEvidence::of(token).drop()?.reason).map(PunctReason::index)
}

pub struct NodeInflection {
    negative: bool,
    past: bool,
    adnominal: bool,
    asks: bool,
    prohibits: bool,
    reminds: bool,
    concessive: bool,
    necessity: bool,
    rule_id: &'static str,
    phrase_rule: Option<&'static str>,
    absorbs_negation: Option<Reason>,
    closes_question: Option<Reason>,
}

pub struct LedgerNode {
    start: usize,
    end: usize,
    rule_id: &'static str,
    tag: NodeTag,
    absorbs_separator: bool,
    output: String,
    inflection: Option<NodeInflection>,
    phrase_ops: Option<Vec<Op>>,
}

fn merged_phrase_rule(stem: &Stem) -> Option<&'static str> {
    let source = stem.source.as_ref()?;
    matches!(source.via, LexVia::CompoundPhrase { .. }).then_some("lex.compound")
}

pub fn node_inflection(kind: &PlanNodeKind) -> Option<NodeInflection> {
    let mut phrase_rule = None;
    let mut stem = None;
    let inflection = match kind {
        PlanNodeKind::Predicate(chain) => {
            stem = Some(&chain.stem);
            &chain.inflection
        }
        PlanNodeKind::Nominal(chain) => {
            phrase_rule = chain
                .words
                .iter()
                .map(|word| word.rule_id)
                .find(|rule| rule.starts_with("lex.") && !matches!(*rule, "lex.word" | "lex.unknown"));
            match &chain.tail {
                NominalTail::Copula(inflection) => inflection,
                NominalTail::Predicate(tail_stem, inflection) => {
                    stem = Some(tail_stem);
                    phrase_rule = phrase_rule.or_else(|| merged_phrase_rule(tail_stem));
                    inflection
                }
                NominalTail::None => {
                    let shape_ops = scope::compound_shape_ops(kind).unwrap_or_default();
                    let past = shape_ops.contains(&Op::Past);
                    let negative = shape_ops.contains(&Op::Neg);
                    return (past || negative || phrase_rule.is_some()).then_some(NodeInflection {
                        negative,
                        past,
                        adnominal: false,
                        asks: false,
                        prohibits: false,
                        reminds: false,
                        concessive: false,
                        necessity: false,
                        rule_id: chain.rule_id,
                        phrase_rule,
                        absorbs_negation: None,
                        closes_question: None,
                    });
                }
            }
        }
        _ => return None,
    };
    let negated_stem = stem.is_some_and(stem_records_negation);
    Some(NodeInflection {
        negative: inflection.polarity == Polarity::Negative || negated_stem,
        past: inflection.tense == Tense::Past || inflection.past_folded_into_adnominal,
        adnominal: inflection.is_plain_adnominal(),
        asks: inflection.has_question() || absorbed_into_suggestion(inflection),
        prohibits: inflection.prohibitive(),
        reminds: has_frame(inflection, |frame| matches!(frame, Frame::Modal(ModalKind::Reminder))),
        concessive: has_frame(inflection, |frame| matches!(frame, Frame::Relation(Rel::Even))),
        necessity: stem.is_some_and(Stem::has_necessity_layer),
        rule_id: inflection.rule_id,
        phrase_rule,
        absorbs_negation: inflection
            .is_volitional_proposal()
            .then_some(Reason::Suggestion)
            .or_else(|| inflection.is_ji_particle().then_some(Reason::Idiom("ji_particle_also"))),
        closes_question: inflection.closes_question().then_some(Reason::Demand),
    })
}

pub fn record_node(
    nodes: &mut Vec<LedgerNode>,
    origin: &PlanOrigin,
    (rule_id, tag): (&'static str, NodeTag),
    absorbs_separator: bool,
    output: &str,
    inflection: Option<NodeInflection>,
    phrase_ops: Option<Vec<Op>>,
) {
    let PlanOrigin::Tokens(span) = origin else {
        return;
    };
    if span.is_empty() {
        return;
    }
    nodes.push(LedgerNode {
        start: span.start,
        end: span.end,
        rule_id,
        tag,
        absorbs_separator,
        output: output.to_owned(),
        inflection,
        phrase_ops,
    });
}

#[derive(Clone, Copy)]
pub struct LedgerLine<'a> {
    tokens: &'a [Token],
}

impl<'a> LedgerLine<'a> {
    pub fn of(line: Line<'a>) -> Self {
        Self { tokens: line.tokens() }
    }

    fn is_gap(&self, index: usize) -> bool {
        self.tokens[index].is(pos::SUPPLEMENTARY_SYMBOL)
    }
}

pub const NEGATION_CONTEXT_PIECES: usize = 2;

pub fn merged_negation(pieces: &[Token], merged: std::ops::Range<usize>) -> bool {
    merged.into_iter().any(|piece| {
        pieces[piece].mark.absorbed_negation || is_negation_evidence(pieces, piece)
    })
}

fn is_merged_nai_adjective(token: &Token) -> bool {
    (token.is(pos::ADJECTIVE)
        && semantic_class::has_exact_lemma(token, SemClass::LedgerMergedNaiAdjLemma))
        || ((token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::ADVERB)) && token.lemma.as_ref() == "言わずもがな")
        || (token.is(pos::ADVERB) && token.lemma.as_ref() == sense_keys::MORENAKU_PPAJIMEOPSI)
        || semantic_class::has_sym(token.lemma.sym(), SemClass::LexicalNegationLemma)
}

fn is_negation_evidence(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    if is_merged_nai_adjective(token) || token.mark.absorbed_negation {
        return true;
    }
    if token.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(token, SemClass::NaiNuZuLemma)
    {
        if index == 0 {
            return false;
        }
        let previous = &tokens[index - 1];
        let is_ichidan_like = previous.conjugation_type.is(ctype::MODERN_ICHIDAN)
            || (previous.is(pos::AUX_VERB)
                && previous.has_voice_lemma());
        return previous.form.is(JaForm::Irrealis)
            || (is_ichidan_like && previous.form.is(JaForm::Continuative));
    }
    let is_nai_adjective = token.is(pos::ADJECTIVE_NON_INDEPENDENT) && token.lemma_untagged() == "無い";
    if !is_nai_adjective || index == 0 {
        return false;
    }
    let predicate_like = |token: &Token| {
        token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB) || token.is(pos::ADJECTIVAL_NOUN)
    };
    let previous = &tokens[index - 1];
    predicate_like(previous)
        || ((previous.is(pos::CONJUNCTIVE_PARTICLE) || previous.is(pos::BINDING_PARTICLE))
            && index >= 2
            && predicate_like(&tokens[index - 2]))
}

fn negation_idiom(tokens: &[Token], node: &LedgerNode, index: usize) -> Option<&'static str> {
    let token = &tokens[index];
    if is_merged_nai_adjective(token) || token.mark.absorbed_negation {
        return Some("negation idiom adjective");
    }
    let is_apology = |token: &Token| {
        semantic_class::has_exact_lemma(token, SemClass::LedgerApologyLemma)
            || semantic_class::has_sym(token.surface.sym(), SemClass::LedgerApologySurface)
    };
    if tokens[node.start..index].iter().any(is_apology) {
        return Some("申し訳ない");
    }
    let is_kana_sumu = |token: &Token| {
        token.lemma.as_ref() == "済む"
            && semantic_class::has_sym(token.surface.sym(), SemClass::LedgerSumuSurface)
    };
    if tokens[node.start..index].iter().any(is_kana_sumu)
        && (node.output.contains("죄송") || node.output.contains("미안"))
    {
        return Some("すみません");
    }
    let next_lemma = |offset: usize| tokens.get(index + offset).map(|t| t.lemma.as_ref());
    let bakari = tokens
        .get(index + 1)
        .is_some_and(|next| semantic_class::has_exact_lemma(next, SemClass::LedgerBakariLemma));
    if semantic_class::has_sym(token.surface.sym(), SemClass::NuNAuxSurface) && bakari {
        return Some("んばかり");
    }
    let case_ni = next_lemma(2) == Some("に") && tokens[index + 2].is(pos::CASE_PARTICLE);
    if token.lemma.as_ref() == "ない" && next_lemma(1) == Some("内") && case_ni {
        return Some("ないうちに");
    }
    None
}

fn is_past_evidence(line: &LedgerLine, index: usize) -> bool {
    let tokens = line.tokens;
    let token = &tokens[index];
    if !(token.is_ta_aux() && token.form.function.ends_clause()) {
        return false;
    }
    let Some(mut before) = index.checked_sub(1) else {
        return false;
    };
    if tokens[before].is(pos::INTERJECTION) {
        return false;
    }
    if !line.is_gap(before) {
        return true;
    }
    while line.is_gap(before) {
        let Some(earlier) = before.checked_sub(1) else {
            return false;
        };
        before = earlier;
    }
    let word_before_gap = &tokens[before];
    ((word_before_gap.is(pos::VERB) || word_before_gap.is(pos::ADJECTIVE) || word_before_gap.is(pos::AUX_VERB))
        && word_before_gap.form.is(JaForm::Continuative))
        || (word_before_gap.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_sym(word_before_gap.surface.sym(), SemClass::TeDeSurface))
}

type ExcludeTable = HashMap<&'static str, HashSet<&'static str>>;

fn load_exclude() -> Result<ExcludeTable, String> {
    const CATEGORIES: [&str; 4] =
        ["question_interjection", "negation_lexicalized", "prohibit_stative_verb", "prohibit_negative_lemma"];
    let mut table: ExcludeTable = HashMap::default();
    for row in data_table::load_rows(&LEDGER_EXCLUDE)? {
        let category = row.cell(0);
        if !CATEGORIES.contains(&category) {
            return Err(row.cell_error(0, "unknown category"));
        }
        table.entry(category).or_default().insert(row.cell(1));
    }
    Ok(table)
}

static EXCLUDE: LazyLock<Result<ExcludeTable, String>> = LazyLock::new(load_exclude);

pub fn validate() -> Result<(), String> {
    data_table::check(&EXCLUDE)
}

fn listed(category: &str, value: &str) -> bool {
    data_table::validated(&EXCLUDE).get(category).is_some_and(|values| values.contains(value))
}

fn question_false_positive(line: &LedgerLine, index: usize) -> bool {
    let tokens = line.tokens;
    let token = &tokens[index];
    let next = tokens.get(index + 1);
    let asks_mark = (index + 1..tokens.len())
        .take_while(|&after| line.is_gap(after) || tokens[after].is(pos::FINAL_PARTICLE))
        .any(|after| {
            tokens[after].is(pos::SUPPLEMENTARY_SYMBOL)
                && tokens[after].surface.contains(QUESTION_MARKS)
        });
    let at_line_start = (0..index).all(|before| line.is_gap(before));
    if at_line_start {
        return next.is_some_and(|after| after.is(pos::SUPPLEMENTARY_SYMBOL)) && !asks_mark;
    }
    let previous = &tokens[index - 1];
    if previous.surface.as_ref() == "・" && next.is_some_and(|after| after.surface.as_ref() == "・") {
        return true;
    }
    if asks_mark {
        return false;
    }
    if (previous.is(pos::ADNOMINAL)
        && semantic_class::has_sym(previous.surface.sym(), SemClass::LedgerKonoSurface))
        || (previous.is(pos::INTERJECTION)
            && token.surface.as_ref() == "か"
            && listed("question_interjection", previous.surface.as_ref()))
    {
        return true;
    }
    if token.is(pos::ADVERBIAL_PARTICLE) && previous.is(pos::CASE_PARTICLE) && previous.surface.as_ref() == "と" {
        return true;
    }
    let said = semantic_class::has_sym(previous.surface.sym(), SemClass::LedgerIuSurface);
    if said
        && index >= 2
        && semantic_class::has_sym(tokens[index - 2].surface.sym(), SemClass::LedgerQuoteSurface)
    {
        return true;
    }
    previous.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(previous, SemClass::LedgerTsuuLemma)
        && (semantic_class::has_sym(previous.surface.sym(), SemClass::LedgerTsuuSurface)
            || (previous.surface.as_ref() == "つ" && index >= 2 && !tokens[index - 2].is(pos::NOUN))
            || (previous.surface.as_ref() == "て" && (index < 2 || line.is_gap(index - 2))))
}

fn negation_false_positive(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    if index == 0 || !token.is(pos::AUX_VERB) {
        return false;
    }
    let previous = &tokens[index - 1];
    if semantic_class::has_sym(token.surface.sym(), SemClass::LedgerNSurface)
        && semantic_class::has_sym(previous.surface.sym(), SemClass::LedgerYaYuYoSurface)
    {
        return true;
    }
    if !previous.is(pos::VERB) {
        return false;
    }
    let is_garbled_godan_mizenkei = previous.conjugation_type.is(ctype::GODAN)
        && previous.form.is(JaForm::Irrealis)
        && previous.surface.chars().last().is_some_and(|last| NON_A_ROW_KANA.contains(last));
    if is_garbled_godan_mizenkei {
        return true;
    }
    listed("negation_lexicalized", &format!("{}|{}", previous.lemma, previous.surface))
}

fn past_false_positive(line: &LedgerLine, index: usize) -> bool {
    let tokens = line.tokens;
    let token = &tokens[index];
    let Some(position) = index.checked_sub(1) else {
        return false;
    };
    let previous = &tokens[position];
    if token.surface.starts_with('タ')
        && !previous.surface.ends_with(['っ', 'ッ'])
        && (previous.is(pos::NOUN) || previous.is(pos::PRONOUN) || previous.is(pos::ADVERB))
    {
        return true;
    }
    if previous.is(pos::ADVERB)
        && !previous.surface.ends_with(['っ', 'ッ'])
        && previous.surface.as_ref() != "もう"
    {
        return true;
    }
    if (previous.is(pos::AUX_VERB) && previous.lemma.as_ref() == "る")
        || (previous.is(pos::PRONOUN) && previous.surface.as_ref() == "こっ")
    {
        return true;
    }
    if previous.lemma.as_ref() == "仕舞う" && previous.surface.starts_with("しまっ") {
        return interjection_shimatta(line, position, index);
    }
    previous.is(pos::SUFFIX_VERBAL)
        && semantic_class::has_exact_lemma(previous, SemClass::LedgerSuffixVerbalLemma)
        && token.form.is(JaForm::Adnominal)
        && tokens.get(index + 1).is_some_and(|after| after.is(pos::NOUN) || after.is(pos::PRONOUN))
}

fn interjection_shimatta(line: &LedgerLine, stem: usize, index: usize) -> bool {
    let tokens = line.tokens;
    let closes = tokens.get(index + 1).is_none_or(|after| {
        after.is(pos::SUPPLEMENTARY_SYMBOL) || after.is(pos::FINAL_PARTICLE)
    });
    if !closes {
        return false;
    }
    let mut before = stem;
    let mut sentence_break = false;
    loop {
        let Some(earlier) = before.checked_sub(1) else {
            return true;
        };
        let token = &tokens[earlier];
        if line.is_gap(earlier) {
            sentence_break |= token.is(pos::PERIOD);
            before = earlier;
            continue;
        }
        return sentence_break || token.is(pos::INTERJECTION);
    }
}

fn prohibition_false_positive(tokens: &[Token], index: usize, contracted: bool) -> bool {
    if tokens[index].surface.as_ref() != "な" || index == 0 {
        return false;
    }
    if !contracted {
        return listed("prohibit_stative_verb", tokens[index - 1].lemma.as_ref());
    }
    let Some(host) = index.checked_sub(2).map(|position| &tokens[position]) else {
        return false;
    };
    if host.is(pos::AUX_VERB) {
        return host.lemma.as_ref() == "ます";
    }
    let is_godan_a_row_mizenkei = host.conjugation_type.is(ctype::GODAN)
        && host.surface.chars().last().is_some_and(|last| A_ROW_KANA.contains(last));
    host.is(pos::VERB)
        && (host.form == CForm::IRREALIS_SE
            || (host.form.is(JaForm::Irrealis)
                && (is_godan_a_row_mizenkei || listed("prohibit_negative_lemma", host.lemma.as_ref()))))
}

fn find_lexical_negation(output: &str) -> Option<String> {
    const PHRASES: [&str; 16] = [
        "야 하", "야 합", "야 해", "야 한", "야 했", "야 할", "야 되", "야 돼", "야지", "시겠", "수도 있",
        "지 마", "몰랐", "줄래", "말라", "말아",
    ];
    if let Some(found) = PHRASES.iter().find(|piece| output.contains(**piece)) {
        return Some((*found).to_owned());
    }
    const SUBSTRINGS: [&str; 12] =
        ["없", "않", "모르", "모릅", "모른", "몰라", "모를", "아니", "아냐", "아닌", "아닐", "잖"];
    const WORDS: [&str; 11] = [
        "안", "못", "마", "말고", "말라", "말아", "마라", "마세요", "마요", "맙시다", "마십시오",
    ];
    for word in output.split_whitespace() {
        let word = word.trim_matches(|character: char| !character.is_alphanumeric());
        if WORDS.contains(&word)
            || ["아닙", "아녜", "못했", "못하", "못합", "못해", "못한", "못할"]
                .iter()
                .any(|prefix| word.starts_with(prefix))
        {
            return Some(word.to_owned());
        }
        if let Some(found) = SUBSTRINGS.iter().find(|piece| word.contains(**piece)) {
            return Some((*found).to_owned());
        }
    }
    None
}

fn has_past_syllable(output: &str) -> bool {
    output.chars().any(|character| {
        Syllable::from_char(character).is_some_and(|syllable| syllable.jong == jong::SS)
            && !NON_PAST_SSANG_SIOT_SYLLABLES.contains(&character)
    })
}

fn is_question_evidence(line: &LedgerLine, index: usize) -> bool {
    let tokens = line.tokens;
    let token = &tokens[index];
    if !semantic_class::has_sym(token.surface.sym(), SemClass::LedgerQuestionSurface)
        || !(token.is(pos::FINAL_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE) || token.is(pos::BINDING_PARTICLE))
    {
        return false;
    }
    if index > 0 && tokens[index - 1].is(pos::FINAL_PARTICLE) && tokens[index - 1].surface.starts_with('か') {
        return false;
    }
    let mut before = index.checked_sub(1);
    if let Some(position) = before
        && position > 0
        && tokens[position].is(pos::CASE_PARTICLE)
    {
        before = Some(position - 1);
    }
    if let Some(position) = before
        && (tokens[position].is(pos::PRONOUN) || tokens[position].is(pos::ADVERB) || tokens[position].surface.as_ref() == "どころ")
    {
        return false;
    }
    let mut next = index + 1;
    while next < tokens.len() && tokens[next].is(pos::FINAL_PARTICLE) {
        next += 1;
    }
    tokens.get(next).is_none_or(|after| after.is(pos::SUPPLEMENTARY_SYMBOL) && !after.is(pos::COMMA))
}

const PREPARATORY_TE_LEN: usize = 2;

fn preparatory_te_len(tokens: &[Token], at: usize) -> usize {
    let is_preparatory_te = tokens.get(at).is_some_and(Token::is_preparatory_aux)
        && tokens.get(at + 1).is_some_and(Token::is_te_de);
    if is_preparatory_te { PREPARATORY_TE_LEN } else { 0 }
}

fn is_naide_request_verb(token: &Token) -> bool {
    semantic_class::has_exact_lemma(token, SemClass::LedgerRequestLemma)
        || (token.is_preparatory_aux() && token.form.is(JaForm::Imperative))
}

fn naide_request_follows(tokens: &[Token], at: usize) -> bool {
    match tokens.get(at) {
        None => true,
        Some(after) if after.is(pos::SUPPLEMENTARY_SYMBOL) => {
            !after.is(pos::COMMA) && !after.surface.contains(['…', '・', '.'])
        }
        Some(after) if after.is(pos::FINAL_PARTICLE) => {
            crate::transfer::rewrite_table::CommonList::ToneParticleSurfaces.contains_exact(&after.surface)
        }
        Some(after) => {
            is_naide_request_verb(after)
                && (after.is(pos::NOUN)
                    || after.form.is(JaForm::Imperative)
                    || after.form.is(JaForm::Terminal))
        }
    }
}

fn prohibition_evidence_kind(line: &LedgerLine, index: usize) -> Option<bool> {
    let tokens = line.tokens;
    let token = &tokens[index];
    if index >= 2
        && token.is(pos::CONJUNCTIVE_PARTICLE)
        && token.surface.as_ref() == "で"
        && tokens[index - 1].is(pos::AUX_VERB)
        && tokens[index - 1].surface.as_ref() == "ない"
        && is_negation_evidence(tokens, index - 1)
    {
        let tail = index + 1;
        let request = naide_request_follows(tokens, tail + preparatory_te_len(tokens, tail));
        return request.then_some(false);
    }
    if index == 0 || !token.is(pos::FINAL_PARTICLE) || token.surface.as_ref() != "な" {
        return None;
    }
    let previous = &tokens[index - 1];
    if (previous.is(pos::VERB) || previous.is_causative_aux())
        && previous.form.is(JaForm::Terminal)
        && !semantic_class::has_exact_lemma(previous, SemClass::LedgerExistenceLemma)
    {
        return Some(false);
    }
    let is_konna_word = index >= 2
        && tokens[index - 2].surface.as_ref() == "こ"
        && tokens.get(index + 1).is_some_and(|after| after.is(pos::NOUN) || after.is(pos::ADNOMINAL));
    (index >= 2
        && !is_konna_word
        && previous.is(pos::AUX_VERB)
        && semantic_class::has_sym(previous.surface.sym(), SemClass::LedgerNSurface)
        && (tokens[index - 2].is(pos::VERB) || tokens[index - 2].is(pos::AUX_VERB)))
    .then_some(true)
}

fn find_question_ending(output: &str) -> Option<String> {
    for word in output.split_whitespace() {
        if word.ends_with("지?") || word.ends_with("지？") {
            return Some(word.to_owned());
        }
        if ["어때", "어떠세요", "어떠십", "뭐예요", "뭔데"].iter().any(|piece| word.starts_with(piece)) {
            return Some(word.to_owned());
        }
        let word = word.trim_matches(|character: char| !character.is_alphanumeric());
        let word = word.strip_suffix('요').unwrap_or(word);
        let characters: Vec<char> = word.chars().collect();
        let Some(&last) = characters.last() else {
            continue;
        };
        if last == '까' || last == '냐' {
            return Some(word.to_owned());
        }
        if characters.len() < 2 {
            continue;
        }
        let before =
            Syllable::from_char(characters[characters.len() - 2]).map(|syllable| syllable.jong);
        let hit = match last {
            '니' | '나' | '래' => true,
            '가' | '지' => matches!(before, Some(jong::N | jong::L)),
            _ => false,
        };
        if hit {
            return Some(word.to_owned());
        }
    }
    None
}

fn find_prohibition(output: &str) -> Option<String> {
    const PIECES: [&str; 11] =
        ["지 마", "지마", "지 말", "마라", "말라", "말아", "마세요", "마십시오", "마요", "맙시다", "말고"];
    if let Some(found) = PIECES.iter().find(|piece| output.contains(**piece)) {
        return Some((*found).to_owned());
    }
    output
        .split_whitespace()
        .map(|word| word.trim_matches(|character: char| !character.is_alphanumeric()))
        .find(|word| *word == "마")
        .map(str::to_owned)
}

fn find_negative_request(output: &str) -> Option<String> {
    const PIECES: [&str; 10] = [
        "않아 줘", "않아줘", "않아 줄", "않아 주세요", "않아 주실", "않아 주면", "않아 주시", "않아 주겠", "않아 준다면",
        "않으라",
    ];
    PIECES.iter().find(|piece| output.contains(**piece)).map(|piece| (*piece).to_owned())
}

fn stem_records_negation(stem: &Stem) -> bool {
    let negate_layer = |layer: &Layer| matches!(layer.op, LayerOp::Negate(_));
    stem.is_lexical_negated() || stem.layer_slice().iter().any(negate_layer)
}

fn has_frame(inflection: &Inflection, test: impl Fn(&Frame) -> bool) -> bool {
    inflection.frames().iter().any(test)
}

fn negation_before_final_ka(line: &LedgerLine, index: usize) -> bool {
    index + 1 < line.tokens.len() && is_question_evidence(line, index + 1)
}

fn is_douka_shita(tokens: &[Token], index: usize) -> bool {
    let polite_or_honorific = |token: &Token| {
        token.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(token, SemClass::LedgerPoliteHonorificLemma)
    };
    let suru = tokens[..index].iter().rposition(|token| !polite_or_honorific(token));
    suru.is_some_and(|suru| {
        suru >= 2
            && tokens[suru].is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
            && tokens[suru - 1].surface.as_ref() == "か"
            && tokens[suru - 2].surface.as_ref() == "どう"
    })
}

fn concessive_tte(tokens: &[Token], index: usize) -> bool {
    tokens.get(index + 1).is_some_and(|next| next.is(pos::PARTICLE) && next.surface.as_ref() == "って")
}

fn question_mark_follows(nodes: &[LedgerNode], position: usize) -> bool {
    nodes[position + 1..]
        .iter()
        .take_while(|after| after.tag == NodeTag::Punct)
        .any(|after| after.output.contains(TEXT_QUESTION_MARKS))
}

fn absorbed_into_suggestion(inflection: &Inflection) -> bool {
    use super::ir::QuoteMood;
    use super::ir::{FinalMood, Frame};
    inflection.frames().iter().any(|frame| {
        matches!(
            frame,
            Frame::Final(FinalMood::Propositive | FinalMood::Request) | Frame::Quote(QuoteMood::Propositive)
        )
    })
}
