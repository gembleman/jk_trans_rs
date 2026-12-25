use std::borrow::Cow;
use crate::conjugate::{ConjOverride, LexVia, PredKind, Stem};
use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::lemma::TailKind;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::NA_ADNOMINAL;
use crate::transfer::bunsetsu::Bunsetsu;
use crate::transfer::inflection::{Inflection, Polarity, RULE_DE_WA_ARU_SHAPED};
use crate::transfer::ir::{self, FrameEnding, Rel};
use crate::token::pos;
use crate::Token;
use super::content::is_adnominally_modified;
use super::nominal_predicate::RULE_DE_YOKATTA;
use super::types::{NominalChainMatch, NominalTail, NominalWord};

const WORD_CELL: usize = 0;
const SCOPE_CELL: usize = 1;
const OVER_CELL: usize = 2;
const FORM_CELL: usize = 3;
const PREDICATE_END: char = '다';
const LIGHT_PREDICATE_END: &str = "하다";
const MIN_HEAD_CHARS: usize = 2;
const RULE_NA_REFERENCE: &str = "chain.na_reference";

#[derive(Clone, Copy, Eq, PartialEq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
enum Scope {
    Adnominal,
    All,
}

#[derive(Clone, Copy, Eq, PartialEq, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
enum Over {
    Any,
    Copula,
}

#[derive(Clone, Copy)]
pub struct NaForm {
    scope: Scope,
    over: Over,
    form: &'static str,
}

pub static TABLE: DataTable<HashMap<&'static str, NaForm>> = DataTable::new(load_forms);

fn load_forms() -> Result<HashMap<&'static str, NaForm>, String> {
    let mut forms = HashMap::default();
    for row in data_table::load_rows(&NA_ADNOMINAL)? {
        if forms.insert(row.cell(WORD_CELL), form_of(&row)?).is_some() {
            return Err(row.cell_error(WORD_CELL, "an earlier row has the same word"));
        }
    }
    Ok(forms)
}

fn form_of(row: &Row<'static>) -> Result<NaForm, String> {
    let scope = row.cell(SCOPE_CELL).parse().map_err(|_| row.cell_error(SCOPE_CELL, "Scope name"))?;
    let over = row.cell(OVER_CELL).parse().map_err(|_| row.cell_error(OVER_CELL, "Over name"))?;
    let form = row.cell(FORM_CELL);
    if form.ends_with(PREDICATE_END) && stem_of(form).is_none() {
        return Err(row.cell_error(FORM_CELL, "dictionary form of an adjective that can inflect"));
    }
    if scope == Scope::All && !form.ends_with(PREDICATE_END) {
        return Err(row.cell_error(FORM_CELL, "if scope is all, a dictionary form of an adjective"));
    }
    Ok(NaForm { scope, over, form })
}

fn stem_of(form: &str) -> Option<Stem> {
    Stem::from_dictionary_form_with(form, PredKind::Descriptive, ConjOverride::Auto)
}

fn has_rule_sense(token: &Token) -> bool {
    token.lemma.tail_kind() == TailKind::Sense || token.chosen_sense().is_some()
}

fn word_key(content: &[Token]) -> Option<Cow<'_, str>> {
    if content.iter().any(has_rule_sense) {
        return None;
    }
    if let [word] = content {
        return Some(Cow::Borrowed(word.lemma.headword()));
    }
    Some(Cow::Owned(content.iter().map(|token| token.lemma.headword()).collect()))
}

fn head_row(key: &str) -> Option<NaForm> {
    let table = TABLE.get();
    key.char_indices()
        .skip(1)
        .map(|(start, _)| &key[start..])
        .take_while(|head| head.chars().nth(MIN_HEAD_CHARS - 1).is_some())
        .find_map(|head| table.get(head).copied())
}

fn take_head_ending(chain: &mut NominalChainMatch, key: &str, inflection: Inflection) {
    let Some(found) = head_row(key) else { return };
    let Some(root) = found.form.strip_suffix(LIGHT_PREDICATE_END) else { return };
    let Some(last) = chain.words.last_mut() else { return };
    let Some(before) = last.korean.strip_suffix(root) else { return };
    if !(before.is_empty() || before.ends_with(' ')) {
        return;
    }
    let Some(stem) = stem_of(found.form) else { return };
    let kept = before.trim_end().len();
    if kept == 0 {
        chain.words.pop();
    } else {
        last.korean.truncate(kept);
    }
    let stem = stem.with_source(key.to_owned(), LexVia::Dictionary);
    chain.tail = NominalTail::Predicate(stem, inflection);
    chain.rule_id = RULE_NA_REFERENCE;
}

fn states_as_adjective(korean: &str, key: &str) -> bool {
    if crate::hada_verb::is_hada_adjective_only(korean) {
        return true;
    }
    let root = head_row(key).and_then(|head| head.form.strip_suffix(LIGHT_PREDICATE_END));
    root.and_then(|root| korean.strip_suffix(root))
        .is_some_and(crate::hada_verb::is_hada_adjective_only)
}

fn compound_adjective(chain: &NominalChainMatch, content: &[Token]) -> Option<String> {
    let [word] = chain.words.as_slice() else { return None };
    let na_headed = content.len() > 1 && content.last()?.is(pos::ADJECTIVAL_NOUN);
    let key = word_key(content).filter(|_| na_headed)?;
    states_as_adjective(&word.korean, &key)
        .then(|| crate::hangul::concat(&word.korean, LIGHT_PREDICATE_END))
}

fn is_plain_quotative_to(function: &[Token]) -> bool {
    matches!(function, [to] if to.is_surface(pos::CASE_PARTICLE, "と"))
}

fn offers_example(content: &[Token], function: &[Token]) -> bool {
    content.last().is_some_and(|head| head.is(pos::NOUN))
        && function.get(1).is_some_and(|mo| mo.is_surface(pos::BINDING_PARTICLE, "も"))
}

fn is_formal_head(token: &Token) -> bool {
    semantic_class::has_sym(token.lemma.sym(), SemClass::FormalNounLemma)
}

fn is_plain_na(inflection: &Inflection, function: &[Token]) -> bool {
    matches!(function, [na] if na.is_plain_adnominal_da())
        && inflection.ending == FrameEnding::ADNOMINAL
        && inflection.polarity == Polarity::Affirmative
}

pub fn settle_na_reference(chain: &mut NominalChainMatch, tokens: &[Token], bunsetsu: &Bunsetsu) {
    let function = bunsetsu.function(tokens);
    if is_plain_quotative_to(function) {
        if let Some(adjective) = compound_adjective(chain, bunsetsu.content(tokens)) {
            chain.words[0].korean = adjective;
            chain.rule_id = RULE_NA_REFERENCE;
        }
        return;
    }
    if !chain.particles.is_empty() || !function.first().is_some_and(Token::is_da_or_desu_aux) {
        return;
    }
    let (inflection, over) = match &chain.tail {
        NominalTail::Copula(inflection) => (inflection, Over::Copula),
        NominalTail::Predicate(_, inflection) => (inflection, Over::Any),
        NominalTail::None => return,
    };
    let adnominal = is_plain_na(inflection, function);
    let refuses_predicate = over == Over::Any
        || inflection.rule_id == RULE_DE_WA_ARU_SHAPED
        || chain.rule_id == RULE_DE_YOKATTA
        || ir::has_relation(inflection.ending, Rel::Replace);
    if !adnominal && refuses_predicate {
        return;
    }
    let content = bunsetsu.content(tokens);
    let Some(key) = word_key(content) else { return };
    let Some(found) = TABLE.get().get(key.as_ref()).copied() else {
        let is_adverbial = function.first().is_some_and(|token| token.surface.as_ref() == "に");
        if let Some(adjective) = compound_adjective(chain, content).filter(|_| !is_adverbial) {
            if let Some(stem) = stem_of(&adjective).filter(|_| over == Over::Copula) {
                let inflection = inflection.clone();
                let stem = stem.with_source(key.into_owned(), LexVia::Dictionary);
                chain.tail = NominalTail::Predicate(stem, inflection);
                chain.words.clear();
                chain.rule_id = RULE_NA_REFERENCE;
                return;
            }
        }
        if adnominal && over == Over::Copula {
            let inflection = inflection.clone();
            take_head_ending(chain, &key, inflection);
        }
        return;
    };
    if over == Over::Any && found.over == Over::Copula {
        return;
    }
    let refuses_adjective = found.scope == Scope::Adnominal
        || content.last().is_some_and(Token::is_stated_noun)
        || is_adnominally_modified(tokens, bunsetsu)
        || offers_example(content, function);
    if !adnominal && refuses_adjective {
        return;
    }
    let states = found.form.ends_with(PREDICATE_END);
    if !states && tokens.get(bunsetsu.span.end).is_some_and(is_formal_head) {
        return;
    }
    let inflection = inflection.clone();
    if states {
        let Some(stem) = stem_of(found.form) else { return };
        chain.tail = NominalTail::Predicate(stem.with_source(key.into_owned(), LexVia::Dictionary), inflection);
        chain.words.clear();
    } else {
        chain.tail = NominalTail::None;
        chain.words = vec![NominalWord::plain(found.form, RULE_NA_REFERENCE)];
    }
    chain.rule_id = RULE_NA_REFERENCE;
}
