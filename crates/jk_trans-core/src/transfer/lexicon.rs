use std::borrow::Cow;
use std::cell::OnceCell;
use std::fmt;
use crate::token::{ctype, pos};
use crate::symbol_table::TAG_SEPARATOR;
use crate::ja_form::{CForm, JaForm};
use crate::dictionary::{CollocationHit, Dictionary, EntryRef, PHRASE_POS, RowLayer, SurfaceRow};
use jk_trans_rules_ir::lexicon_rules::CollocCondSet;
use crate::gloss_choice;
use crate::hada_verb;
use crate::own_error;
use crate::gloss_shape::{self, GlossShape};
use crate::kana::{is_kana_char, kana_to_hiragana};
use crate::kana_names::is_possible_name;
use crate::ko_gloss::KoGloss;
use crate::semantic_class::{self, SemClass};
use crate::token::{LexicalChoice, RetagMark, Token, e_row_end_to_u_row, joined_surface, verb_bases_of_renyou};
use crate::verb_transitivity::is_intransitive_verb;
use super::rewrite_table::CommonList;
use super::pattern_trace::{self, Outcome, Phase, Record};
use super::rule_log::{self, RuleEvent, SpanSite, SpanVeto};
use super::token_origins::Origins;
use super::bunsetsu::Bunsetsu;
use crate::feature_dump::SpanProvenance;
use jk_trans_lexicon::lex_record::LexRow;
use jk_trans_text::kana_char::is_katakana_spelling;
use jk_trans_text::kanji_char::is_unified_kanji;
use super::stretched_kana::{INTERJECTION_POS, stretched_entry};
use crate::transfer::grammar::nominal_chain::is_counter_pos;
use crate::transfer::grammar::nominal_chain::reading::{
    is_counting_unit, is_person_name_span_misread, kanji_numeral_value,
};
use crate::transfer::grammar::nominal_chain::sino_suffix::is_ordinal_prefix;

mod selection;

pub use selection::{
    ModelVeto, NoRowReason, Selection, SelectionBranch, SelectionQuery, SelectionSource,
    would_select,
};

pub const SHAPED_POS: &str = "形状詞";
const PROPER_NOUN_POS: &str = "名詞-固有名詞";
const ANY_TYPED_POS: &str = "";
const SUFFIX_ROW_POS: &str = "接尾辞";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpanSource {
    Base,
    Gap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LookupPath {
    Surface,
    LemmaPhrase,
}

#[derive(Clone, Copy)]
struct LookupAt<'a> {
    site: SpanSite<'a>,
    path: LookupPath,
}

impl<'a> LookupAt<'a> {
    fn surface(site: SpanSite<'a>) -> Self {
        Self { site, path: LookupPath::Surface }
    }
}

pub use crate::gloss_shape::contains_punctuation;

type EarlyLookup = for<'d> fn(&'d Dictionary, &Token) -> Option<Option<EntryRef<'d>>>;

macro_rules! named_early_lookups {
    ($($lookup:ident),+ $(,)?) => {
        [$((stringify!($lookup), $lookup as EarlyLookup)),+]
    };
}

const EARLY_LOOKUPS: [(&str, EarlyLookup); 9] = named_early_lookups![
    conjunction_de_entry,
    mesu_exclusion,
    comma_numeral_entry,
    kana_ippai_early,
    tazuneru_entry,
    orthographic_entry,
    short_interjection_entry,
    sokuon_adverb_entry,
    stretched_interjection_entry,
];

#[derive(Clone, Copy)]
enum ContentPath {
    Early(&'static str),
    ChosenSense,
    Ordinary,
}

impl fmt::Display for ContentPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Early(name) => write!(formatter, "early:{name}"),
            Self::ChosenSense => formatter.write_str("chosen_sense"),
            Self::Ordinary => formatter.write_str("ordinary"),
        }
    }
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum CompoundPath {
    Surface,
    LemmaPhrase,
    Gap,
}

pub fn record_site_chars(record: &mut Record, site: SpanSite<'_>) {
    match site.provenance() {
        SpanProvenance::Exact { start, end } => record.interval("c", start, end),
        SpanProvenance::Discontinuous | SpanProvenance::Ambiguous => record.unavailable("c"),
    };
}

fn record_entry_row(record: &mut Record, entry: &EntryRef<'_>) {
    record.display("row", LexRow::of_entry(entry.row)).text("gloss", entry.korean);
}

fn trace_compound_hit(
    span: &[Token],
    (surface, site): (&str, SpanSite<'_>),
    found: Option<&(CompoundPath, EntryRef<'_>)>,
) {
    let Some((path, entry)) = found else {
        return;
    };
    pattern_trace::record(|record| {
        let key = match path {
            CompoundPath::LemmaPhrase => span.iter().map(compound_phrase_key).collect(),
            CompoundPath::Surface | CompoundPath::Gap => surface.to_owned(),
        };
        record
            .phase(Phase::Scan)
            .event("compound_lookup")
            .number("n", span.len())
            .text("path", (*path).into())
            .text("key", &key)
            .text("kind", if entry.phrase { "phrase" } else { "word" })
            .result(Outcome::Hit);
        record_site_chars(record, site);
        record_entry_row(record, entry);
    });
}

fn trace_content_row(token: &Token, path: ContentPath, row: Option<&ContentRow<'_>>) {
    pattern_trace::record(|record| {
        record
            .phase(Phase::Realize)
            .event("content_word")
            .text("s", token.surface.as_ref())
            .text("l", token.lemma.as_ref())
            .text("p", &token.pos)
            .display("path", path);
        match row {
            Some(row) => {
                if let Some(choice) = row.choice {
                    record.text("choice", choice.key());
                }
                record_entry_row(record, &row.entry);
                gloss_choice::record_decision(record, token);
                record.result(Outcome::Hit)
            }
            None => record.result(Outcome::Miss),
        };
    });
}

fn conjunction_de_entry<'d>(_: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    (token.is(pos::CONJUNCTION) && token.surface.as_ref() == "で").then(|| {
        Some(EntryRef {
            korean: "그래서",
            kind: None,
            conj: Default::default(),
            spaced: false,
            adverbial: None,
            shape: GlossShape::of("그래서"),
            ko: KoGloss::ABSENT,
            phrase: false,
            order: EntryRef::UNLISTED_ORDER,
            row: None,
        })
    })
}

fn mesu_exclusion<'d>(_: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    (token.is(pos::VERB) && token.lemma.as_ref() == "召す" && token.surface.starts_with("めそ"))
        .then_some(None)
}

fn comma_numeral_entry<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    (token.is(pos::NOUN_NUMERAL) && is_comma_joined_kanji_numeral(token)).then(|| {
        dictionary
            .lookup(token.surface.as_ref(), &token.pos)
            .filter(|entry| !entry.shape.has(GlossShape::EMPTY) && !entry.shape.has(GlossShape::PUNCT))
    })
}

fn kana_ippai_early<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    kana_ippai_root_entry(dictionary, token).map(Some)
}

fn tazuneru_entry<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    if token.is(pos::VERB)
        && token.lemma_untagged() == "聞く"
        && token.surface.starts_with('訊')
        && let Some(entry) = dictionary
            .lookup("尋ねる", &token.pos)
            .and_then(|entry| accept_content_entry(entry, &token.surface))
    {
        return Some(Some(entry));
    }
    None
}

fn orthographic_entry<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    if (token.is(pos::VERB) || token.is(pos::ADJECTIVE))
        && let Some(orthographic) = orthographic_base(&token.surface, token.lemma_before_choice())
        && let Some(entry) = dictionary
            .lookup(&orthographic, &token.pos)
            .and_then(|entry| accept_content_entry(entry, &token.surface))
        && entry.shape.has(GlossShape::PREDICATE)
    {
        return Some(Some(entry));
    }
    None
}

fn short_interjection_entry<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    if token.is(pos::INTERJECTION)
        && semantic_class::has_sym(token.surface.sym(), SemClass::LexShortInterjectionSurface)
        && let Some(entry) = dictionary
            .lookup(&token.surface, &token.pos)
            .and_then(|entry| accept_content_entry(entry, &token.surface))
    {
        return Some(Some(entry));
    }
    None
}

fn stretched_interjection_entry<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    token
        .is(pos::INTERJECTION)
        .then(|| stretched_entry(dictionary, &token.surface, INTERJECTION_POS))
        .flatten()
        .and_then(|entry| accept_content_entry(entry, &token.surface))
        .map(Some)
}

fn sokuon_adverb_entry<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<Option<EntryRef<'d>>> {
    is_katakana_sokuon_adverb(token).then(|| {
        dictionary
            .lookup(&token.surface, &token.pos)
            .or_else(|| dictionary.phrase(&token.surface))
            .and_then(|entry| accept_content_entry(entry, &token.surface))
    })
}

fn noun_phrase_entry<'d>(
    dictionary: &'d Dictionary,
    token: &Token,
    keys: [&str; 3],
) -> Option<EntryRef<'d>> {
    if !token.is(pos::NOUN) {
        return None;
    }
    let mut absent = [false; 3];
    for (at, key) in keys.into_iter().enumerate() {
        let asked = keys[..at].iter().position(|&earlier| earlier == key);
        absent[at] = asked.map_or_else(|| !dictionary.has_phrase_entry(key), |earlier| absent[earlier]);
        if absent[at] {
            continue;
        }
        if (token.is(pos::NOUN_PROPER) || !dictionary.is_place_phrase(key))
            && dictionary.phrase_is_preferred(key, &token.pos)
            && let Some(entry) = dictionary
                .phrase(key)
                .and_then(|entry| accept_content_entry(entry, &token.surface))
        {
            return Some(entry);
        }
    }
    None
}

fn kana_form_predicate_entry<'d>(
    dictionary: &'d Dictionary,
    token: &Token,
    found: Option<EntryRef<'d>>,
) -> Option<EntryRef<'d>> {
    if found.is_some_and(|entry| !entry.shape.has(GlossShape::PREDICATE) && !entry.conj.is_finished())
        && let Some(form) = kana_dictionary_form(token)
        && let Some(entry) = dictionary
            .lookup(&form, &token.pos)
            .and_then(|entry| accept_content_entry(entry, &token.surface))
        && entry.shape.has(GlossShape::PREDICATE)
    {
        return Some(entry);
    }
    None
}

fn orth_base_predicate_entry<'d>(
    dictionary: &'d Dictionary,
    token: &Token,
    found: Option<EntryRef<'d>>,
) -> Option<EntryRef<'d>> {
    if token.is(pos::VERB)
        && found.is_some_and(|entry| !entry.shape.has(GlossShape::PREDICATE) && !entry.conj.is_finished())
        && has_kanji_orth_base_form(token)
        && let Some(entry) = dictionary
            .lookup(&token.orth_base, &token.pos)
            .and_then(|entry| accept_content_entry(entry, &token.surface))
        && entry.shape.has(GlossShape::PREDICATE)
    {
        return Some(entry);
    }
    None
}

fn zuru_alternate_entry<'d>(dictionary: &'d Dictionary, token: &Token) -> Option<EntryRef<'d>> {
    if token.is(pos::VERB)
        && let Some(stem) = token.lemma.as_str().strip_suffix("ずる")
        && !stem.is_empty()
    {
        let alt_lemma = format!("{stem}じる");
        return dictionary
            .lookup(&alt_lemma, &token.pos)
            .and_then(|entry| accept_content_entry(entry, &token.surface));
    }
    None
}

fn hada_root_entry<'d>(
    dictionary: &'d Dictionary,
    token: &Token,
    keys: [&str; 3],
) -> Option<EntryRef<'d>> {
    if !token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) {
        return None;
    }
    rows_over_keys(dictionary, token, keys, "形状詞").find_map(|entry| {
        accept_content_entry(entry, &token.surface).and_then(|entry| {
            gloss_shape::hada_root(entry.korean)
                .filter(|stem| !stem.is_empty())
                .map(|stem| entry.with_korean(stem))
        })
    })
}

fn reads_phrase_rows(token: &Token) -> bool {
    token.is(pos::ADVERB) || token.is(pos::INTERJECTION)
}

fn phrase_row_entry<'d>(
    dictionary: &'d Dictionary,
    token: &Token,
    keys: [&str; 3],
) -> Option<EntryRef<'d>> {
    if !reads_phrase_rows(token) {
        return None;
    }
    for key in keys {
        if let Some(entry) = dictionary
            .phrase(key)
            .and_then(|entry| accept_content_entry(entry, &token.surface))
        {
            return Some(entry);
        }
    }
    None
}

fn is_cut_interjection(token: &Token) -> bool {
    token.is(pos::INTERJECTION)
        && token.surface.as_ref() != token.lemma.as_ref()
        && token.surface.as_ref().ends_with(['っ', 'ッ'])
}

fn content_lookup_keys(token: &Token) -> [&str; 3] {
    let (lemma, lemma_base, surface) =
        (token.lemma.as_ref(), token.lemma_base(), token.surface.as_ref());
    if is_cut_interjection(token) {
        [surface, lemma, lemma_base]
    } else {
        [lemma, lemma_base, surface]
    }
}

fn distinct_keys(keys: [&str; 3]) -> impl Iterator<Item = &str> {
    keys.into_iter()
        .enumerate()
        .filter(move |&(at, key)| !keys[..at].contains(&key))
        .map(|(_, key)| key)
}

const ADVERB_ROW_POS: &str = "副詞";
const SHAPED_GENERAL_ROW_POS: &str = "形状詞-一般";
const PHRASE_ROW_POS: &str = "句";
const NI_ADVERB_ENDING: &str = "に";
const ADVERBIAL_RO: &str = "로";

pub fn is_listed_ni_adverb(dictionary: &Dictionary, head: &Token) -> bool {
    content_lookup_keys(head).into_iter().any(|key| {
        let headword = [key, NI_ADVERB_ENDING].concat();
        [ADVERB_ROW_POS, PHRASE_ROW_POS]
            .into_iter()
            .any(|pos| dictionary.has_exact_pos_entry(&headword, pos))
    })
}

pub fn ni_adverb_spelling<'d>(
    dictionary: &'d Dictionary,
    head: &Token,
    korean: &str,
) -> Option<&'d str> {
    content_lookup_keys(head).into_iter().find_map(|key| {
        let headword = [key, NI_ADVERB_ENDING].concat();
        let row = [ADVERB_ROW_POS, PHRASE_ROW_POS].into_iter().find_map(|pos| {
            dictionary
                .has_exact_pos_entry(&headword, pos)
                .then(|| dictionary.lookup(&headword, pos))
                .flatten()
        });
        row.or_else(|| dictionary.phrase(&headword))
            .map(|entry| entry.korean)
            .filter(|listed| listed.strip_suffix(ADVERBIAL_RO).unwrap_or(listed) == korean)
    })
}

pub fn listed_adverb_form<'d>(
    dictionary: &'d Dictionary,
    head: &Token,
    ending: &str,
) -> Option<&'d str> {
    content_lookup_keys(head).into_iter().find_map(|key| {
        let headword = [key, ending].concat();
        dictionary
            .has_exact_pos_entry(&headword, ADVERB_ROW_POS)
            .then(|| dictionary.lookup(&headword, ADVERB_ROW_POS))
            .flatten()
            .map(|entry| entry.korean)
    })
}

pub fn is_adverb_row_gloss(dictionary: &Dictionary, token: &Token, korean: &str) -> bool {
    content_lookup_keys(token).into_iter().any(|key| {
        dictionary.has_exact_pos_entry(key, ADVERB_ROW_POS)
            && dictionary
                .lookup(key, ADVERB_ROW_POS)
                .is_some_and(|entry| entry.korean == korean)
    })
}

pub fn noun_row_korean<'dict>(dictionary: &'dict Dictionary, token: &Token) -> Option<&'dict str> {
    content_lookup_keys(token)
        .into_iter()
        .find_map(|key| dictionary.lookup(key, &token.pos))
        .map(|entry| entry.korean)
}

fn is_noun_row_gloss(dictionary: &Dictionary, token: &Token, korean: &str) -> bool {
    content_lookup_keys(token).into_iter().any(|key| {
        dictionary
            .lookup_typed(key, &token.pos)
            .is_some_and(|entry| entry.korean == korean)
    })
}

fn shares_sense_with_sibling_rows(dictionary: &Dictionary, token: &Token, korean: &str) -> bool {
    is_noun_row_gloss(dictionary, token, korean) || is_adverb_row_gloss(dictionary, token, korean)
}

pub fn shaped_hada_row_of_root<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
    root: &str,
) -> Option<EntryRef<'dict>> {
    rows_over_keys(dictionary, token, content_lookup_keys(token), SHAPED_GENERAL_ROW_POS)
        .find(|entry| gloss_shape::hada_root(entry.korean) == Some(root))
}

pub fn shaped_hada_row_of_shared_sense<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    rows_over_keys(dictionary, token, content_lookup_keys(token), SHAPED_GENERAL_ROW_POS).find_map(
        |entry| {
            accept_content_entry(entry, &token.surface).filter(|entry| {
                gloss_shape::hada_root(entry.korean)
                    .is_some_and(|root| shares_sense_with_sibling_rows(dictionary, token, root))
            })
        },
    )
}

pub fn has_person_name_row(dictionary: &Dictionary, token: &Token) -> bool {
    content_lookup_keys(token)
        .into_iter()
        .any(|key| dictionary.has_person_name_entry(key, &token.pos))
}

pub fn peek_chosen_sense_entry<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    chosen_sense_row(dictionary, token, &token.pos).map(|row| row.entry)
}

#[derive(Clone, Copy)]
pub struct ContentRow<'dict> {
    pub entry: EntryRef<'dict>,
    choice: Option<LexicalChoice>,
}

impl<'dict> ContentRow<'dict> {
    pub fn unchosen(entry: EntryRef<'dict>) -> Self {
        Self { entry, choice: None }
    }

    pub fn realize(self) -> EntryRef<'dict> {
        if let Some(choice) = self.choice {
            crate::sense_choice::record_use(choice);
        }
        self.entry
    }
}

pub fn chosen_sense_row<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
    pos: &str,
) -> Option<ContentRow<'dict>> {
    let choice = token.chosen_sense()?;
    let entry = dictionary
        .lookup(choice.key(), pos)
        .and_then(|entry| accept_content_entry(entry, &token.surface))?;
    Some(ContentRow { entry, choice: Some(choice) })
}

fn leading_row_pos(token: &Token, query_pos: &str) -> Option<&'static str> {
    if token.is(pos::ADJECTIVAL_NOUN)
        || (query_pos.starts_with(SHAPED_POS) && token.is(pos::ADJECTIVAL_NOUN_LIKE))
    {
        return Some(ANY_TYPED_POS);
    }
    if token.is(pos::SUFFIX) {
        return Some(SUFFIX_ROW_POS);
    }
    token.is(pos::NOUN_PROPER).then_some(PROPER_NOUN_POS)
}

pub fn rows_over_keys<'dict, 'key>(
    dictionary: &'dict Dictionary,
    token: &Token,
    keys: [&'key str; 3],
    pos: &'key str,
) -> impl Iterator<Item = EntryRef<'dict>> + use<'dict, 'key> {
    let lead_pos = leading_row_pos(token, pos);
    let by_strength = lead_pos.map(|lead| dictionary.lookup_by_strength(keys, pos, lead));
    let in_key_order = lead_pos.is_none().then(|| {
        let mut missed = [false; 3];
        (0..keys.len()).filter_map(move |at| {
            let key = keys[at];
            if keys[..at].iter().zip(missed).any(|(&earlier, miss)| miss && earlier == key) {
                return None;
            }
            let found = dictionary.lookup(key, pos);
            missed[at] = found.is_none();
            found
        })
    });
    by_strength.into_iter().flatten().chain(in_key_order.into_iter().flatten())
}

fn reads_typed_rows_only(token: &Token) -> bool {
    token.is(pos::PARTICLE.union(pos::AUX_VERB)) || is_hiragana_person_name(token)
}

fn content_key_row<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
    keys: [&str; 3],
) -> Option<EntryRef<'dict>> {
    if reads_typed_rows_only(token) {
        return distinct_keys(keys).find_map(|key| dictionary.lookup_typed(key, &token.pos));
    }
    rows_over_keys(dictionary, token, keys, &token.pos).next()
}

pub fn peek_content_word<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    select_content_row(dictionary, token).0.map(|row| row.entry)
}

pub fn realize_content_word<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    content_word_row(dictionary, token).map(ContentRow::realize)
}

pub fn content_word_row<'dict>(dictionary: &'dict Dictionary, token: &Token) -> Option<ContentRow<'dict>> {
    let (row, path) = select_content_row(dictionary, token);
    trace_content_row(token, path, row.as_ref());
    row
}

fn select_content_row<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> (Option<ContentRow<'dict>>, ContentPath) {
    for (name, early) in EARLY_LOOKUPS {
        if let Some(settled) = early(dictionary, token) {
            return (settled.map(ContentRow::unchosen), ContentPath::Early(name));
        }
    }
    match chosen_sense_row(dictionary, token, &token.pos) {
        Some(row) => (Some(row), ContentPath::ChosenSense),
        None => (
            unchosen_content_word(dictionary, token)
                .map(|entry| gloss_choice::switched(dictionary, token, entry))
                .map(|entry| ContentRow::unchosen(own_error::switched(dictionary, token, entry))),
            ContentPath::Ordinary,
        ),
    }
}

pub(crate) fn unchosen_content_word<'dict>(dictionary: &'dict Dictionary, token: &Token) -> Option<EntryRef<'dict>> {
    let keys = content_lookup_keys(token);
    if let Some(entry) = noun_phrase_entry(dictionary, token, keys) {
        return Some(entry);
    }
    let found = content_key_row(dictionary, token, keys)
        .and_then(|entry| accept_content_entry(entry, &token.surface));
    if let Some(entry) = kana_form_predicate_entry(dictionary, token, found)
        .or_else(|| orth_base_predicate_entry(dictionary, token, found))
    {
        return Some(entry);
    }
    if found.is_some() {
        return found;
    }
    zuru_alternate_entry(dictionary, token)
        .or_else(|| hada_root_entry(dictionary, token, keys))
        .or_else(|| phrase_row_entry(dictionary, token, keys))
}

fn is_gap_content_token(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::ADVERB)
}

pub fn lookup_gap_word<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    if !dictionary.has_gap() || !is_gap_content_token(token) || token.mark.in_longer_word {
        return None;
    }
    content_lookup_keys(token)
        .into_iter()
        .find_map(|key| dictionary.lookup_gap(key, &token.pos))
        .and_then(|entry| accept_content_entry(entry, &token.surface))
}

fn is_unknown_to_base(
    dictionary: &Dictionary,
    token: &Token,
    knows_word: fn(&Dictionary, &str) -> bool,
) -> bool {
    !knows_word(dictionary, token.lemma.as_ref()) && !knows_word(dictionary, token.surface.as_ref())
}

fn is_span_known_to_base(context: &GuardContext<'_>) -> bool {
    *context.span_known.get_or_init(|| {
        !context
            .span
            .iter()
            .any(|token| is_unknown_to_base(context.dictionary, token, context.knows_word))
    })
}

fn is_noun_or_shaped_suffix_headed_span(context: &GuardContext<'_>) -> bool {
    let head = context.last;
    let heads_noun = head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::SUFFIX_NOMINAL);
    (heads_noun || head.is(pos::SUFFIX_ADJECTIVAL_NOUN)) && !head.is(pos::AUX_STEM)
}

fn is_katakana_char(character: char) -> bool {
    ('\u{30A0}'..='\u{30FF}').contains(&character)
}

fn is_same_script_pair(left: char, right: char) -> bool {
    (is_kanji_char(left) && is_kanji_char(right)) || (is_katakana_char(left) && is_katakana_char(right))
}

fn is_word_continuing_neighbor(dictionary: &Dictionary, neighbor: &Token) -> bool {
    let is_affix = neighbor.is(pos::SUFFIX) || neighbor.is(pos::PREFIX);
    if is_affix {
        return !dictionary.has_word(neighbor.lemma.as_ref())
            && !dictionary.has_word(neighbor.surface.as_ref());
    }
    neighbor.is(pos::NOUN) && !neighbor.is(pos::NOUN_NUMERAL)
}

fn shares_script_at_edge(edge: &Token, neighbor: &Token, neighbor_follows: bool) -> bool {
    let (edge_char, neighbor_char) = if neighbor_follows {
        (edge.surface.chars().next_back(), neighbor.surface.chars().next())
    } else {
        (edge.surface.chars().next(), neighbor.surface.chars().next_back())
    };
    edge_char
        .zip(neighbor_char)
        .is_some_and(|(edge_char, neighbor_char)| is_same_script_pair(edge_char, neighbor_char))
}

pub fn span_inside_longer_word(
    dictionary: &Dictionary,
    tokens: &[Token],
    origins: Origins,
    index: usize,
    count: usize,
) -> bool {
    let end = index + count;
    let continues_before = index > 0
        && shares_script_at_edge(&tokens[index], &tokens[index - 1], false)
        && !origins.gap_before(index)
        && is_word_continuing_neighbor(dictionary, &tokens[index - 1]);
    let continues_after = end < tokens.len()
        && shares_script_at_edge(&tokens[end - 1], &tokens[end], true)
        && !origins.gap_before(end)
        && is_word_continuing_neighbor(dictionary, &tokens[end]);
    continues_before || continues_after
}

pub fn lookup_gap_compound_entry<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    surface: &str,
    word_role: WordRole,
    site: SpanSite<'_>,
) -> Option<EntryRef<'dict>> {
    let first = span.first()?;
    let last = span.last()?;
    if !dictionary.has_gap() {
        return None;
    }
    let reject =
        |reason| {
            let at = LookupAt::surface(site);
            log_lookup_reject(dictionary, span, surface, reason, (RowScope::Gap, at))
        };
    let context = GuardContext {
        dictionary,
        span,
        first,
        last,
        word_role,
        span_known: OnceCell::new(),
        knows_word: Dictionary::has_word,
    };
    if let Some(reason) = first_failing_guard(&GAP_BRANCH_CHECKS, &context) {
        reject(reason);
        return None;
    }
    let Some(entry) = dictionary.lookup_gap(surface, &first.pos) else {
        reject(LookupGuard::NoRowForHeadwordPos);
        return None;
    };
    let rejection =
        first_failing_gap_row_guard(&context, &entry)
        .or_else(|| unusable_gloss(&entry, surface, span));
    match rejection {
        Some(reason) => {
            reject(reason);
            None
        }
        None => Some(entry),
    }
}

pub fn orth_base_entry<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    if (token.is(pos::VERB) || token.is(pos::ADJECTIVE))
        && has_kanji_orth_base_form(token)
        && token.orth_base != token.lemma
    {
        return dictionary
            .lookup(&token.orth_base, &token.pos)
            .and_then(|entry| accept_content_entry(entry, &token.surface));
    }
    None
}

pub fn kana_ippai_root_entry<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    if !super::bunsetsu::is_kana_ippai_noun(token) {
        return None;
    }
    dictionary
        .lookup("一杯", "形状詞")
        .and_then(|entry| accept_content_entry(entry, &token.surface))
        .and_then(|entry| gloss_shape::hada_root(entry.korean).map(|stem| entry.with_korean(stem)))
}

fn is_comma_joined_kanji_numeral(token: &Token) -> bool {
    token.surface.contains('、')
        && token
            .surface
            .chars()
            .all(|c| c == '、' || is_kanji_numeral_char(c))
}

pub const PLACEHOLDER_ZERO: char = '〇';
const KANJI_DIGITS: [char; 10] = [
    PLACEHOLDER_ZERO, '一', '二', '三', '四', '五', '六', '七', '八', '九',
];
const KANJI_ZERO_VARIANT: char = '零';
const KANJI_PLACES: [(char, u64); 6] = [
    ('十', 10),
    ('百', 100),
    ('千', 1_000),
    ('万', 10_000),
    ('億', 100_000_000),
    ('兆', 1_000_000_000_000),
];

pub fn kanji_digit_value(c: char) -> Option<u32> {
    let digit = if c == KANJI_ZERO_VARIANT { KANJI_DIGITS[0] } else { c };
    KANJI_DIGITS.iter().zip(0u32..).find_map(|(&kanji, value)| (kanji == digit).then_some(value))
}

pub fn kanji_place_value(c: char) -> Option<u64> {
    KANJI_PLACES.iter().find_map(|&(kanji, value)| (kanji == c).then_some(value))
}

pub fn is_kanji_place_char(c: char) -> bool {
    kanji_place_value(c).is_some()
}

pub fn is_kanji_numeral_char(c: char) -> bool {
    kanji_digit_value(c).is_some() || is_kanji_place_char(c)
}

pub fn is_numeral_char(c: char) -> bool {
    c.is_ascii_digit() || is_kanji_numeral_char(c)
}

pub fn starts_with_kanji_numeral(token: &Token) -> bool {
    let surface = token.surface.as_ref();
    let rest = surface.trim_start_matches(is_kanji_numeral_char);
    !token.mark.placeholder
        && rest.len() < surface.len()
        && (rest.is_empty()
            || is_counter_pos(token)
            || semantic_class::has(rest, SemClass::DurationUnitLemma))
}

pub fn is_kanji_numeral_token(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL) && token.surface.chars().all(is_kanji_numeral_char)
}

fn is_katakana_sokuon_adverb(token: &Token) -> bool {
    token.is(pos::ADVERB)
        && (2..=4).contains(&token.surface.chars().count())
        && token.surface.ends_with('ッ')
        && token.surface.as_ref() != "ボクッ"
        && token.surface.chars().all(|c| matches!(c, 'ァ'..='ヺ' | 'ー' | '~' | '〜'))
}

pub fn has_kanji_orth_base_form(token: &Token) -> bool {
    token.orth_base.chars().next() == token.surface.chars().next()
        && token.orth_base.chars().any(is_kanji_char)
}

fn is_non_nominal_head(token: &Token) -> bool {
    token.is(pos::ADNOMINAL) || token.is(pos::ADVERB) || token.is(pos::INTERJECTION) || token.is(pos::CONJUNCTION)
}

fn is_genitive_noun_phrase(span: &[Token]) -> bool {
    let mut function_words = span
        .iter()
        .enumerate()
        .filter(|(_, token)| token.is(pos::PARTICLE) || token.is(pos::AUX_VERB));
    let (Some((index, genitive)), None) = (function_words.next(), function_words.next()) else {
        return false;
    };
    let noun_at = |position: Option<usize>| {
        position
            .and_then(|position| span.get(position))
            .is_some_and(|token| token.is(pos::NOUN))
    };
    genitive.is(pos::CASE_PARTICLE)
        && genitive.surface.as_ref() == "の"
        && noun_at(Some(0))
        && noun_at(index.checked_sub(1))
        && noun_at(Some(index + 1))
        && noun_at(span.len().checked_sub(1))
}

pub fn is_kanji_char(character: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&character) || matches!(character, '々' | '〆')
}

fn kana_dictionary_form(token: &Token) -> Option<String> {
    if !token.is(pos::VERB)
        || !(token.form.is_stem_irrealis() || token.form.is_stem_continuative())
        || token.surface.chars().any(is_kanji_char)
    {
        return None;
    }
    let surface = token.surface.as_ref();
    if token.conjugation_type.is(ctype::MODERN_ICHIDAN)
    {
        return Some(format!("{surface}る"));
    }
    let ending = match token.conjugation_type.godan_row()? {
        "カ行" => 'く',
        "ガ行" => 'ぐ',
        "サ行" => 'す',
        "タ行" => 'つ',
        "ナ行" => 'ぬ',
        "バ行" => 'ぶ',
        "マ行" => 'む',
        "ラ行" => 'る',
        "ワア行" => 'う',
        _ => return None,
    };
    let mut chars = surface.chars();
    chars.next_back()?;
    Some(format!("{}{ending}", chars.as_str()))
}

fn orthographic_base(surface: &str, lemma: &str) -> Option<String> {
    let surface_kanji: String = surface.chars().take_while(|&c| is_kanji_char(c)).collect();
    if surface_kanji.is_empty() {
        return None;
    }
    let lemma_kanji: String = lemma.chars().take_while(|&c| is_kanji_char(c)).collect();
    let rest_written_in_kana = lemma_kanji.starts_with(&surface_kanji);
    if lemma_kanji.is_empty() || rest_written_in_kana {
        return None;
    }
    let okurigana = &lemma[lemma_kanji.len()..];
    if okurigana.is_empty() || okurigana.chars().any(is_kanji_char) {
        return None;
    }
    Some(format!("{surface_kanji}{okurigana}"))
}

pub struct CollocationHeadKeys<'k> {
    pub adverbials: &'k [Token],
    surface: &'k str,
    lemma: &'k str,
    bare_surface: &'k str,
    bare_lemma: &'k str,
}

impl<'k> CollocationHeadKeys<'k> {
    pub fn lemma(&self) -> &'k str {
        self.lemma
    }

    pub fn nouns(&self) -> [&'k str; 4] {
        [self.surface, self.lemma, self.bare_surface, self.bare_lemma]
    }
}

pub struct CollocationNounKeys<'t> {
    nouns: &'t [Token],
    surface: String,
    lemma: String,
}

impl<'t> CollocationNounKeys<'t> {
    pub fn new(nouns: &'t [Token]) -> Self {
        Self {
            nouns,
            surface: joined_surface(nouns).into_owned(),
            lemma: joined_field(nouns, Token::lemma_base),
        }
    }

    pub fn heads(&self) -> impl Iterator<Item = CollocationHeadKeys<'_>> {
        let adverbial_prefix = self
            .nouns
            .iter()
            .take_while(|token| token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
            .count();
        let mut skipped = (0, 0);
        (0..self.nouns.len().min(adverbial_prefix + 1)).map(move |head_start| {
            let (adverbials, head) = self.nouns.split_at(head_start);
            let (surface, lemma) = (&self.surface[skipped.0..], &self.lemma[skipped.1..]);
            skipped.0 += head[0].surface.len();
            skipped.1 += head[0].lemma_base().len();
            let (bare_surface, bare_lemma) = match head {
                [prefix, rest @ ..] if prefix.is_go_prefix() && !rest.is_empty() => {
                    (&surface[prefix.surface.len()..], &lemma[prefix.lemma_base().len()..])
                }
                _ => ("", ""),
            };
            CollocationHeadKeys { adverbials, surface, lemma, bare_surface, bare_lemma }
        })
    }
}

pub struct CollocationVerbKeys<'t> {
    lemma: &'t str,
    orthographic: String,
}

impl<'t> CollocationVerbKeys<'t> {
    pub fn new(verb: &'t Token) -> Self {
        let lemma = verb.lemma_before_choice();
        let orthographic = if verb.surface.chars().any(is_kanji_char) {
            orthographic_base(&verb.surface, lemma).unwrap_or_default()
        } else if crate::symbol_table::untagged_of(lemma) == lemma {
            verb.orth_base.to_string()
        } else {
            String::new()
        };
        Self { lemma, orthographic }
    }

    pub fn lookup(&self) -> [&str; 3] {
        [self.lemma, crate::lemma::without_gloss_of(self.lemma), &self.orthographic]
    }
}

pub fn plain_compound_aux(content: &[Token]) -> Option<&Token> {
    match content {
        [verb, aux]
            if verb.is(pos::VERB)
                && verb.form.is_stem_continuative()
                && aux.is(pos::VERB_NON_INDEPENDENT)
                && !aux.is_sugi_aux_verb()
                && !aux.is_lemma(pos::VERB_NON_INDEPENDENT, "出す")
                && is_plain_compound_aux_lemma(aux.lemma_base()) =>
        {
            Some(aux)
        }
        _ => None,
    }
}

pub fn collocation_verb_index(tokens: &[Token], segment: &Bunsetsu) -> Option<usize> {
    let offset = match segment.content(tokens) {
        [_verb] => 0,
        [prefix, _verb, aux]
            if prefix.is_go_prefix()
                && aux.is(pos::VERB_NON_INDEPENDENT)
                && semantic_class::has_exact_lemma(aux, SemClass::SuruAuxLemma) =>
        {
            1
        }
        [_verb, _sugi]
            if segment.own_op()
                == Some(crate::transfer::construction::ConstructionOp::SugiNominal {
                    verb_origin: true,
                }) =>
        {
            0
        }
        [verb, sugi] if sugi.is_sugi_aux_verb() && verb.form.is_stem_continuative() => 0,
        [verb, nasaru] if crate::transfer::bunsetsu::is_nasaru_after_renyou(verb, nasaru) => 0,
        content if plain_compound_aux(content).is_some() => 0,
        _ => return None,
    };
    Some(segment.content.start + offset)
}

pub fn object_collocation<'dict>(
    dictionary: &'dict Dictionary,
    object: &[Token],
    verb: &Token,
) -> Option<CollocationHit<'dict>> {
    let verb_keys = CollocationVerbKeys::new(verb);
    let verbs = verb_keys.lookup();
    CollocationNounKeys::new(object)
        .heads()
        .find_map(|head| dictionary.collocation(&head.nouns(), "を", &verbs, CollocCondSet::NONE))
}

pub fn accept_content_entry<'dict>(
    entry: EntryRef<'dict>,
    surface: &str,
) -> Option<EntryRef<'dict>> {
    content_rejection(&entry, surface).is_none().then_some(entry)
}

type ContentCheck = (LookupGuard, fn(&EntryRef<'_>, &str) -> bool);

const CONTENT_CHECKS: [ContentCheck; 4] = [
    (LookupGuard::ContentEmptyGloss, |entry, _| entry.shape.has(GlossShape::EMPTY)),
    (LookupGuard::ContentPunctGloss, |entry, _| entry.shape.has(GlossShape::PUNCT)),
    (LookupGuard::ContentPunctSurface, |_, surface| contains_punctuation(surface)),
    (LookupGuard::ContentDigitNotInSource, |entry, surface| {
        introduces_digit_not_in_source(surface, entry.korean)
    }),
];

const NO_HANGUL_JAMO_CHECK: ContentCheck =
    (LookupGuard::NoHangulJamo, |entry, _| !entry.shape.has(GlossShape::HANGUL_JAMO));

fn content_rejection(entry: &EntryRef<'_>, surface: &str) -> Option<LookupGuard> {
    CONTENT_CHECKS.iter().find(|(_, fails)| fails(entry, surface)).map(|&(guard, _)| guard)
}

pub fn renyou_noun_entry<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
) -> Option<EntryRef<'dict>> {
    let is_renyou_form = token.form.is_stem_continuative()
        || (token.form.is_stem_irrealis()
            && token.conjugation_type.is(ctype::MODERN_ICHIDAN));
    if !token.is(pos::VERB_GENERAL) || !is_renyou_form {
        return None;
    }
    let entry = dictionary.lookup(token.surface.as_ref(), "名詞-普通名詞-一般")?;
    if entry.shape.has(GlossShape::EMPTY)
        || entry.shape.has(GlossShape::PREDICATE)
        || !entry.shape.has(GlossShape::HANGUL_JAMO)
        || entry.shape.has(GlossShape::PUNCT)
    {
        return None;
    }
    Some(entry)
}

const FOCUS_SKIP_LIMIT: usize = 8;

fn purpose_motion_after_foci(tokens: &[Token], mut index: usize) -> bool {
    for _ in 0..FOCUS_SKIP_LIMIT {
        let Some(token) = tokens.get(index) else {
            return false;
        };
        if token.surface.as_ref() == "で"
            && (token.is(pos::PARTICLE) || token.is_da_aux())
            && tokens
                .get(index + 1)
                .is_some_and(|mo| mo.is_surface(pos::BINDING_PARTICLE, "も"))
        {
            index += 2;
        } else if token.is(pos::BINDING_PARTICLE) || token.is(pos::ADVERBIAL_PARTICLE) || token.is(pos::ADVERB)
        {
            index += 1;
        } else {
            return is_move_verb(token) || token.is_lemma(pos::VERB, "出で立つ");
        }
    }
    false
}

fn renyou_noun_before_ni_without_purpose(tokens: &[Token], index: usize) -> bool {
    let continues_with_content = tokens.get(index + 2).is_some_and(|after| {
        [pos::VERB, pos::NOUN, pos::PRONOUN, pos::ADNOMINAL, pos::ADJECTIVE, pos::ADVERB]
            .iter()
            .any(|&class| after.is(class))
    });
    let honorific_prefix_before = index
        .checked_sub(1)
        .and_then(|i| tokens.get(i))
        .is_some_and(|previous| {
            semantic_class::has_sym(previous.surface.sym(), SemClass::HonorificPrefixSurface)
        });
    let repeats_same_verb = tokens
        .get(index + 2)
        .is_some_and(|after| after.is(pos::VERB) && after.lemma == tokens[index].lemma);
    continues_with_content
        && !honorific_prefix_before
        && !repeats_same_verb
        && tokens.get(index + 1).is_some_and(|ni| ni.is_surface(pos::CASE_PARTICLE, "に"))
        && !tokens[index + 2..]
            .iter()
            .take_while(|token| !token.is(pos::COMMA) && !token.is(pos::PERIOD))
            .any(|token| token.is(pos::VERB) && (takes_purpose_ni(token) || token.lemma.as_ref() == "連れる"))
}

pub fn renyou_noun_in_context(
    dictionary: &Dictionary,
    tokens: &[Token],
    index: usize,
) -> bool {
    let Some(token) = tokens.get(index) else {
        return false;
    };
    if renyou_noun_entry(dictionary, token).is_none() {
        return false;
    }
    if !follows_object_particle(tokens, index) && nominal_tail_follows(dictionary, tokens, index) {
        return true;
    }
    !verb_continues_after(tokens, index) && adnominal_precedes(tokens, index)
}

fn token_before(tokens: &[Token], index: usize) -> Option<&Token> {
    index.checked_sub(1).and_then(|before| tokens.get(before))
}

fn follows_object_particle(tokens: &[Token], index: usize) -> bool {
    token_before(tokens, index).is_some_and(|previous| previous.is_surface(pos::CASE_PARTICLE, "を"))
}

fn nominal_tail_follows(dictionary: &Dictionary, tokens: &[Token], index: usize) -> bool {
    let Some(next) = tokens.get(index + 1) else {
        return false;
    };
    let after = tokens.get(index + 2);
    let surface = next.surface.as_ref();
    if semantic_class::has(surface, SemClass::LexDaDesuArm) {
        return next.is_da_or_desu_aux();
    }
    if semantic_class::has(surface, SemClass::DeshouBase) {
        return next.is(pos::AUX_VERB)
            && next.has_desu_lemma()
            && after.is_none_or(|after| after.is(pos::SUPPLEMENTARY_SYMBOL) || after.is(pos::FINAL_PARTICLE));
    }
    if semantic_class::has(surface, SemClass::MoWaSurface) {
        return next.is(pos::BINDING_PARTICLE) && !after.is_some_and(|after| after.lemma.as_ref() == "為る");
    }
    if semantic_class::has(surface, SemClass::LexGaWoNoArm) {
        return next.is(pos::CASE_PARTICLE);
    }
    match surface {
        "と" => next.is(pos::CASE_PARTICLE) && listed_by_to(dictionary, tokens, index),
        "に" => {
            renyou_noun_before_ni_without_purpose(tokens, index)
                || (next.is(pos::CASE_PARTICLE) && second_of_to_pair_before_ni(dictionary, tokens, index))
        }
        "で" => {
            next.is_da_aux()
                && after.is_some_and(|after| {
                    after.is_ha_or_mo()
                        || after.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                        || after.is_nai_adjective()
                })
        }
        _ => false,
    }
}

fn listed_by_to(dictionary: &Dictionary, tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    token.form.is_stem_continuative()
        && token.surface.chars().any(is_unified_kanji)
        && !is_counted_repeat(tokens, index)
        && tokens.get(index + 2).is_some_and(|head| {
            head.is_noun_or_pronoun()
                || head.is(pos::ADNOMINAL)
                || head.is(pos::PREFIX)
                || (renyou_noun_entry(dictionary, head).is_some()
                    && tokens.get(index + 3).is_some_and(|tail| {
                        tail.is(pos::CASE_PARTICLE) || tail.is(pos::BINDING_PARTICLE) || tail.is(pos::AUX_VERB)
                    }))
        })
}

const COUNTED_REPEAT_REACH: usize = 8;

fn is_counted_repeat(tokens: &[Token], index: usize) -> bool {
    token_before(tokens, index).is_some_and(|number| {
        number.is(pos::NOUN_NUMERAL)
            && tokens[index.saturating_sub(COUNTED_REPEAT_REACH)..index - 1]
                .windows(2)
                .any(|pair| pair[0].surface == number.surface && pair[1].surface == tokens[index].surface)
    })
}

fn second_of_to_pair_before_ni(dictionary: &Dictionary, tokens: &[Token], index: usize) -> bool {
    index >= 2
        && !purpose_motion_after_foci(tokens, index + 2)
        && tokens
            .get(index + 2)
            .is_some_and(|after| !after.is(pos::SUPPLEMENTARY_SYMBOL) && !after.is(pos::SYMBOL))
        && tokens[index - 1].is_surface(pos::CASE_PARTICLE, "と")
        && (tokens[index - 2].is_noun_or_pronoun()
            || renyou_noun_entry(dictionary, &tokens[index - 2]).is_some())
}

fn verb_continues_after(tokens: &[Token], index: usize) -> bool {
    tokens.get(index + 1).is_some_and(|next| {
        next.is(pos::AUX_VERB)
            || next.is(pos::CONJUNCTIVE_PARTICLE)
            || next.is(pos::ADVERBIAL_PARTICLE)
            || next.is(pos::SUFFIX)
            || next.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
            || next.is(pos::VERB_NON_INDEPENDENT)
            || next.is(pos::ADJECTIVE_NON_INDEPENDENT)
    })
}

fn adnominal_precedes(tokens: &[Token], index: usize) -> bool {
    let Some(previous) = token_before(tokens, index) else {
        return false;
    };
    let ni_follows = tokens.get(index + 1).is_some_and(|next| next.is_surface(pos::CASE_PARTICLE, "に"));
    if !ni_follows && (previous.is(pos::ADNOMINAL) || previous.is_surface(pos::CASE_PARTICLE, "の")) {
        return true;
    }
    previous.is_surface(pos::AUX_VERB, "な")
        && index
            .checked_sub(2)
            .and_then(|i| tokens.get(i))
            .is_some_and(|head| head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE))
}

const KATA_SUFFIX_LEMMA: &str = "方";
const DEFAULT_KATA_NOUN: &str = "법";
const PLACE_SUFFIX_LEMMA: &str = "所";
const PLACE_NOUN: &str = "곳";
const INTRANSITIVE_KATA_NOUN: &str = "방식";

#[derive(Clone, Copy)]
pub enum HostedAdnominal {
    Present,
    Prospective,
}

#[derive(Clone, Copy)]
pub struct HostedNoun<'a> {
    pub noun: &'a str,
    pub adnominal: HostedAdnominal,
}

pub fn hosted_noun_of(suffix: &Token) -> Option<HostedNoun<'_>> {
    let base = suffix.lemma_base_untagged();
    if suffix.is(pos::SUFFIX_NOMINAL_GENERAL) && base == KATA_SUFFIX_LEMMA {
        let noun = suffix.lemma.sense_tail().strip_prefix(TAG_SEPARATOR);
        return Some(HostedNoun {
            noun: noun.unwrap_or(DEFAULT_KATA_NOUN),
            adnominal: HostedAdnominal::Present,
        });
    }
    let names_place = suffix.is(pos::SUFFIX_NOMINAL_GENERAL)
        || suffix.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE);
    (names_place && base == PLACE_SUFFIX_LEMMA)
        .then_some(HostedNoun { noun: PLACE_NOUN, adnominal: HostedAdnominal::Prospective })
}

pub fn hosted_noun_after<'t>(host: &Token, suffix: &'t Token) -> Option<HostedNoun<'t>> {
    let hosted = hosted_noun_of(suffix)?;
    let is_manner_unmarked = matches!(hosted.adnominal, HostedAdnominal::Present)
        && suffix.lemma.sense_tail().is_empty();
    let is_intransitive = if is_renyou_verb_head(host) {
        is_intransitive_verb(host.lemma_base())
    } else {
        verb_bases_of_renyou(host.surface.as_ref()).iter().any(|base| is_intransitive_verb(base))
    };
    Some(if is_manner_unmarked && is_intransitive {
        HostedNoun { noun: INTRANSITIVE_KATA_NOUN, ..hosted }
    } else {
        hosted
    })
}

pub fn is_renyou_host_of_noun(token: &Token, next: Option<&Token>) -> bool {
    is_renyou_verb_head(token) && next.and_then(hosted_noun_of).is_some()
}

const DERIVED_NOUN_POS: &str = "名詞-普通名詞-一般";

fn is_derived_noun_span(span: &[Token]) -> bool {
    matches!(span, [verb, suffix] if is_renyou_verb_head(verb) && suffix.is(pos::SUFFIX_NOMINAL))
}

const PREFIXED_NOMINAL_POS: &str = "名詞-普通名詞-一般";
pub(crate) const PREFIXED_SHAPED_POS: &str = "形状詞-一般";

pub(crate) fn joined_field(span: &[Token], field: impl Fn(&Token) -> &str) -> String {
    span.iter().map(field).collect()
}

#[derive(Clone, Copy)]
pub enum PrefixedHeadReading {
    ShapedByCopula,
    ByTags,
}

impl PrefixedHeadReading {
    fn reads_shaped(self, span: &[Token]) -> bool {
        match self {
            Self::ShapedByCopula => true,
            Self::ByTags => span.last().is_some_and(|head| head.is(pos::ADJECTIVAL_NOUN)),
        }
    }
}

fn headword_pos(span: &[Token]) -> &str {
    match span {
        _ if is_derived_noun_span(span) => DERIVED_NOUN_POS,
        [first, .., head] if first.is(pos::PREFIX) && head.is(pos::NOUN) => &head.pos,
        [first, ..] if first.is(pos::PREFIX) => PREFIXED_NOMINAL_POS,
        [first, ..] => &first.pos,
        [] => "",
    }
}

const ADJECTIVAL_RUN_NOUN_POS: &str = DERIVED_NOUN_POS;

fn is_adjectival_noun_run(span: &[Token]) -> bool {
    span.len() >= 2 && span.iter().all(|token| token.is(pos::ADJECTIVAL_NOUN_LIKE))
}

fn word_row_positions(span: &[Token]) -> impl Iterator<Item = &str> {
    let run_noun = is_adjectival_noun_run(span).then_some(ADJECTIVAL_RUN_NOUN_POS);
    std::iter::once(headword_pos(span)).chain(run_noun)
}

fn is_prefixed_span(span: &[Token]) -> bool {
    matches!(span, [first, .., head] if first.is(pos::PREFIX) && !head.is(pos::PREFIX))
}

fn has_phrase_row(dictionary: &Dictionary, span: &[Token]) -> bool {
    lookup_compound_entry(dictionary, span, WordRole::Barred).is_some()
}

pub fn prefixed_shaped_entry<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    head_reading: PrefixedHeadReading,
) -> Option<EntryRef<'dict>> {
    if !is_prefixed_span(span) || has_phrase_row(dictionary, span) {
        return None;
    }
    let surface = joined_surface(span);
    let mecab_reads_shaped = head_reading.reads_shaped(span);
    if !mecab_reads_shaped && dictionary.lookup(&surface, headword_pos(span)).is_some() {
        return None;
    }
    let entry = dictionary.lookup_typed(&surface, PREFIXED_SHAPED_POS)?;
    accept_content_entry(entry, &surface).filter(|entry| entry.shape.has(GlossShape::PREDICATE))
}

pub fn joined_hada_adjective(dictionary: &Dictionary, span: &[Token]) -> bool {
    let [first, _, ..] = span else {
        return false;
    };
    if first.is_go_prefix() {
        return false;
    }
    let surface = joined_surface(span);
    lookup_compound_entry(dictionary, span, WordRole::Open)
        .is_some_and(|entry| hada_verb::is_basic_hada_adjective(entry.korean, &surface))
}

fn is_renyou_verb_head(token: &Token) -> bool {
    token.form.is_stem_continuative()
        && (token.is(pos::VERB_GENERAL)
            || (token.is(pos::VERB_NON_INDEPENDENT)
                && !semantic_class::has_untagged(&token.lemma, SemClass::LexSuruIruLemma)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RenyouSuffix {
    Shidai,
    Hodai,
    Chuu,
    Machigai,
    Sama,
    Jouzu,
    Heta,
    Son,
    Ai,
    FreshState,
    FreshThing,
    Mutual,
    Excessive,
    Role,
}

const FRESH_THING_LEMMA: &str = "立て_것";

fn renyou_suffix_by_lemma(suffix: &Token) -> Option<RenyouSuffix> {
    match suffix.lemma.as_ref() {
        "立て" => Some(RenyouSuffix::FreshState),
        FRESH_THING_LEMMA => Some(RenyouSuffix::FreshThing),
        "捲り" => Some(RenyouSuffix::Excessive),
        _ => None,
    }
}

pub fn shidai_is_as_soon_as(after: Option<&Token>) -> bool {
    after.is_some_and(|after| {
        after.is(pos::COMMA)
            || !(after.is(pos::AUX_VERB) || after.is(pos::PARTICLE) || after.is(pos::SUPPLEMENTARY_SYMBOL))
    })
}

pub fn renyou_suffix(token: &Token, next: Option<&Token>) -> Option<RenyouSuffix> {
    let next = next?;
    if !is_renyou_verb_head(token) {
        return None;
    }
    let is_noun = next.is(pos::NOUN_COMMON);
    let short_kana = token.surface.chars().count() <= 2
        && token.surface.chars().all(|c| ('\u{3040}'..='\u{30FF}').contains(&c));
    match next.surface.as_ref() {
        "次第" if is_noun || next.is(pos::SUFFIX_NOMINAL) => Some(RenyouSuffix::Shidai),
        "放題" if is_noun => Some(RenyouSuffix::Hodai),
        "中" if (is_noun || next.is(pos::SUFFIX_NOMINAL)) && !short_kana => Some(RenyouSuffix::Chuu),
        "間違い" if is_noun => Some(RenyouSuffix::Machigai),
        "様" if next.is(pos::SUFFIX_NOMINAL) && !short_kana => Some(RenyouSuffix::Sama),
        "ぶり" | "っぷり" if next.is(pos::SUFFIX_NOMINAL) => Some(RenyouSuffix::Sama),
        "上手" if is_noun => Some(RenyouSuffix::Jouzu),
        "下手" if is_noun => Some(RenyouSuffix::Heta),
        "損" if is_noun => Some(RenyouSuffix::Son),
        "合い" if next.is(pos::SUFFIX_NOMINAL) => Some(RenyouSuffix::Ai),
        "役" | "魔" | "係" if is_noun || next.is(pos::SUFFIX_NOMINAL) => Some(RenyouSuffix::Role),
        "っこ" if next.is(pos::SUFFIX_NOMINAL) => {
            (!short_kana && token.lemma.as_ref() != "甘える").then_some(RenyouSuffix::Mutual)
        }
        _ if next.is(pos::SUFFIX_NOMINAL) => renyou_suffix_by_lemma(next),
        _ => None,
    }
}

pub fn lookup_compound_entry<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    word_role: WordRole,
) -> Option<EntryRef<'dict>> {
    lookup_compound_entry_at(dictionary, span, word_role, SpanSite::UNLOCATED)
}

pub fn lookup_compound_entry_at<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    word_role: WordRole,
    site: SpanSite<'_>,
) -> Option<EntryRef<'dict>> {
    if span.last()?.is(pos::PREFIX) {
        if rule_log::enabled() {
            let surface = joined_surface(span);
            let guard = LookupGuard::PrefixTail;
            let at = LookupAt::surface(site);
            log_lookup_reject(dictionary, span, &surface, guard, (RowScope::Any, at));
        }
        return None;
    }
    let surface = joined_surface(span);
    let found =
        lookup_compound_entry_with_surface(dictionary, span, &surface, word_role, site)
            .map(|entry| (CompoundPath::Surface, entry))
            .or_else(|| {
                lookup_lemma_phrase_entry(dictionary, span, word_role, site)
                    .map(|entry| (CompoundPath::LemmaPhrase, entry))
            })
            .or_else(|| {
                lookup_gap_compound_entry(dictionary, span, &surface, word_role, site)
                    .map(|entry| (CompoundPath::Gap, entry))
            });
    trace_compound_hit(span, (&surface, site), found.as_ref());
    found.map(|(_, entry)| entry)
}

const ADJECTIVE_ROW_POS: &str = "形容詞";

pub fn has_adjective_row_for_span(dictionary: &Dictionary, span: &[Token]) -> bool {
    let Some((closing, leading)) = span.split_last() else {
        return false;
    };
    let leading = joined_surface(leading);
    let written: &str = closing.surface.as_ref();
    let reading = kana_to_hiragana(&closing.kana);
    [written, reading.as_str(), closing.lemma_base_untagged(), closing.orth_base.as_ref()]
        .into_iter()
        .filter(|spelling| !spelling.is_empty())
        .any(|spelling| {
            dictionary.has_exact_pos_entry(&format!("{leading}{spelling}"), ADJECTIVE_ROW_POS)
        })
}

fn is_lemma_phrase_token(token: &Token) -> bool {
    token.is_noun_or_pronoun()
        || token.is(pos::ADVERB)
        || token.is(pos::PARTICLE)
        || token.is(pos::SUFFIX)
}

fn is_reading_key_char(character: char) -> bool {
    is_kana_char(character) || character == 'ー'
}

fn adverb_reading_key(token: &Token) -> Option<String> {
    let reading = kana_to_hiragana(&token.kana);
    (token.surface.chars().any(is_kanji_char)
        && !reading.is_empty()
        && reading.chars().all(is_reading_key_char))
    .then_some(reading)
}

pub(crate) fn compound_phrase_key(token: &Token) -> Cow<'_, str> {
    let surface = token.surface.as_ref();
    if token.is(pos::ADVERB) {
        return adverb_reading_key(token).map_or(Cow::Borrowed(surface), Cow::Owned);
    }
    let base = token.lemma_base_untagged();
    if token.is_noun_or_pronoun() && base != surface && base.chars().any(is_kanji_char) {
        Cow::Borrowed(base)
    } else {
        Cow::Borrowed(surface)
    }
}

pub(crate) fn row_reachable_len<'token>(
    dictionary: &Dictionary,
    tokens: impl Iterator<Item = &'token Token>,
) -> usize {
    let longest_key_chars = dictionary.longest_key_chars();
    tokens
        .scan(0, |shortest_key_chars, token| {
            let surface_chars = token.surface.chars().count();
            *shortest_key_chars += surface_chars.min(compound_phrase_key(token).chars().count());
            Some(*shortest_key_chars)
        })
        .take_while(|&shortest_key_chars| shortest_key_chars <= longest_key_chars)
        .count()
}

fn lemma_phrase_keys_differ(span: &[Token]) -> bool {
    span.iter().all(is_lemma_phrase_token)
        && span.iter().any(|token| compound_phrase_key(token) != token.surface.as_ref())
}

pub fn lemma_phrase_span_lengths(dictionary: &Dictionary, span: &[Token]) -> u32 {
    lemma_phrase_token_span_lengths(dictionary, span.iter())
}

pub fn lemma_phrase_token_span_lengths<'token, I>(dictionary: &Dictionary, tokens: I) -> u32
where
    I: Iterator<Item = &'token Token> + Clone,
{
    let keyed = tokens.take_while(|token| is_lemma_phrase_token(token));
    if keyed.clone().any(|token| compound_phrase_key(token) != token.surface.as_ref()) {
        let keys: Vec<Cow<str>> = keyed.map(compound_phrase_key).collect();
        dictionary.phrase_span_lengths(keys.iter().map(|key| &**key))
    } else {
        0
    }
}

fn respells_in_okurigana(token: &Token) -> bool {
    let surface = token.surface.as_ref();
    let key = compound_phrase_key(token);
    let kanji = |character: &char| is_kanji_char(*character);
    let sense_assigned = token.lemma_base() != token.lemma_base_untagged();
    surface == key
        || !sense_assigned
            && surface.chars().any(is_kanji_char)
            && surface.chars().chain(key.chars()).all(|c| is_kanji_char(c) || is_kana_char(c))
            && surface.chars().filter(kanji).eq(key.chars().filter(kanji))
}

pub fn lookup_lemma_phrase_entry<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    word_role: WordRole,
    site: SpanSite<'_>,
) -> Option<EntryRef<'dict>> {
    if !lemma_phrase_keys_differ(span) {
        return None;
    }
    let key: String = span.iter().map(compound_phrase_key).collect();
    let at = LookupAt { site, path: LookupPath::LemmaPhrase };
    let same_words = span.iter().all(respells_in_okurigana);
    let role = if same_words { word_role } else { WordRole::Barred };
    lookup_on_path(dictionary, span, (&key, role), at)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum LookupGuard {
    EuphonicRenyou,
    AuxNotTrailing,
    WordEntryNotAllowed,
    NonNominalHead,
    ParticleOrAuxSpan,
    VerbNotContinuative,
    LastVerbNotAllowed,
    ListedNameWithHonorific,
    PrefixTail,
    VerbAppearance,
    PlacePhrase,
    PhraseNotPreferred,
    NoRowForHeadwordPos,
    ContentEmptyGloss,
    ContentPunctGloss,
    ContentPunctSurface,
    ContentDigitNotInSource,
    NoHangulJamo,
    KnownPartsUnattested,
    KnownPartsHeadNotNounOrShapedSuffix,
    PersonNameReadingMismatch,
}

impl LookupGuard {
    pub fn is_hard(self) -> bool {
        match self {
            Self::WordEntryNotAllowed
            | Self::NonNominalHead
            | Self::ParticleOrAuxSpan
            | Self::PhraseNotPreferred
            | Self::NoRowForHeadwordPos => false,
            Self::EuphonicRenyou
            | Self::AuxNotTrailing
            | Self::VerbNotContinuative
            | Self::LastVerbNotAllowed
            | Self::ListedNameWithHonorific
            | Self::PrefixTail
            | Self::VerbAppearance
            | Self::PlacePhrase
            | Self::ContentEmptyGloss
            | Self::ContentPunctGloss
            | Self::ContentPunctSurface
            | Self::ContentDigitNotInSource
            | Self::NoHangulJamo
            | Self::KnownPartsUnattested
            | Self::KnownPartsHeadNotNounOrShapedSuffix
            | Self::PersonNameReadingMismatch => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum RowScope {
    Any,
    Phrase,
    Word,
    Gap,
}

impl RowScope {
    fn admits(self, row: &SurfaceRow) -> bool {
        match self {
            Self::Any => true,
            Self::Phrase => row.pos == PHRASE_POS,
            Self::Word => row.pos != PHRASE_POS,
            Self::Gap => row.layer == RowLayer::Gap,
        }
    }
}

fn contains_particle_or_aux(span: &[Token]) -> bool {
    is_verb_with_aux_stem(span) || span.iter().any(|token| token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
}

fn is_verb_with_aux_stem(span: &[Token]) -> bool {
    matches!(span, [verb, stem] if verb.is(pos::VERB) && stem.is(pos::AUX_STEM))
}

fn word_path_excluded(first: &Token, span: &[Token]) -> bool {
    is_non_nominal_head(first) || contains_particle_or_aux(span)
}

fn no_euphonic_renyou(span: &[Token]) -> bool {
    !span.iter().any(|token| {
        matches!(
            token.form,
            CForm::CONTINUATIVE_SOKUONBIN | CForm::CONTINUATIVE_I_ONBIN | CForm::CONTINUATIVE_HATSUONBIN
        ) && !token.is(pos::VERB_NON_INDEPENDENT)
            && token.surface.as_ref() != "いらっしゃい"
            && !(token.is(pos::ADJECTIVE)
                && semantic_class::has_sym(token.surface.sym(), SemClass::YokattaStemSurface))
    })
}

fn aux_trailing_only(span: &[Token], last: &Token) -> bool {
    match span.iter().rposition(|token| !token.is(pos::AUX_VERB)) {
        Some(last_content_index) => span[..last_content_index]
            .iter()
            .enumerate()
            .all(|(position, token)| {
                !token.is(pos::AUX_VERB)
                    || (token.is_lemma(pos::AUX_VERB, "ない")
                        && token.form.is_plain(JaForm::Adnominal)
                        && span[position + 1].is(pos::NOUN)
                        && last.is(pos::NOUN))
                    || token.conjugation_type.is(ctype::CLASSICAL_AUX_RI)
                    || (token.is_lemma(pos::AUX_VERB, "ず")
                        && (token.form.is_plain(JaForm::Continuative) || token.form.function.ends_clause()))
                    || token.is_masu()
                    || (token.is_ta_aux()
                        && token.form.is_plain(JaForm::Terminal)
                        && span[last_content_index].is(pos::FINAL_PARTICLE))
                    || (token.is_lemma(pos::AUX_VERB, "てる") && token.surface.as_ref() == "てろ")
                    || (token.is_desu_aux()
                        && semantic_class::has_sym(token.surface.sym(), SemClass::LexDesuSurface))
                    || (token.is_lemma(pos::AUX_VERB, "せる")
                        && token.form.is_plain(JaForm::Continuative))
                    || (token.is_da_aux()
                        && semantic_class::has_sym(
                            token.surface.sym(),
                            SemClass::NaDaSurface))
            }),
        None => true,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum WordRole {
    Barred,
    Open,
    VerbalNoun,
}

impl WordRole {
    pub fn is_allowed(self) -> bool {
        self != Self::Barred
    }
}

pub fn word_role(span: &[Token], following: Option<&Token>) -> WordRole {
    if following.is_some_and(|next| closes_as_noun(span, next)) {
        return WordRole::VerbalNoun;
    }
    let ends_in_predicate =
        span.last().is_some_and(|last| last.is(pos::VERB) || last.is(pos::ADJECTIVE));
    let next_continues = following.is_some_and(|next| {
        next.is(pos::AUX_VERB) || next.is(pos::VERB_NON_INDEPENDENT) || next.is_te_de()
    });
    if ends_in_predicate && next_continues { WordRole::Barred } else { WordRole::Open }
}

fn closes_as_noun(span: &[Token], next: &Token) -> bool {
    let takes_noun = next.is(pos::CASE_PARTICLE) && !matches!(next.surface.as_ref(), "に" | "と")
        || next.is_da_or_desu_aux();
    match span {
        [first, .., negated, zu] if zu.is_lemma(pos::AUX_VERB, "ず") => {
            first.is(pos::NOUN)
                && negated.is(pos::VERB)
                && !contains_particle_or_aux(&span[..span.len() - 1])
                && (takes_noun || next.is_surface(pos::CASE_PARTICLE, "に"))
        }
        [.., last] => {
            takes_noun
                && last.is(pos::VERB)
                && verbs_all_renyou_general(span)
                && !contains_particle_or_aux(span)
        }
        [] => false,
    }
}

struct GuardContext<'a> {
    dictionary: &'a Dictionary,
    span: &'a [Token],
    first: &'a Token,
    last: &'a Token,
    word_role: WordRole,
    span_known: OnceCell<bool>,
    knows_word: fn(&Dictionary, &str) -> bool,
}

impl GuardContext<'_> {
    fn is_verbal_noun(&self) -> bool {
        self.word_role == WordRole::VerbalNoun
    }
}

type GuardCheck = (LookupGuard, fn(&GuardContext<'_>) -> bool);
type GapRowCheck = (LookupGuard, fn(&GuardContext<'_>, &EntryRef<'_>) -> bool);

const PREFIX_TAIL_CHECK: GuardCheck =
    (LookupGuard::PrefixTail, |context| context.last.is(pos::PREFIX));

fn is_kana_verb_appearance(span: &[Token]) -> bool {
    matches!(span, [verb, sou, ..] if is_light_verb(verb) && sou.is_appearance_sou())
        && span.iter().all(|token| token.surface.chars().all(is_kana_char))
}

fn is_light_verb(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT) || token.is(pos::VERB) && token.lemma_base_untagged() == "為る"
}

const VERB_APPEARANCE_CHECK: GuardCheck =
    (LookupGuard::VerbAppearance, |context| is_kana_verb_appearance(context.span));

const SPAN_CHECKS: [GuardCheck; 2] = [PREFIX_TAIL_CHECK, VERB_APPEARANCE_CHECK];

const PHRASE_BRANCH_CHECKS: [GuardCheck; 2] = [
    (LookupGuard::EuphonicRenyou, |context| !no_euphonic_renyou(context.span)),
    (LookupGuard::AuxNotTrailing, |context| !aux_trailing_only(context.span, context.last)),
];

fn is_listed_name_with_honorific(span: &[Token]) -> bool {
    let [name, honorific] = span else { return false };
    name.is(pos::NOUN_PROPER_PERSON)
        && honorific.is(pos::SUFFIX)
        && is_possible_name(&name.surface, &honorific.surface)
}

const WORD_BRANCH_CHECKS: [GuardCheck; 6] = [
    (LookupGuard::ListedNameWithHonorific, |context| {
        !context.is_verbal_noun() && is_listed_name_with_honorific(context.span)
    }),
    (LookupGuard::WordEntryNotAllowed, |context| context.word_role == WordRole::Barred),
    (LookupGuard::NonNominalHead, |context| is_non_nominal_head(context.first)),
    (LookupGuard::ParticleOrAuxSpan, |context| {
        !context.is_verbal_noun()
            && contains_particle_or_aux(context.span)
            && !is_genitive_noun_phrase(context.span)
    }),
    (LookupGuard::VerbNotContinuative, |context| {
        !context.is_verbal_noun() && !verbs_all_renyou_general(context.span)
    }),
    (LookupGuard::LastVerbNotAllowed, |context| {
        !context.is_verbal_noun() && !last_verb_allowed(context.first, context.last)
    }),
];

const GAP_BRANCH_CHECKS: [GuardCheck; 7] = [
    (LookupGuard::WordEntryNotAllowed, |context| context.word_role == WordRole::Barred),
    PREFIX_TAIL_CHECK,
    VERB_APPEARANCE_CHECK,
    (LookupGuard::NonNominalHead, |context| is_non_nominal_head(context.first)),
    (LookupGuard::ParticleOrAuxSpan, |context| {
        !context.is_verbal_noun() && contains_particle_or_aux(context.span)
    }),
    (LookupGuard::VerbNotContinuative, |context| {
        !context.is_verbal_noun() && !verbs_all_renyou_general(context.span)
    }),
    (LookupGuard::LastVerbNotAllowed, |context| {
        !context.is_verbal_noun() && !last_verb_allowed(context.first, context.last)
    }),
];

const GAP_ROW_CHECKS: [GapRowCheck; 3] = [
    (LookupGuard::KnownPartsUnattested, |context, entry| {
        is_span_known_to_base(context) && !entry.is_attested()
    }),
    (LookupGuard::KnownPartsHeadNotNounOrShapedSuffix, |context, _| {
        !is_noun_or_shaped_suffix_headed_span(context) && is_span_known_to_base(context)
    }),
    (LookupGuard::PersonNameReadingMismatch, |context, entry| {
        !entry.is_attested() && is_person_name_span_misread(context.span, entry.korean)
    }),
];

fn first_failing_guard(checks: &[GuardCheck], context: &GuardContext<'_>) -> Option<LookupGuard> {
    checks.iter().find(|(_, fails)| fails(context)).map(|&(guard, _)| guard)
}

fn first_failing_gap_row_guard(
    context: &GuardContext<'_>,
    entry: &EntryRef<'_>,
) -> Option<LookupGuard> {
    GAP_ROW_CHECKS.iter().find(|(_, fails)| fails(context, entry)).map(|&(guard, _)| guard)
}

fn failing_hard_gap_row_guards<'a>(
    context: &'a GuardContext<'_>,
    entry: &'a EntryRef<'_>,
) -> impl Iterator<Item = LookupGuard> + 'a {
    GAP_ROW_CHECKS
        .iter()
        .filter(|&&(guard, _)| guard.is_hard())
        .filter(|(_, fails)| fails(context, entry))
        .map(|&(guard, _)| guard)
}

fn failing_hard_guards<'a>(
    checks: &'a [GuardCheck],
    context: &'a GuardContext<'_>,
) -> impl Iterator<Item = LookupGuard> + 'a {
    checks
        .iter()
        .filter(|&&(guard, _)| guard.is_hard())
        .filter(|(_, fails)| fails(context))
        .map(|&(guard, _)| guard)
}

fn verbs_all_renyou_general(span: &[Token]) -> bool {
    span.iter().all(|token| !token.is(pos::VERB) || token.form.is_stem_continuative())
}

fn last_verb_allowed(first: &Token, last: &Token) -> bool {
    !last.is(pos::VERB) || first.is_go_prefix()
}

fn log_lookup_reject(
    dictionary: &Dictionary,
    span: &[Token],
    surface: &str,
    reason: LookupGuard,
    (scope, at): (RowScope, LookupAt<'_>),
) {
    if !rule_log::enabled() {
        return;
    }
    let rows = dictionary.trace_rows(surface);
    if rows.iter().any(|row| scope.admits(row)) {
        let source = match (scope, at.path) {
            (RowScope::Gap, _) => SelectionSource::Gap,
            (_, LookupPath::LemmaPhrase) => SelectionSource::LemmaPhrase,
            (_, LookupPath::Surface) => SelectionSource::Base,
        };
        let query = SelectionQuery { span, surface, source: Some(source) };
        rule_log::push(RuleEvent::LookupReject {
            tokens: span.len() as u32,
            surface: surface.to_owned(),
            reason,
            branch: scope,
            at: at.site.provenance(),
            rows,
            selection: would_select(dictionary, query),
        });
    }
}

pub fn log_span_reject(
    dictionary: &Dictionary,
    query: SelectionQuery<'_>,
    reason: SpanVeto,
    site: SpanSite<'_>,
) {
    if rule_log::enabled() {
        push_span_reject(dictionary, query, reason, site, dictionary.trace_rows(query.surface));
    }
}

pub fn log_token_span_reject(
    dictionary: &Dictionary,
    (span, source): (&[Token], Option<SelectionSource>),
    reason: SpanVeto,
    site: SpanSite<'_>,
) {
    if rule_log::enabled() {
        let surface = joined_surface(span);
        let query = SelectionQuery { span, surface: &surface, source };
        log_span_reject(dictionary, query, reason, site);
    }
}

pub fn log_span_reject_with_rows(
    dictionary: &Dictionary,
    query: SelectionQuery<'_>,
    reason: SpanVeto,
    site: SpanSite<'_>,
) {
    if !rule_log::enabled() {
        return;
    }
    let rows = dictionary.trace_rows(query.surface);
    if !rows.is_empty() {
        push_span_reject(dictionary, query, reason, site, rows);
    }
}

fn push_span_reject(
    dictionary: &Dictionary,
    query: SelectionQuery<'_>,
    reason: SpanVeto,
    site: SpanSite<'_>,
    rows: Vec<SurfaceRow>,
) {
    rule_log::push(RuleEvent::SpanReject {
        tokens: query.span.len() as u32,
        surface: query.surface.to_owned(),
        reason,
        at: site.provenance(),
        rows,
        selection: would_select(dictionary, query),
    });
}

pub fn lookup_compound_entry_with_surface<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    surface: &str,
    word_role: WordRole,
    site: SpanSite<'_>,
) -> Option<EntryRef<'dict>> {
    lookup_on_path(dictionary, span, (surface, word_role), LookupAt::surface(site))
}

fn lookup_on_path<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    (surface, word_role): (&str, WordRole),
    at: LookupAt<'_>,
) -> Option<EntryRef<'dict>> {
    let first = span.first()?;
    let last = span.last()?;
    let context = GuardContext {
        dictionary,
        span,
        first,
        last,
        word_role,
        span_known: OnceCell::new(),
        knows_word: Dictionary::has_word,
    };
    if let Some(guard) = first_failing_guard(&SPAN_CHECKS, &context) {
        log_lookup_reject(dictionary, span, surface, guard, (RowScope::Any, at));
        return None;
    }

    match first_failing_guard(&PHRASE_BRANCH_CHECKS, &context) {
        None => {
            if let Some(entry) = phrase_branch_entry(dictionary, span, surface, (first, at)) {
                return Some(entry);
            }
        }
        Some(reason) => {
            log_lookup_reject(dictionary, span, surface, reason, (RowScope::Phrase, at))
        }
    }

    let listed_mimetic = is_katakana_adverb_with_to(span)
        && dictionary.has_exact_pos_entry(surface, ADVERB_ROW_POS);
    if !listed_mimetic
        && let Some(reason) = first_failing_guard(&WORD_BRANCH_CHECKS, &context)
    {
        log_lookup_reject(dictionary, span, surface, reason, (RowScope::Any, at));
        return None;
    }
    word_branch_entry(dictionary, span, surface, at)
}

fn is_katakana_adverb_with_to(span: &[Token]) -> bool {
    matches!(span, [adverb, to]
        if adverb.is(pos::ADVERB)
            && is_katakana_spelling(&adverb.surface)
            && to.is_lemma(pos::PARTICLE, "と"))
}

fn phrase_branch_entry<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    surface: &str,
    (first, at): (&Token, LookupAt<'_>),
) -> Option<EntryRef<'dict>> {
    let allow_place_phrase = first.is(pos::NOUN_PROPER);
    let reject =
        |reason| log_lookup_reject(dictionary, span, surface, reason, (RowScope::Phrase, at));
    if !allow_place_phrase && dictionary.is_place_phrase(surface) {
        reject(LookupGuard::PlacePhrase);
        return None;
    }
    if !word_path_excluded(first, span)
        && !dictionary.phrase_is_preferred(surface, headword_pos(span))
    {
        reject(LookupGuard::PhraseNotPreferred);
        return None;
    }
    let entry = dictionary.phrase(surface)?;
    match unusable_gloss(&entry, surface, span) {
        Some(reason) => {
            reject(reason);
            None
        }
        None => Some(entry),
    }
}

fn word_branch_entry<'dict>(
    dictionary: &'dict Dictionary,
    span: &[Token],
    surface: &str,
    at: LookupAt<'_>,
) -> Option<EntryRef<'dict>> {
    let reject =
        |reason| log_lookup_reject(dictionary, span, surface, reason, (RowScope::Word, at));
    let Some(entry) = word_row_positions(span).find_map(|pos| dictionary.lookup(surface, pos)) else {
        reject(LookupGuard::NoRowForHeadwordPos);
        return None;
    };
    match unusable_gloss(&entry, surface, span) {
        Some(reason) => {
            reject(reason);
            None
        }
        None => Some(entry),
    }
}

fn unusable_gloss(entry: &EntryRef<'_>, surface: &str, span: &[Token]) -> Option<LookupGuard> {
    unusable_gloss_guards(entry, surface).find(|&guard| {
        guard != LookupGuard::ContentDigitNotInSource
            || !writes_numbers_inside_word(span, surface, entry.korean)
    })
}

fn writes_numbers_inside_word(span: &[Token], surface: &str, korean: &str) -> bool {
    let numeral_edge = |edge: Option<char>| edge.is_some_and(is_kanji_numeral_char);
    let counts = numeral_edge(surface.chars().next())
        || numeral_edge(surface.chars().next_back())
        || span.first().is_some_and(is_ordinal_prefix)
        || span
            .windows(2)
            .any(|pair| pair[0].is(pos::NOUN_NUMERAL) && is_counting_unit(&pair[1]));
    if counts {
        return false;
    }
    let written: Vec<u64> = surface
        .split(|c| !is_kanji_numeral_char(c))
        .filter_map(kanji_numeral_value)
        .collect();
    korean
        .split(|c: char| !c.is_numeric())
        .filter(|run| !run.is_empty())
        .all(|run| run.parse().is_ok_and(|value| written.contains(&value)))
}

fn unusable_gloss_guards<'a>(
    entry: &'a EntryRef<'_>,
    surface: &'a str,
) -> impl Iterator<Item = LookupGuard> + 'a {
    CONTENT_CHECKS
        .iter()
        .chain([&NO_HANGUL_JAMO_CHECK])
        .filter(move |(_, fails)| fails(entry, surface))
        .map(|&(guard, _)| guard)
}

fn introduces_digit_not_in_source(surface: &str, korean: &str) -> bool {
    fn has_digit(text: &str) -> bool {
        text.chars()
            .any(|character| character.is_ascii_digit() || ('０'..='９').contains(&character))
    }
    has_digit(korean) && !has_digit(surface)
}

pub fn is_kana_transliteration_pos(token: &Token) -> bool {
    if token.is(pos::AUX_STEM) {
        return false;
    }
    token.is(pos::INTERJECTION)
        || token.is(pos::ADVERB)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::NOUN)
        || ((token.is(pos::PARTICLE) || token.is(pos::AUX_VERB)) && token.surface.starts_with("にゃ"))
}

fn is_hiragana_person_name(token: &Token) -> bool {
    token.is(pos::NOUN_PROPER_PERSON)
        && !token.surface.starts_with(['お', 'ご'])
        && token.surface.chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ー'))
}

pub fn is_suru_capable_noun(token: &Token) -> bool {
    token.is(pos::NOUN_SURU_CAPABLE) && has_word_surface(token)
}

fn has_word_surface(token: &Token) -> bool {
    token.surface.chars().any(|character| {
        is_kanji_char(character)
            || is_kana_char(character)
            || character.is_ascii_alphanumeric()
    })
}

pub fn is_arabic_digit_token(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL) && is_arabic_digit_surface(&token.surface)
}

fn is_arabic_digit_surface(surface: &str) -> bool {
    !surface.is_empty() && surface.chars().all(|character| character.is_ascii_digit())
}

pub fn is_number_separator_symbol(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) && matches!(token.surface.as_ref(), "." | "," | ":")
}

pub fn is_latin_letter_token(token: &Token) -> bool {
    token.is(pos::SYMBOL_CHARACTER)
        && !token.is_vacant()
        && token
            .surface
            .chars()
            .all(|character| character.is_ascii_alphabetic() || is_greek_letter(character) || is_unit_sign(character))
}

fn is_greek_letter(character: char) -> bool {
    matches!(character, 'Α'..='Ω' | 'α'..='ω')
}

fn is_unit_sign(character: char) -> bool {
    matches!(character, '℃' | '℉' | '°' | 'μ' | '㎟'..='㎦')
}

pub fn is_unit_sign_run(surface: &str) -> bool {
    !surface.is_empty() && surface.chars().all(is_unit_sign)
}

pub fn is_ascii_graphic_run(surface: &str) -> bool {
    !surface.is_empty()
        && surface
            .chars()
            .all(|character| character.is_ascii_graphic())
}

pub fn is_plain_compound_aux_lemma(lemma: &str) -> bool {
    semantic_class::has(lemma, SemClass::CompoundAuxPlain)
}

pub fn is_dict_only_compound_aux_lemma(lemma: &str) -> bool {
    semantic_class::has(lemma, SemClass::CompoundAuxDictOnly)
}

pub fn is_gated_compound_aux_lemma(lemma: &str) -> bool {
    is_dict_only_compound_aux_lemma(lemma) || semantic_class::has(lemma, SemClass::CompoundAuxRule)
}

pub fn is_compound_verb_aux_lemma(lemma: &str) -> bool {
    is_plain_compound_aux_lemma(lemma) || is_gated_compound_aux_lemma(lemma)
}

fn godan_potential_dictionary_form(aux: &Token) -> Option<String> {
    if !aux.conjugation_type.is(ctype::SHIMO_ICHIDAN)
        || !CommonList::ExhaustiveAuxVerbs.contains(aux.lemma_before_choice())
    {
        return None;
    }
    godan_counterpart(&aux.surface)
}

pub fn is_e_row_ichidan_lemma(lemma: &str) -> bool {
    godan_counterpart(lemma).is_some()
}

fn godan_counterpart(form: &str) -> Option<String> {
    e_row_end_to_u_row(form.strip_suffix('る').unwrap_or(form))
}

pub struct JoinedCompound<'dict> {
    pub entry: EntryRef<'dict>,
    pub via_potential: bool,
}

pub fn joined_compound_verb_match<'dict>(
    dictionary: &'dict Dictionary,
    v1_surface: &str,
    aux: &Token,
) -> Option<JoinedCompound<'dict>> {
    let potential_form = godan_potential_dictionary_form(aux).unwrap_or_default();
    let keys = [aux.lemma_before_choice(), aux.orth_base.as_ref(), potential_form.as_str()];
    keys.into_iter().filter(|key| !key.is_empty()).find_map(|key| {
        let joined = format!("{v1_surface}{key}");
        dictionary
            .lookup(&joined, "動詞-一般")
            .and_then(|entry| accept_content_entry(entry, &joined))
            .filter(|entry| entry.shape.has(GlossShape::PREDICATE) && !entry.shape.has(GlossShape::PUNCT))
            .map(|entry| JoinedCompound { entry, via_potential: key == potential_form })
    })
}

pub fn joined_compound_verb_entry<'dict>(
    dictionary: &'dict Dictionary,
    v1_surface: &str,
    aux: &Token,
) -> Option<EntryRef<'dict>> {
    joined_compound_verb_match(dictionary, v1_surface, aux).map(|joined| joined.entry)
}

pub fn is_move_verb(token: &Token) -> bool {
    semantic_class::has_text(token.lemma.text(), SemClass::MoveVerb)
        || token.mark.retag == Some(RetagMark::MoveVerb)
}

pub fn takes_purpose_ni(token: &Token) -> bool {
    is_move_verb(token) || semantic_class::has_sym(token.lemma.sym(), SemClass::PurposeNiVerb)
}

pub fn is_honorific_errand_verb(token: &Token) -> bool {
    semantic_class::has_sym(token.lemma.sym(), SemClass::HonorificErrandVerb)
}

pub fn is_moushiwake_noun(token: &Token) -> bool {
    token.is_lemma(pos::NOUN, "申し訳")
}
