use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use jk_trans_text::kanji_char::is_unified_kanji;
use jk_trans_text::kana_char::is_katakana_spelling;
use crate::transfer::rule_log::SpanSite;
use super::*;
use crate::hada_verb;
use crate::hangul::{self, jong};
use crate::korean_verb;
use crate::lemma::TailKind;
use crate::fast_hash::HashMap;
use crate::noun_class::{self, NounClass};
use crate::transfer::table_eval;
use crate::transfer::table_eval::handle::{ShapeColumn, TableRef};
use crate::transfer::table_eval::static_tables::{
    BOUND_SUFFIX_REF, EXTENT_HEAD_REF, EXTENT_PREFIX_REF, FORMER_PREFIX_REF, LOAN_PREFIX_REF, LOAN_SUFFIX_REF, ORDINAL_BARE_REF,
    ORDINAL_PREFIX_REF, ORDINAL_UNIT_REF, PLACE_SUFFIX_REF, PREFIXED_HEAD_REF, QUANTITY_SUFFIX_REF, SINO_PREFIX_REF, SINO_SUFFIX_REF,
    BoundSuffixRow, ExtentHeadRow, ExtentPrefixRow, FormerPrefixRow, LoanPrefixRow, LoanSuffixRow, OrdinalBareRow, OrdinalPrefixRow,
    OrdinalUnitRow, PlaceSuffixRow, PrefixedHeadRow, QuantitySuffixRow, SinoPrefixRow, SinoSuffixRow as SinoSuffixShape,
};
use jk_trans_lexicon::sino_headwords;
use jk_trans_rules_ir::affix_data::{SinoSuffix, SuffixShape};
use jk_trans_rules_ir::table_ir::fixed::Realization;
use jk_trans_rules_ir::table_ir::result_kind;
use jk_trans_rules_ir::table_ref::{Shape, col};
use std::sync::OnceLock;

const HADA_PREDICATE_ENDING: &str = "하다";
const PREDICATE_GLOSS_ENDING: &str = "다";
const NOMINAL_EUM: &str = "음";
const ORDINAL_ENDING: &str = "째";
const NOMINAL_B_IRREGULAR_EUM: &str = "움";
const MIN_STEM_CHARS: usize = 2;

#[derive(Clone, Copy)]
enum ShapeForm {
    Forbidden,
    AsNoun,
    Ending(&'static str),
}

struct SinoSuffixRow<'a> {
    plain: Option<&'a str>,
    open_or_nieun: Option<&'a str>,
    shape: ShapeForm,
}

type PairTable = HashMap<&'static str, &'static str>;

const MAX_UNIT_TOKENS: usize = 2;
const RULE_ORDINAL: &str = "lex.ordinal";

struct OrdinalTable {
    prefix: PairTable,
    ordinal: PairTable,
    bare: PairTable,
}

struct AffixTables {
    sino_suffix: HashMap<&'static str, SinoSuffixRow<'static>>,
    place_suffix: PairTable,
    sino_prefix: PairTable,
    former_prefix: PairTable,
    loan_prefix: PairTable,
    loan_suffix: PairTable,
    bound_suffix: PairTable,
    extent_head: PairTable,
    extent_prefix: PairTable,
    quantity_suffix: PairTable,
    prefixed_head: PairTable,
    ordinal: OrdinalTable,
}

fn sino_suffix_row(found: SinoSuffix<'static>) -> SinoSuffixRow<'static> {
    let shape = match found.shape {
        SuffixShape::Forbidden => ShapeForm::Forbidden,
        SuffixShape::AsNoun => ShapeForm::AsNoun,
        SuffixShape::Ending(ending) => ShapeForm::Ending(ending),
    };
    SinoSuffixRow { plain: found.plain, open_or_nieun: found.open_or_nieun, shape }
}

fn sino_suffix_rows() -> HashMap<&'static str, SinoSuffixRow<'static>> {
    let mut rows = HashMap::default();
    for row in table_eval::rows(SINO_SUFFIX_REF) {
        for key in row.surface_keys(SinoSuffixShape::HANJA) {
            rows.insert(*key, sino_suffix_row(row.out()));
        }
    }
    rows
}

fn pair_rows<S: Shape<Result = result_kind::Realization>, K: col::SurfaceKeys>(
    table: TableRef<S>,
    hanja: ShapeColumn<S, K>,
) -> PairTable {
    let mut pairs = PairTable::default();
    for row in table_eval::rows(table) {
        if let Realization::Word(text) = row.out() {
            for key in row.surface_keys(hanja) {
                pairs.insert(*key, text);
            }
        }
    }
    pairs
}

fn load_affixes() -> AffixTables {
    AffixTables {
        sino_suffix: sino_suffix_rows(),
        place_suffix: pair_rows(PLACE_SUFFIX_REF, PlaceSuffixRow::HANJA),
        sino_prefix: pair_rows(SINO_PREFIX_REF, SinoPrefixRow::HANJA),
        former_prefix: pair_rows(FORMER_PREFIX_REF, FormerPrefixRow::HANJA),
        loan_prefix: pair_rows(LOAN_PREFIX_REF, LoanPrefixRow::HANJA),
        loan_suffix: pair_rows(LOAN_SUFFIX_REF, LoanSuffixRow::HANJA),
        bound_suffix: pair_rows(BOUND_SUFFIX_REF, BoundSuffixRow::HANJA),
        extent_head: pair_rows(EXTENT_HEAD_REF, ExtentHeadRow::HEAD),
        extent_prefix: pair_rows(EXTENT_PREFIX_REF, ExtentPrefixRow::SUFFIX),
        quantity_suffix: pair_rows(QUANTITY_SUFFIX_REF, QuantitySuffixRow::HANJA),
        prefixed_head: pair_rows(PREFIXED_HEAD_REF, PrefixedHeadRow::HANJA),
        ordinal: OrdinalTable {
            prefix: pair_rows(ORDINAL_PREFIX_REF, OrdinalPrefixRow::HANJA),
            ordinal: pair_rows(ORDINAL_UNIT_REF, OrdinalUnitRow::HANJA),
            bare: pair_rows(ORDINAL_BARE_REF, OrdinalBareRow::HANJA),
        },
    }
}

static AFFIX_TABLES: OnceLock<AffixTables> = OnceLock::new();

fn affixes() -> &'static AffixTables {
    AFFIX_TABLES.get_or_init(load_affixes)
}

fn sino_suffix_table() -> &'static HashMap<&'static str, SinoSuffixRow<'static>> {
    &affixes().sino_suffix
}

fn place_suffix_table() -> &'static PairTable {
    &affixes().place_suffix
}

fn sino_prefix_table() -> &'static PairTable {
    &affixes().sino_prefix
}

fn former_prefix_table() -> &'static PairTable {
    &affixes().former_prefix
}

fn loan_prefix_table() -> &'static PairTable {
    &affixes().loan_prefix
}

fn loan_suffix_table() -> &'static PairTable {
    &affixes().loan_suffix
}

fn bound_suffix_table() -> &'static PairTable {
    &affixes().bound_suffix
}

fn extent_head_table() -> &'static PairTable {
    &affixes().extent_head
}

fn extent_prefix_table() -> &'static PairTable {
    &affixes().extent_prefix
}

fn quantity_suffix_table() -> &'static PairTable {
    &affixes().quantity_suffix
}

fn prefixed_head_table() -> &'static PairTable {
    &affixes().prefixed_head
}

fn ordinal_table() -> &'static OrdinalTable {
    &affixes().ordinal
}

fn digit_text_run(tokens: &[Token], at: usize) -> Option<(String, usize)> {
    if tokens.get(at).is_some_and(is_arabic_digit_token) {
        let digits: Vec<&str> = tokens[at..]
            .iter()
            .take_while(|token| is_arabic_digit_token(token))
            .map(|token| token.surface.as_ref())
            .collect();
        return Some((digits.concat(), digits.len()));
    }
    let (value, length) = kanji_number_run(tokens, at)?;
    Some((value.to_string(), length))
}

fn ordinal_unit(
    units: &HashMap<&'static str, &'static str>,
    tokens: &[Token],
    at: usize,
) -> Option<(&'static str, usize)> {
    (1..=MAX_UNIT_TOKENS).rev().find_map(|length| {
        let span = tokens.get(at..at + length)?;
        let key = joined_surface(span);
        units.get(&*key).map(|text| (*text, length))
    })
}

fn ordinal_counter_unit(token: &Token) -> Option<String> {
    let surface = token.surface.as_ref();
    let is_single_kanji = surface.chars().count() == 1 && surface.chars().all(is_unified_kanji_or_repeat_mark);
    if !is_counter_pos(token)
        || !is_single_kanji
        || is_sino_reading_excluded(surface, SinoExcludeScope::Fallback)
    {
        return None;
    }
    sino_word_spellings(surface)?.into_iter().next()
}

#[derive(Clone, Copy)]
pub enum OrdinalUnits {
    Listed,
    Counter,
}

fn counter_ordinal_unit(tokens: &[Token], at: usize) -> Option<(String, usize)> {
    ordinal_counter_unit(tokens.get(at)?).map(|text| (text, 1))
}

pub fn is_ordinal_prefix(token: &Token) -> bool {
    token.is(pos::PREFIX) && ordinal_table().prefix.contains_key(token.surface.as_ref())
}

pub fn ordinal_numbered_word(
    content_tokens: &[Token],
    offset: usize,
    units: OrdinalUnits,
) -> Option<(NominalWord, usize)> {
    let table = ordinal_table();
    let token = &content_tokens[offset];
    let prefix = token
        .is(pos::PREFIX)
        .then(|| table.prefix.get(token.surface.as_ref()))
        .flatten();
    let number_at = offset + usize::from(prefix.is_some());
    let follows_number = offset > 0 && content_tokens[offset - 1].is(pos::NOUN_NUMERAL);
    if prefix.is_none() && follows_number {
        return None;
    }
    let (digits, number_length) = digit_text_run(content_tokens, number_at)?;
    let unit_at = number_at + number_length;
    let (unit, unit_length) = match units {
        OrdinalUnits::Listed => {
            let listed = if prefix.is_some() { &table.ordinal } else { &table.bare };
            ordinal_unit(listed, content_tokens, unit_at)
                .map(|(text, length)| (text.to_owned(), length))
        }
        OrdinalUnits::Counter => {
            prefix.and_then(|_| counter_ordinal_unit(content_tokens, unit_at))
        }
    }?;
    let head = prefix.copied().unwrap_or_default();
    let mut word = NominalWord::plain(format!("{head}{digits}{unit}"), RULE_ORDINAL);
    word.tight_start = prefix.is_none() && is_arabic_digit_token(&content_tokens[number_at]);
    Some((word, number_at + number_length + unit_length - offset))
}

pub fn merge_place_suffix(
    previous: &mut NominalWord,
    previous_token: &Token,
    token: &Token,
) -> bool {
    let Some(suffix) = place_suffix_table().get(token.surface.as_ref()) else {
        return false;
    };
    if previous.unknown
        || previous.tight_end
        || previous.korean.is_empty()
        || crate::analysis::count_japanese_chars(&previous.korean) != 0
        || !previous_token.is(pos::NOUN_PROPER_PLACE)
        || !is_sino_suffix_token(token)
    {
        return false;
    }
    previous.push_text(suffix);
    true
}

pub fn sino_prefixed_word(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    offset: usize,
    site: SpanSite<'_>,
) -> Option<(NominalWord, usize)> {
    let prefix = &content_tokens[offset];
    let stem = content_tokens.get(offset + 1)?;
    let stacked = stem.is(pos::PREFIX);
    if !prefix.is(pos::PREFIX) || !(stacked || stem.is(pos::NOUN_COMMON)) {
        return None;
    }
    if is_katakana_spelling(stem.surface.as_ref()) {
        return loan_prefixed_word(dictionary, prefix, stem);
    }
    let reading = sino_prefix_table().get(prefix.surface.as_ref())?;
    let stem_match = match_compound_noun(dictionary, content_tokens, offset + 1, site);
    let (mut word, stem_tokens) = match stem_match {
        Some((word, consumed)) => (word, consumed),
        None if !stacked => (default_word(dictionary, stem), 1),
        None => return None,
    };
    let stem_surface = joined_surface(&content_tokens[offset + 1..offset + 1 + stem_tokens]);
    let stem_composes = (stacked || is_sino_stem_token(stem))
        && !word.unknown
        && !word.korean.is_empty()
        && sino_word_reading(&stem_surface).is_some_and(|stem_reading| {
            word.korean.ends_with(&stem_reading) || is_loose_sino_stem(stem, &word.korean)
        });
    word.insert_text(0, reading);
    let span = &content_tokens[offset..=offset + stem_tokens];
    match quality_noun_of_whole_word(dictionary, span, &word.korean) {
        Some(quality) => {
            word.set_text(quality);
            word.unknown = false;
        }
        None if !stem_composes => return None,
        None => {}
    }
    Some((word, stem_tokens + 1))
}

const HADA_ENDING: &str = "하다";
const HADA_NOMINAL: &str = "함";

fn quality_noun_of_whole_word(
    dictionary: &Dictionary,
    span: &[Token],
    composed: &str,
) -> Option<String> {
    let entry = prefixed_shaped_entry(dictionary, span, PrefixedHeadReading::ByTags)?;
    if entry.korean.starts_with(composed) {
        return None;
    }
    let root = entry.korean.strip_suffix(HADA_ENDING)?;
    Some(format!("{root}{HADA_NOMINAL}"))
}

pub fn former_prefix_reading(
    content_tokens: &[Token],
    offset: usize,
) -> Option<&'static str> {
    let prefix = &content_tokens[offset];
    let reading = former_prefix_table().get(prefix.surface.as_ref())?;
    let head = content_tokens.get(offset + 1)?;
    let after_measure = offset > 0 && is_measure_or_place(&content_tokens[offset - 1]);
    (is_former_holder(head) && !after_measure).then_some(*reading)
}

fn is_measure_or_place(before: &Token) -> bool {
    let place = HeadSem::PLACE | HeadSem::DE_PLACE | HeadSem::PHYSICAL_PLACE;
    before.is(pos::NOUN_NUMERAL)
        || before.is(pos::COUNTER)
        || before.is(pos::ADVERBIAL_CAPABLE)
        || (before.is(pos::NOUN_COMMON) && head_sem(before, place).has(place))
}

fn is_former_holder(head: &Token) -> bool {
    !head.is(pos::SUFFIX)
        && (is_dative_personal(head)
            || semantic_class::ends_with_class(head.surface.as_ref(), SemClass::RoleTitle))
}

fn loan_prefixed_word(
    dictionary: &Dictionary,
    prefix: &Token,
    stem: &Token,
) -> Option<(NominalWord, usize)> {
    let reading = loan_prefix_table().get(prefix.surface.as_ref())?;
    let mut word = default_word(dictionary, stem);
    if !is_plain_hangul_word(&word) {
        return None;
    }
    word.insert_text(0, reading);
    Some((word, 2))
}

fn is_plain_hangul_word(word: &NominalWord) -> bool {
    !word.unknown
        && !word.tight_end
        && !word.korean.is_empty()
        && !word.korean.contains(' ')
        && crate::analysis::count_japanese_chars(&word.korean) == 0
}

fn is_sino_stem_token(token: &Token) -> bool {
    (token.is(pos::NOUN_COMMON) || token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::SUFFIX_NOMINAL))
        && !token.is(pos::NOUN_NUMERAL)
        && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && (token.surface.chars().count() >= MIN_STEM_CHARS || token.is(pos::SUFFIX_NOMINAL))
        && token.surface.chars().all(is_unified_kanji_or_repeat_mark)
}

fn is_sino_suffix_token(token: &Token) -> bool {
    (token.is(pos::SUFFIX) || token.is(pos::NOUN_COMMON)) && !token.is(pos::NOUN_NUMERAL)
}

fn ends_open_or_nieun(text: &str) -> bool {
    hangul::last_syllable(text)
        .is_some_and(|syllable| matches!(syllable.jong, jong::NONE | jong::N))
}

fn is_loose_sino_stem(token: &Token, stem: &str) -> bool {
    token.is(pos::NOUN_COMMON_SURU_CAPABLE) && !stem.contains(' ')
}

fn host_predicate_stem(korean: &str) -> Option<Stem> {
    let listed_kind = korean_verb::predicate_kind(korean);
    let kind = listed_kind.unwrap_or(PredKind::Descriptive);
    if listed_kind.is_some() || korean.ends_with(PREDICATE_GLOSS_ENDING) {
        Stem::from_dictionary_form(korean, kind)
    } else {
        Stem::from_dictionary_form(&format!("{korean}{HADA_PREDICATE_ENDING}"), kind)
    }
}

fn predicate_forms_before_nominal(nominal: &str) -> impl Iterator<Item = String> {
    let after_eum = nominal.strip_suffix(NOMINAL_EUM).map(str::to_owned);
    let after_b_irregular = nominal
        .strip_suffix(NOMINAL_B_IRREGULAR_EUM)
        .map(|root| hangul::set_last_jong(root, jong::B));
    let after_final_mieum = match hangul::last_syllable(nominal).map(|syllable| syllable.jong) {
        Some(jong::M) => Some(hangul::set_last_jong(nominal, jong::NONE)),
        Some(jong::LM) => Some(hangul::set_last_jong(nominal, jong::L)),
        _ => None,
    };
    [after_eum, after_b_irregular, after_final_mieum]
        .into_iter()
        .flatten()
        .filter(|stem| !stem.is_empty())
        .map(|stem| format!("{stem}{PREDICATE_GLOSS_ENDING}"))
}

fn nominal_of_listed_predicate(form: &str, ending: &str) -> Option<String> {
    let kind = korean_verb::predicate_kind(form)?;
    Some(Stem::from_dictionary_form(form, kind)?.attach_eu(ending))
}

fn is_nominalized_predicate(korean: &str, ending: &str) -> bool {
    predicate_forms_before_nominal(korean)
        .any(|form| nominal_of_listed_predicate(&form, ending).as_deref() == Some(korean))
}

fn nominalize_host(previous: &mut NominalWord, ending: &str) -> bool {
    if is_nominalized_predicate(&previous.korean, ending) {
        return true;
    }
    let Some(stem) = host_predicate_stem(&previous.korean) else {
        return false;
    };
    let nominal = stem.attach_eu(ending);
    previous.korean.clear();
    previous.push_text(&nominal);
    true
}

fn noun_form<'a>(row: &SinoSuffixRow<'a>, stem: &str) -> Option<&'a str> {
    if ends_open_or_nieun(stem) { row.open_or_nieun } else { row.plain }
}

pub fn sino_suffix_text(token: &Token, stem: &str) -> Option<&'static str> {
    let row = sino_suffix_table().get(token.surface.as_ref())?;
    if is_sino_suffix_token(token) { noun_form(row, stem) } else { None }
}

pub fn spaced_bound_suffix(token: &Token, stem: &str) -> Option<&'static str> {
    let surface = token.surface.as_ref();
    let text = *bound_suffix_table().get(surface)?;
    (text.starts_with(' ') && stem.chars().count() >= MIN_STEM_CHARS)
        .then(|| if closes_bound_pair(stem, surface) { text.trim_start() } else { text })
}

fn closes_bound_pair(stem: &str, surface: &str) -> bool {
    stem.chars().next_back().is_some_and(|last| {
        bound_suffix_table().contains_key(format!("{last}{surface}").as_str())
    })
}

pub fn merge_prefixed_head(previous: &mut NominalWord, compound: &[Token]) -> bool {
    let Some((head, stem)) = compound.split_last() else {
        return false;
    };
    if !is_sino_suffix_token(head) || previous.unknown || previous.tight_end {
        return false;
    }
    let drug_head = stem.iter().find_map(|token| {
        let prefix = token.surface.chars().next()?;
        let prefix_reading = sino_prefix_table().get(prefix.to_string().as_str())?;
        let key = format!("{prefix}{}", head.surface.as_ref());
        previous.korean.starts_with(prefix_reading).then(|| prefixed_head_table().get(key.as_str()))?
    });
    let Some(reading) = drug_head else {
        return false;
    };
    previous.push_text(reading);
    true
}

pub fn merge_sino_suffix(
    previous: &mut NominalWord,
    previous_token: &Token,
    token: &Token,
) -> bool {
    merge_predicate_nominal(previous, previous_token, token)
        || merge_sense_place(previous, previous_token, token)
        || merge_stem_suffix(previous, previous_token, token)
        || merge_bound_suffix(previous, previous_token, token)
        || merge_kanji_suffix(previous, previous_token, token)
        || merge_part_suffix(previous, previous_token, token)
}

fn merge_sense_place(previous: &mut NominalWord, previous_token: &Token, token: &Token) -> bool {
    if token.lemma.tail_kind() != TailKind::Sense
        || !is_sino_suffix_token(token)
        || !previous_token.is(pos::NOUN_COMMON_SURU_CAPABLE)
        || previous.unknown
        || previous.tight_end
        || !hada_verb::is_hada_verb(&previous.korean)
    {
        return false;
    }
    let Some(suffix) = bound_suffix_table().get(token.lemma.as_str()) else {
        return false;
    };
    previous.push_text(suffix);
    true
}

fn merge_part_suffix(previous: &mut NominalWord, previous_token: &Token, token: &Token) -> bool {
    let names_a_part = token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
        && (previous_token.is(pos::NOUN) || previous_token.is(pos::SUFFIX_NOMINAL))
        && !previous_token.is(pos::NOUN_NUMERAL)
        && !previous_token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE);
    let follows_ordinal = previous.korean.ends_with(ORDINAL_ENDING);
    if !names_a_part || follows_ordinal || previous.unknown || previous.tight_end {
        return false;
    }
    let Some(suffix) = sino_suffix_table()
        .get(token.surface.as_ref())
        .and_then(|row| noun_form(row, &previous.korean))
    else {
        return false;
    };
    previous.push_text(suffix);
    true
}

pub fn is_merged_sahen_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX_NOMINAL_SURU_CAPABLE) && sino_suffix_table().contains_key(token.surface.as_ref())
}

fn is_quantity_head(word: &NominalWord, token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL)
        || is_counter_pos(token)
        || starts_with_kanji_numeral(token)
        || word.korean.chars().any(|character| character.is_ascii_digit())
        || noun_class::token_noun_classes(token).first() == Some(&NounClass::Quantity)
}

fn merge_bound_suffix(previous: &mut NominalWord, previous_token: &Token, token: &Token) -> bool {
    let lemma = token.lemma_untagged();
    let sense_reading = bound_suffix_table()
        .get(token.lemma.as_str())
        .filter(|_| token.lemma.tail_kind() == TailKind::Sense);
    let quantity_reading = quantity_suffix_table()
        .get(lemma)
        .filter(|_| is_quantity_head(previous, previous_token));
    let tagged_by_rule = sense_reading.is_some();
    let Some(suffix) = sense_reading
        .or(quantity_reading)
        .or_else(|| bound_suffix_table().get(lemma))
    else {
        return false;
    };
    let stem_is_nominal = previous_token.is(pos::NOUN)
        || previous_token.is(pos::SUFFIX_NOMINAL)
        || previous_token.is(pos::SYMBOL_CHARACTER);
    if !(token.is(pos::SUFFIX) || tagged_by_rule)
        || !stem_is_nominal
        || previous.unknown
        || previous.korean.is_empty()
        || crate::analysis::count_japanese_chars(&previous.korean) != 0
    {
        return false;
    }
    if semantic_class::is_juu_extent_suffix(token) {
        if let Some(whole) = extent_head_table().get(previous.korean.as_str()) {
            previous.korean.clear();
            previous.push_text(whole);
            return true;
        }
        if previous_token.is(pos::NOUN_COMMON)
            && let Some(prefix) = extent_prefix_table().get(token.lemma.as_str())
        {
            previous.insert_text(0, prefix);
            return true;
        }
    }
    if closes_bound_pair(previous_token.surface.as_ref(), token.surface.as_ref()) {
        previous.push_text(suffix.trim_start());
    } else {
        previous.push_text(suffix);
    }
    true
}

fn is_adjectival_host(token: &Token) -> bool {
    token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
}

fn merge_predicate_nominal(
    previous: &mut NominalWord,
    previous_token: &Token,
    token: &Token,
) -> bool {
    let Some(SinoSuffixRow { shape: ShapeForm::Ending(ending), .. }) =
        sino_suffix_table().get(token.surface.as_ref())
    else {
        return false;
    };
    is_adjectival_host(previous_token)
        && is_sino_suffix_token(token)
        && !previous.unknown
        && !previous.tight_end
        && nominalize_host(previous, ending)
}

fn merge_stem_suffix(previous: &mut NominalWord, previous_token: &Token, token: &Token) -> bool {
    if is_katakana_spelling(previous_token.surface.as_ref()) {
        return merge_loan_suffix(previous, previous_token, token);
    }
    let Some(row) = sino_suffix_table().get(token.surface.as_ref()) else {
        return false;
    };
    merge_stem_row(previous, previous_token, token, row)
}

fn merge_kanji_suffix(previous: &mut NominalWord, previous_token: &Token, token: &Token) -> bool {
    let surface = token.surface.as_ref();
    if sino_suffix_table().contains_key(surface)
        || [place_suffix_table(), bound_suffix_table(), quantity_suffix_table()]
            .iter()
            .any(|table| table.contains_key(surface))
        || !is_kanji_suffix_token(token)
    {
        return false;
    }
    let Some(spellings) = sino_word_spellings(surface) else {
        return false;
    };
    let joined = format!("{}{surface}", previous_token.surface.as_ref());
    for spelled in spellings {
        let reading = spelled.as_str();
        let row = SinoSuffixRow {
            plain: Some(reading),
            open_or_nieun: Some(reading),
            shape: ShapeForm::AsNoun,
        };
        let mut merged = previous.clone();
        if merge_stem_row(&mut merged, previous_token, token, &row)
            && sino_headwords::is_attested(&joined, &merged.korean)
        {
            *previous = merged;
            return true;
        }
    }
    false
}

fn is_kanji_suffix_token(token: &Token) -> bool {
    token.is(pos::SUFFIX_NOMINAL)
        && token.goshu == "漢"
        && token.surface.chars().all(is_unified_kanji)
        && !is_sino_reading_excluded(&token.surface, SinoExcludeScope::Fallback)
        && !is_name_honorific(token)
}

fn merge_stem_row(
    previous: &mut NominalWord,
    previous_token: &Token,
    token: &Token,
    row: &SinoSuffixRow,
) -> bool {
    if previous.unknown
        || !is_sino_suffix_token(token)
        || !is_sino_stem_token(previous_token)
        || previous.tight_end
    {
        return false;
    }
    let Some(reading) = sino_word_reading(&previous_token.surface) else {
        return false;
    };
    let hada_root = is_adjectival_host(previous_token)
        .then(|| previous.korean.strip_suffix(HADA_PREDICATE_ENDING))
        .flatten();
    let (stem, suffix) = match hada_root {
        Some(root) => match row.shape {
            ShapeForm::AsNoun => (root, noun_form(row, root)),
            ShapeForm::Forbidden | ShapeForm::Ending(_) => return false,
        },
        None => (previous.korean.as_str(), noun_form(row, &previous.korean)),
    };
    let Some(suffix) = suffix else {
        return false;
    };
    let reading_matches = stem.ends_with(&reading)
        || is_loose_sino_stem(previous_token, stem)
        || hada_root.is_some();
    if !reading_matches {
        return false;
    }
    let merged = format!("{stem}{suffix}");
    previous.korean.clear();
    previous.push_text(&merged);
    true
}

fn merge_loan_suffix(previous: &mut NominalWord, previous_token: &Token, token: &Token) -> bool {
    let Some(suffix) = loan_suffix_table().get(token.surface.as_ref()) else {
        return false;
    };
    if !previous_token.is(pos::NOUN)
        || !is_sino_suffix_token(token)
        || !is_plain_hangul_word(previous)
        || previous.korean.ends_with(suffix)
    {
        return false;
    }
    previous.push_text(suffix);
    true
}
