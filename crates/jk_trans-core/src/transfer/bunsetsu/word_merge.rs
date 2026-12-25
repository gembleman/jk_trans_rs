use crate::transfer::lexicon::{WordRole, word_role};
use crate::sahen_passive::{SahenPassive, SahenPassiveForm};
use crate::sense_keys;
use crate::verb_transitivity::Transitivity;
use crate::token::{CType, RetagMark, chai_nai_iru_at, ctype, joined_surface, pos, te_wa_at};
use crate::ja_form::{CForm, JaForm};
use crate::transfer::context::punct::is_exclamation_surface;
use crate::transfer::grammar::nominal_chain::reading::{
    KanjiCounterReading, dictionary_free_kanji_counter_reading, is_counter_pos, kanji_counter_unit,
    kanji_numeral_run, numeral_head_len, numeral_span_accepted, person_gloss_over_side_hou,
    rowless_counter_forms_headword, sino_numeral_reading,
};
use crate::transfer::lexicon::{
    SelectionQuery, SpanSource, lemma_phrase_span_lengths, log_span_reject,
    log_span_reject_with_rows, lookup_lemma_phrase_entry, span_inside_longer_word,
};
use crate::transfer::pattern_trace::{self, Outcome, Phase, Record};
use crate::transfer::rule_log::{self, SpanSite, SpanVeto};
use super::*;
use crate::transfer::grammar::verb_chain_closes_in_conditional_good;
use crate::conjugate::{PredKind, StemFocus};
use crate::dictionary::RowHandle;
use crate::gloss_shape::{self, GlossShape};
use crate::semantic_class::{self, SemClass, class_by_name, has_exact_lemma};
use crate::transfer::orphan_hosts::fact_cell;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup};
use crate::transfer::table_eval::columns::LexemeIn;
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    COMPOUND_GATE_REF, CompoundGateRowIn, NI_ADVERB_BLOCK_REF, NiAdverbBlockRowIn,
};
use jk_trans_rules_ir::generate_schema::{
    CompoundGate, CompoundGateCond, NiAdverbCond, Truth,
};
use std::cell::OnceCell;

pub fn starts_content(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::ADNOMINAL)
        || token.is(pos::CONJUNCTION)
        || token.is(pos::INTERJECTION)
        || token.is(pos::PREFIX)
}

pub fn is_function_word(token: &Token) -> bool {
    token.is(pos::PARTICLE)
        || token.is(pos::AUX_VERB)
        || token.is(pos::SUFFIX_ADJECTIVAL)
        || token.is(pos::SUFFIX_VERBAL)
}

pub fn starts_rashii_without_noun(tokens: &[Token], at: usize) -> bool {
    tokens[at].is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい")
        && tokens[at].form.is_plain(JaForm::Continuative)
        && at
            .checked_sub(1)
            .is_some_and(|before| {
                tokens[before].is(pos::PARTICLE)
                    || tokens[before].is(pos::ADVERB)
                    || (tokens[before].is_da_aux() && tokens[before].surface.as_ref() == "に")
            })
}

pub fn is_suru_host(token: &Token) -> bool {
    is_suru_capable_noun(token) || is_merged_sahen_suffix(token)
}

pub fn is_numeral_counter_suru_host(
    tokens: &[Token],
    content_start: usize,
    counter: usize,
) -> bool {
    let unit_token = &tokens[counter];
    if !is_counter_pos(unit_token) {
        return false;
    }
    let Some(run_start) = (content_start..counter)
        .rev()
        .take_while(|&index| tokens[index].is(pos::NOUN_NUMERAL))
        .last()
    else {
        return false;
    };
    let Some((value, run_len)) = kanji_numeral_run(tokens, run_start) else {
        return false;
    };
    let Some(unit) = kanji_counter_unit(unit_token).filter(|_| run_start + run_len == counter) else {
        return false;
    };
    let number = sino_numeral_reading(value);
    match dictionary_free_kanji_counter_reading(tokens, counter, value) {
        Some(KanjiCounterReading::Read(reading)) => {
            reading.len == 1 && reading.korean == format!("{number}{unit}")
        }
        Some(KanjiCounterReading::OrdinalMeUnitLookup) => false,
        None => {
            let span = &tokens[run_start..=counter];
            rowless_counter_forms_headword(unit_token, &number, &unit, span)
        }
    }
}

fn is_suru_host_run_token(token: &Token) -> bool {
    token.is(pos::NOUN) || token.is(pos::PREFIX) || token.is(pos::SUFFIX)
}

fn starts_suru_host(token: &Token) -> bool {
    !token.is(pos::SUFFIX)
}

fn find_suru_host<T>(
    tokens: &[Token],
    mut found: impl FnMut(&str, usize) -> Option<T>,
) -> Option<T> {
    let run_len = tokens.iter().rev().take_while(|token| is_suru_host_run_token(token)).count();
    let run = &tokens[tokens.len() - run_len..];
    let text: &str = &joined_surface(run);
    let mut suffix_start = 0;
    run.iter().enumerate().find_map(|(start, token)| {
        let suffix = &text[suffix_start..];
        suffix_start += token.surface.as_ref().len();
        let lemma = (start + 1 == run.len()).then(|| token.lemma_base());
        [Some(suffix), lemma]
            .into_iter()
            .flatten()
            .filter(|_| starts_suru_host(token))
            .filter(|host| crate::suru_noun::is_suru_verb_noun(host))
            .find_map(|host| found(host, start))
    })
}

pub fn sahen_host_passive_form(tokens: &[Token]) -> Option<SahenPassive> {
    find_suru_host(tokens, |host, start| {
        crate::sahen_passive::passive_of_host(host)
            .filter(|row| start == 0 || !matches!(row.form, SahenPassiveForm::Lexical(_)))
    })
}

pub fn sahen_host_transitivity(tokens: &[Token]) -> Option<Transitivity> {
    find_suru_host(tokens, |host, _| Some(crate::verb_transitivity::transitivity_of_verb(host))).flatten()
}

pub fn sahen_host_causes(tokens: &[Token]) -> bool {
    find_suru_host(tokens, |host, _| {
        crate::sahen_causing_noun::is_causing_noun(host).then_some(())
    })
    .is_some()
}

pub fn ends_in_suru_verb_noun(tokens: &[Token]) -> bool {
    let run_len = tokens.iter().rev().take_while(|token| is_suru_host_run_token(token)).count();
    let run = &tokens[tokens.len() - run_len..];
    let text: &str = &joined_surface(run);
    let mut suffix_start = text.len();
    run.iter().rev().enumerate().any(|(taken, token)| {
        suffix_start -= token.surface.as_ref().len();
        let single_token_headword = taken == 0 && crate::suru_noun::is_suru_verb_noun(token.lemma_base());
        starts_suru_host(token)
            && (single_token_headword || crate::suru_noun::is_suru_verb_noun(&text[suffix_start..]))
    })
}

pub fn is_nasaru_verb(token: &Token) -> bool {
    token.is_lemma(pos::VERB_NON_INDEPENDENT, "為さる")
}

pub fn is_nasaru_after_renyou(verb: &Token, nasaru: &Token) -> bool {
    is_nasaru_verb(nasaru) && verb.form.is_stem_continuative()
}

pub fn is_dekiru_verb(token: &Token) -> bool {
    token.is_lemma(pos::VERB_NON_INDEPENDENT, "出来る")
        && !token.is_lemma(pos::VERB_NON_INDEPENDENT, sense_keys::DEKIRU_SAENGGIDA)
}

pub struct CompoundPosition {
    pub te_kuru: bool,
    pub after_wo: bool,
    pub after_sahen_noun: bool,
    pub nominal_sugi_after_tte: bool,
    pub after_tsuki_quantity: bool,
}

pub fn merges_compound_verb(
    dictionary: Option<&Dictionary>,
    previous: &Token,
    next: &Token,
    position: &CompoundPosition,
) -> bool {
    let joined = OnceCell::new();
    let content = OnceCell::new();
    let judge = |cond: CompoundGateCond| match cond {
        CompoundGateCond::TeKuru => position.te_kuru,
        CompoundGateCond::AfterWo => position.after_wo,
        CompoundGateCond::AfterSahenNoun => position.after_sahen_noun,
        CompoundGateCond::NominalSugiAfterTte => position.nominal_sugi_after_tte,
        CompoundGateCond::TsukiAfterQuantity => position.after_tsuki_quantity,
        CompoundGateCond::AuxIrrealis => next.form.is(JaForm::Irrealis),
        CompoundGateCond::HasDictionary => dictionary.is_some(),
        CompoundGateCond::VerbRenyou => is_renyou_verb(previous),
        CompoundGateCond::VerbRenyouSurface => {
            previous.is(pos::VERB) && previous.has_continuative_surface()
        }
        CompoundGateCond::AdjectiveStem => is_adjective_stem(previous),
        CompoundGateCond::DasuPotentialForm => is_dasu_potential_form(next),
        CompoundGateCond::DasuJoined => {
            dictionary.is_some_and(|dict| dasu_joined_predicate(dict, previous))
        }
        CompoundGateCond::Joined => *joined.get_or_init(|| {
            dictionary.is_some_and(|dict| {
                joined_compound_verb_entry(dict, &previous.surface, next).is_some()
            })
        }),
        CompoundGateCond::ContentPredicate => {
            *content.get_or_init(|| {
                dictionary.is_some_and(|dict| is_content_predicate(dict, previous))
            })
        }
    };
    compound_gate(next, previous, &judge) == CompoundGate::Merge
}

fn is_renyou_verb(token: &Token) -> bool {
    token.is(pos::VERB) && token.form.is_stem_continuative()
}

fn is_adjective_stem(token: &Token) -> bool {
    (token.is_nai_adjective() && token.form.is_plain(JaForm::Stem))
        || (token.is(pos::ADJECTIVE) && token.form.is_plain(JaForm::Stem))
        || is_easy_hard_stem(token)
        || token.is(pos::ADJECTIVAL_NOUN_GENERAL)
        || token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
}

fn dasu_joined_predicate(dictionary: &Dictionary, previous: &Token) -> bool {
    let compound = format!("{}出す", previous.surface);
    dictionary
        .lookup(&compound, &previous.pos)
        .is_some_and(|entry| entry.shape.has(GlossShape::PREDICATE))
}

fn is_content_predicate(dictionary: &Dictionary, previous: &Token) -> bool {
    peek_content_word(dictionary, previous).is_some_and(|entry| {
        entry.shape.has(GlossShape::PREDICATE) && !entry.shape.has(GlossShape::PUNCT)
    })
}

fn compound_gate(
    next: &Token,
    previous: &Token,
    judge: &dyn Fn(CompoundGateCond) -> bool,
) -> CompoundGate {
    let class_holds = |token: &Token, class| {
        if token.chosen_sense().is_some() {
            semantic_class::has(token.lemma_before_choice(), class)
        } else {
            has_exact_lemma(token, class)
        }
    };
    let next_class =
        |name: &str| class_by_name(name).is_some_and(|class| class_holds(next, class));
    let previous_class =
        |name: &str| class_by_name(name).is_some_and(|class| class_holds(previous, class));
    let input = CompoundGateRowIn {
        aux: LexemeIn { lemma: Some(next.lemma_before_choice()), class: &next_class },
        prev: LexemeIn { lemma: Some(previous.lemma_before_choice()), class: &previous_class },
        fact: fact_cell(judge),
    };
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(COMPOUND_GATE_REF, &input)
    else {
        return CompoundGate::Keep;
    };
    row.out()
}

pub fn is_dasu_potential_form(token: &Token) -> bool {
    token.lemma.as_ref() == "出す" && !token.conjugation_type.is(ctype::GODAN)
}

pub fn is_easy_hard_stem(token: &Token) -> bool {
    token.is(pos::SUFFIX_ADJECTIVAL)
        && token.form.is_plain(JaForm::Stem)
        && token.has_easy_hard_lemma()
}

pub fn merges_easy_hard_sugiru(previous: &Token, next: &Token, after: Option<&Token>) -> bool {
    let verb_renyou = previous.is(pos::VERB) && previous.form.is_stem_continuative();
    let passive_renyou = previous.is_passive_aux()
        && previous.form.is_plain(JaForm::Continuative);
    (verb_renyou || passive_renyou)
        && is_easy_hard_stem(next)
        && after.is_some_and(|sugi| sugi.is(pos::VERB_NON_INDEPENDENT) && sugi.lemma.as_ref() == "過ぎる")
}

pub fn merges_nai_sugiru(previous: &Token, next: &Token, after: Option<&Token>) -> bool {
    let negated_verb = previous.is(pos::VERB)
        && (!previous.is(pos::VERB_NON_INDEPENDENT) || matches!(previous.lemma.as_ref(), "出来る" | "為る"))
        && previous.form.is(JaForm::Irrealis);
    let negated_adjective = previous.is(pos::ADJECTIVE) && previous.form.is_plain(JaForm::Continuative);
    (negated_verb || negated_adjective)
        && next.is_lemma(pos::AUX_VERB, "ない")
        && next.form.is_plain(JaForm::Stem)
        && semantic_class::has_sym(next.surface.sym(), SemClass::NaiSugiruSurface)
        && after.is_some_and(is_excess_word)
}

fn is_excess_word(sugi: &Token) -> bool {
    (sugi.is(pos::VERB_NON_INDEPENDENT) && sugi.lemma.as_ref() == "過ぎる")
        || sugi.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "過ぎ")
}

pub fn is_honorific_verb_aux(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT)
        && semantic_class::has(token.lemma_before_choice(), SemClass::HonorificAuxVerb)
}

pub fn is_honorific_noun_verb_aux(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT)
        && semantic_class::has(token.lemma_before_choice(), SemClass::HonorificNounAuxVerb)
}

pub fn is_humble_suru_aux(token: &Token) -> bool {
    is_honorific_verb_aux(token)
        && !is_honorific_noun_verb_aux(token)
        && !token.form.is(JaForm::Irrealis)
}

pub fn merges_honorific_verb(
    tokens: &[Token],
    content_start: usize,
    previous: &Token,
    next: &Token,
    dictionary: Option<&Dictionary>,
) -> bool {
    let start = &tokens[content_start];
    let has_go_prefix = start.is_go_prefix();
    if has_go_prefix
        && is_humble_suru_aux(next)
        && derives_known_humble_verb(dictionary, previous)
    {
        return true;
    }
    if is_honorific_verb_aux(next)
        && has_go_prefix
        && previous.is(pos::VERB)
        && previous.form.is_stem_continuative()
    {
        return true;
    }
    if is_honorific_noun_verb_aux(next) && is_suru_capable_noun(previous) {
        return true;
    }
    if is_honorific_noun_verb_aux(next) && previous.is_lemma(pos::NOUN, "御覧") {
        return true;
    }
    if next.is_lemma(pos::VERB_NON_INDEPENDENT, "為さる") && previous.is_lemma(pos::NOUN, "御覧") {
        return true;
    }
    false
}

fn renyou_row_ending(last: char) -> Option<(&'static str, &'static str)> {
    Some(match last {
        'き' => ("く", "五段-カ行"),
        'ぎ' => ("ぐ", "五段-ガ行"),
        'し' => ("す", "五段-サ行"),
        'ち' => ("つ", "五段-タ行"),
        'に' => ("ぬ", "五段-ナ行"),
        'び' => ("ぶ", "五段-バ行"),
        'み' => ("む", "五段-マ行"),
        'り' => ("る", "五段-ラ行"),
        'い' => ("う", "五段-ワア行"),
        'け' => ("ける", "下一段-カ行"),
        'げ' => ("げる", "下一段-ガ行"),
        'せ' => ("せる", "下一段-サ行"),
        'で' => ("でる", "下一段-ダ行"),
        'て' => ("てる", "下一段-タ行"),
        'ね' => ("ねる", "下一段-ナ行"),
        'べ' => ("べる", "下一段-バ行"),
        'め' => ("める", "下一段-マ行"),
        'れ' => ("れる", "下一段-ラ行"),
        'え' => ("える", "下一段-ア行"),
        _ => return None,
    })
}

pub fn honorific_noun_verb(noun: &Token) -> Option<Token> {
    if semantic_class::has_sym(noun.lemma.sym(), SemClass::HonorificNiNominal)
        || !noun.surface.chars().any(crate::transfer::lexicon::is_kanji_char)
    {
        return None;
    }
    continuative_noun_verb(noun)
}

pub fn continuative_noun_verb(noun: &Token) -> Option<Token> {
    if !noun.is(pos::NOUN) {
        return None;
    }
    let mut stem_chars = noun.surface.chars();
    let (ending, conjugation_type) = renyou_row_ending(stem_chars.next_back()?)?;
    let verb_stem = stem_chars.as_str();
    if verb_stem.is_empty() {
        return None;
    }
    let lemma = format!("{verb_stem}{ending}");
    Some(Token {
        surface: noun.surface.clone(),
        mecab_surface: noun.mecab_surface.clone(),
        lemma: lemma.into(),
        pos: pos!("動詞-一般"),
        conjugation_type: CType::of(conjugation_type),
        form: CForm::CONTINUATIVE_GENERAL,
        kana: noun.kana.clone(),
        pron: noun.pron.clone(),
        goshu: "和",
        ..Token::default()
    })
}

pub fn is_go_honorific_sahen_noun(prefix: &Token, noun: &Token) -> bool {
    semantic_class::has_sym(prefix.surface.sym(), SemClass::GoHonorificPrefix)
        && is_suru_capable_noun(noun)
        && !semantic_class::has_sym(noun.lemma.sym(), SemClass::HonorificNiNominal)
}

fn is_noun_honorific_ni_naru_tail(after: Option<&Token>) -> bool {
    after.is_none_or(|after| {
        after.is(pos::AUX_VERB)
            || after.is(pos::PARTICLE)
            || after.is(pos::SUPPLEMENTARY_SYMBOL)
            || after.is(pos::NOUN)
    })
}

pub fn derives_known_honorific_verb(dictionary: Option<&Dictionary>, noun: &Token) -> bool {
    known_verb(dictionary, honorific_noun_verb(noun)).is_some()
}

pub fn derives_known_humble_verb(dictionary: Option<&Dictionary>, noun: &Token) -> bool {
    known_humble_verb(dictionary, noun).is_some()
}

pub fn known_humble_verb(dictionary: Option<&Dictionary>, noun: &Token) -> Option<Token> {
    let nominal = semantic_class::has_sym(noun.lemma.sym(), SemClass::HumbleStaysNominal);
    known_verb(dictionary, prefixed_suru_verb(noun)).or_else(|| {
        known_verb(dictionary, continuative_noun_verb(noun).filter(|_| !nominal))
    })
}

pub fn known_continuative_noun_verb(dictionary: &Dictionary, noun: &Token) -> Option<Token> {
    known_verb(Some(dictionary), continuative_noun_verb(noun))
}

fn prefixed_suru_verb(noun: &Token) -> Option<Token> {
    if !noun.is(pos::NOUN) {
        return None;
    }
    Some(Token {
        surface: noun.surface.clone(),
        mecab_surface: noun.mecab_surface.clone(),
        lemma: format!("お{}する", noun.surface).into(),
        pos: pos!("動詞-一般"),
        conjugation_type: CType::of("サ行変格"),
        form: CForm::CONTINUATIVE_GENERAL,
        kana: noun.kana.clone(),
        pron: noun.pron.clone(),
        goshu: "和",
        ..Token::default()
    })
}

fn known_verb(dictionary: Option<&Dictionary>, derived: Option<Token>) -> Option<Token> {
    let has_predicate_gloss = |dictionary: &Dictionary, verb: &Token| {
        peek_content_word(dictionary, verb).is_some_and(|entry| {
            entry.shape.has(GlossShape::PREDICATE)
                && !entry.shape.has(GlossShape::EMPTY)
                && !entry.shape.has(GlossShape::PUNCT)
                && (!entry.shape.has(GlossShape::HAS_SPACE)
                    || gloss_shape::is_inflectable_phrase(entry.korean, PredKind::Action))
        })
    };
    derived.filter(|verb| dictionary.is_some_and(|dictionary| has_predicate_gloss(dictionary, verb)))
}

pub fn has_ni_naru_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(Token::is_ni_case_or_copula)
        && tokens
            .get(index + 1)
            .is_some_and(|naru| naru.is_lemma(pos::VERB_NON_INDEPENDENT, "成る"))
}

fn ni_naru_len(tokens: &[Token], ni_at: usize) -> Option<usize> {
    if has_ni_naru_at(tokens, ni_at) {
        return Some(2);
    }
    let [ni, focus, naru, ..] = tokens.get(ni_at..)? else {
        return None;
    };
    (ni.is_ni_case_or_copula()
        && focus_of_particle(focus).is_some()
        && naru.is_lemma(pos::VERB_NON_INDEPENDENT, "成る"))
    .then_some(3)
}

pub fn without_ni_focus(content: &[Token]) -> Option<[&Token; HONORIFIC_NI_NARU_TOKENS]> {
    match content {
        [prefix, verb, ni, naru] => Some([prefix, verb, ni, naru]),
        [prefix, verb, ni, focus, naru] if focus_of_particle(focus).is_some() => Some([prefix, verb, ni, naru]),
        _ => None,
    }
}

pub fn honorific_ni_naru_len(
    tokens: &[Token],
    origins: Origins,
    index: usize,
    dictionary: Option<&Dictionary>,
) -> Option<usize> {
    let prefix = tokens.get(index)?;
    if !prefix.is_go_prefix() {
        return None;
    }
    let verb = tokens.get(index + 1)?;
    if prefix.surface.as_ref() == "御" && !verb.is(pos::VERB) && verb.surface.as_ref() == "使い" {
        return None;
    }
    let verb_like = (verb.is(pos::VERB) && verb.form.is_stem_continuative())
        || derives_known_honorific_verb(dictionary, verb)
        || is_go_honorific_sahen_noun(prefix, verb);
    if !verb_like {
        return None;
    }
    let len = 2 + ni_naru_len(tokens, index + 2)?;
    if !verb.is(pos::VERB) && !is_noun_honorific_ni_naru_tail(tokens.get(index + len)) {
        return None;
    }
    origins.run_is_joined(index..index + len).then_some(len)
}

pub fn merges_honorific_no_head(tokens: &[Token], origins: Origins, index: usize) -> bool {
    let [prefix, verb, no, head] = tokens.get(index..index + HONORIFIC_NO_HEAD_TOKENS).unwrap_or_default()
    else {
        return false;
    };
    prefix.is_go_prefix()
        && verb.is(pos::VERB)
        && verb.form.is_stem_continuative()
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && head.is(pos::NOUN)
        && semantic_class::has_untagged(&head.lemma, SemClass::HonorificNoHeadNoun)
        && origins.run_is_joined(index..index + HONORIFIC_NO_HEAD_TOKENS - 1)
}

pub fn fixed_predicate_at(
    tokens: &[Token],
    origins: Origins,
    index: usize,
) -> Option<FixedKind> {
    ii_ko_ni_suru_at(tokens, origins, index).or_else(|| tanoshimi_at(tokens, origins, index))
}

fn ii_ko_ni_suru_at(tokens: &[Token], origins: Origins, index: usize) -> Option<FixedKind> {
    let first = tokens.get(index)?;
    let is_ni = |token: &Token| token.is_ni_case_or_copula();
    let is_suru = |token: &Token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る");
    let previous = index.checked_sub(1).map(|at| &tokens[at]);
    let end = index + FixedKind::IiKoNiSuru.token_len();
    let matches_shape = first.is_lemma(pos::ADJECTIVE, "良い")
        && tokens.get(index + 1).is_some_and(|child| child.is(pos::NOUN) && child.surface.as_ref() == "子")
        && tokens.get(index + 2).is_some_and(is_ni)
        && tokens.get(index + 3).is_some_and(is_suru)
        && tokens.get(end).is_none_or(|after| {
            after.is_te_de()
                || (after.is(pos::AUX_VERB)
                    && semantic_class::has_sense_free(&after.lemma, SemClass::TeruTaAux))
                || !(after.is(pos::AUX_VERB) || after.is(pos::VERB))
        })
        && origins.run_is_joined(index..end)
        && previous.is_none_or(|before| !before.is(pos::PREFIX) && !before.is(pos::NOUN) && !before.is_surface(pos::CASE_PARTICLE, "の"));
    matches_shape.then_some(FixedKind::IiKoNiSuru)
}

fn tanoshimi_at(tokens: &[Token], origins: Origins, index: usize) -> Option<FixedKind> {
    let first = tokens.get(index)?;
    let previous = index.checked_sub(1).map(|at| &tokens[at]);
    if !(first.is(pos::NOUN) && first.surface.as_ref() == "楽しみ") {
        return None;
    }
    if previous.is_some_and(|before| {
        before.is_go_prefix()
            || before.is(pos::ADNOMINAL)
            || ((before.is(pos::VERB) || before.is(pos::ADJECTIVE)) && !before.form.is(JaForm::Continuative))
            || before.is_surface(pos::CASE_PARTICLE, "の")
    }) {
        return None;
    }
    let next = tokens.get(index + 1);
    if previous.is_some_and(|before| {
        before.is(pos::PARTICLE)
            && !semantic_class::has_sym(before.surface.sym(), SemClass::ParticleBeforeCopulaSurface)
    }) {
        return None;
    }
    let Some(next) = next else {
        return Some(FixedKind::Tanoshimi);
    };
    if origins.gap_before(index + 1) && !is_punctuation(next) {
        return None;
    }
    let copula_ok = next.is(pos::AUX_VERB)
        && match next.lemma.as_ref() {
            "だ" => semantic_class::has_sym(next.surface.sym(), SemClass::DaCopulaSurface)
                || (next.surface.as_ref() == "な"
                    && tokens.get(index + 2).is_some_and(|after| {
                        after.is(pos::NOUN) || after.is_surface(pos::NOMINALIZING_PARTICLE, "の") || after.is_surface(pos::FINAL_PARTICLE, "の")
                            || after.is_surface(pos::NOMINALIZING_PARTICLE, "ん") || after.is_surface(pos::FINAL_PARTICLE, "ん")
                    })),
            "です" => semantic_class::has_sym(next.surface.sym(), SemClass::DesuCopulaSurface),
            _ => false,
        };
    let particle_ok = next.is(pos::FINAL_PARTICLE)
        && semantic_class::has_sym(next.surface.sym(), SemClass::FinalParticleSurface);
    let terminal_punct = is_punctuation(next) && !next.is(pos::COMMA) && !next.is(pos::BRACKET_OPEN);
    let comma_polite = next.is(pos::COMMA)
        && tokens.get(index + 2).is_some_and(|tail| tail.is_desu_aux() && tail.surface.as_ref() != "でし");
    (terminal_punct || copula_ok || particle_ok || comma_polite).then_some(FixedKind::Tanoshimi)
}

pub fn fixed_predicate_originals(
    tokens: &[Token],
    span: &NormalizedSpan,
    function: &NormalizedSpan,
    kind: FixedKind,
) -> Vec<Bunsetsu> {
    let start = span.start;
    let nominal = |start, content_end, end| {
        Bunsetsu::leaf(start, content_end, end, BunsetsuKind::Nominal, SegRule::Nominal)
    };
    let predicate = |start, content_end, end| {
        Bunsetsu::leaf(start, content_end, end, BunsetsuKind::Predicate, SegRule::Predicate)
    };
    match kind {
        FixedKind::Tanoshimi => vec![nominal(start, start + kind.token_len(), span.end)],
        FixedKind::IiKoNiSuru => {
            debug_assert!(tokens.len() > function.end || function.end == span.end);
            vec![
                predicate(start, start + 1, start + 1),
                nominal(start + 1, start + 2, start + 3),
                predicate(start + 3, start + 4, span.end),
            ]
        }
    }
}

pub fn honorific_ni_naru_originals(span: &NormalizedSpan) -> Vec<Bunsetsu> {
    let noun_end = span.start + HONORIFIC_NI_NARU_TOKENS - 2;
    let naru_at = span.end - 1;
    vec![
        Bunsetsu::leaf(
            span.start,
            noun_end,
            naru_at,
            BunsetsuKind::Nominal,
            SegRule::Nominal,
        ),
        Bunsetsu::one_token_content(
            naru_at,
            span.end,
            BunsetsuKind::Predicate,
            SegRule::Predicate,
        ),
    ]
}

pub fn is_auxiliary_verb_like(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT) || token.is(pos::ADJECTIVE_NON_INDEPENDENT)
}

pub fn focus_of_particle(token: &Token) -> Option<StemFocus> {
    if !token.is(pos::BINDING_PARTICLE) {
        return None;
    }
    match token.lemma.as_str() {
        "は" => Some(StemFocus::Topic),
        "も" => Some(StemFocus::Also),
        _ => None,
    }
}

pub fn is_focusable_auxiliary(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT)
        && semantic_class::has_untagged(&token.lemma, SemClass::FocusableAuxiliaryVerb)
        && token.surface.chars().all(|character| ('ぁ'..='ゟ').contains(&character))
}

fn is_negation_token(token: &Token) -> bool {
    token.is_nai()
        || (token.is(pos::AUX_VERB)
            && semantic_class::has_sense_free(&token.lemma, SemClass::NegationNuZuAux))
        || (token.is_masu_irrealis() && token.surface.as_ref() == "ませ")
}

fn negation_opens_condition(tokens: &[Token], negation: usize) -> bool {
    let surface = tokens[negation].surface.as_ref();
    surface.starts_with("なけれ")
        || surface == "なきゃ"
        || tokens
            .get(negation + 1)
            .is_some_and(|next| {
                next.is_te_de()
                    || (next.is(pos::CONJUNCTIVE_PARTICLE)
                        && semantic_class::has_sense_free(&next.lemma, SemClass::TeBaConjunctive))
            })
}

fn auxiliary_chain(tokens: &[Token], auxiliary: usize) -> &[Token] {
    let rest = &tokens[auxiliary + 1..];
    let length = rest
        .iter()
        .take_while(|token| token.is(pos::AUX_VERB) || token.is_nai_adjective())
        .count();
    &rest[..length]
}

fn auxiliary_ends_in_request(tokens: &[Token], auxiliary: usize) -> bool {
    tokens.get(auxiliary + 1).is_some_and(Token::is_te_de)
        || tokens[auxiliary..]
            .iter()
            .take(3)
            .any(|token| token.form.is(JaForm::Imperative) || token.is_lemma(pos::FINAL_PARTICLE, "たまえ"))
}

fn positive_focus_joins(tokens: &[Token], auxiliary: usize, focus: StemFocus) -> bool {
    !(focus == StemFocus::Also && tokens[auxiliary].is_lemma(pos::VERB, "遣る"))
        && !tokens[auxiliary].surface.ends_with('ん')
        && !auxiliary_ends_in_request(tokens, auxiliary)
}

pub fn focus_spans_auxiliary_chain(tokens: &[Token], auxiliary: usize, focus: StemFocus) -> bool {
    let chain = auxiliary_chain(tokens, auxiliary);
    let negation = chain
        .iter()
        .position(is_negation_token)
        .map(|offset| auxiliary + 1 + offset);
    !chain.iter().any(|token| token.is_lemma(pos::AUX_VERB, "まい"))
        && match negation {
            Some(negation) => !negation_opens_condition(tokens, negation),
            None => positive_focus_joins(tokens, auxiliary, focus),
        }
}

fn is_potential_auxiliary(auxiliary: &Token) -> bool {
    let lemma = auxiliary.lemma_untagged();
    auxiliary.conjugation_type.is(ctype::SHIMO_ICHIDAN) && (!lemma.ends_with('る') || lemma == "遣る")
}

pub fn focus_joins_auxiliary(focus: StemFocus, auxiliary: &Token) -> bool {
    is_focusable_auxiliary(auxiliary) && !(focus == StemFocus::Also && is_potential_auxiliary(auxiliary))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FocusedTe {
    pub focus: StemFocus,
    pub len: usize,
    pub contracted: bool,
}

pub fn te_focus_at(tokens: &[Token], te: usize) -> Option<FocusedTe> {
    if let Some(te_wa) = te_wa_at(tokens, te) {
        let (len, contracted) = (te_wa.len, te_wa.contracted);
        return Some(FocusedTe { focus: StemFocus::Topic, len, contracted });
    }
    let focus = focus_of_particle(tokens.get(te + 1)?)?;
    tokens[te].is_te_de().then_some(FocusedTe { focus, len: 2, contracted: false })
}

pub fn te_focus_joining_auxiliary(tokens: &[Token], te: usize) -> Option<FocusedTe> {
    let te_focus = te_focus_at(tokens, te)?;
    let at = te + te_focus.len;
    let joins = tokens.get(at).is_some_and(|auxiliary| focus_joins_auxiliary(te_focus.focus, auxiliary))
        && focus_spans_auxiliary_chain(tokens, at, te_focus.focus)
        && !chai_nai_iru_at(tokens, te);
    joins.then_some(te_focus)
}

fn te_follows_verb(tokens: &[Token], te: usize) -> bool {
    te >= 1
        && (tokens[te - 1].is(pos::VERB) || tokens[te - 1].is(pos::AUX_VERB))
        && !is_negation_token(&tokens[te - 1])
}

fn follows_dou_concessive(tokens: &[Token], te: usize) -> bool {
    te >= 2 && tokens[te - 2].surface.as_ref() == "どう"
}

pub fn joins_focused_auxiliary(tokens: &[Token], at: usize) -> bool {
    (1..=2).filter_map(|len| at.checked_sub(len)).any(|te| {
        te_focus_joining_auxiliary(tokens, te).is_some_and(|te_focus| te + te_focus.len == at)
            && te_follows_verb(tokens, te)
            && !follows_dou_concessive(tokens, te)
    })
}

pub fn is_adjective_negative_after_renyou(previous: &Token, candidate: &Token) -> bool {
    (previous.is(pos::ADJECTIVE) || previous.is(pos::SUFFIX_ADJECTIVAL))
        && previous.form.is_plain(JaForm::Continuative)
        && candidate.is_nai_adjective()
}

pub fn is_da_auxiliary_de_ja(token: &Token) -> bool {
    token.is_da_aux() && (token.surface.as_ref() == "で" || token.is_fused_copula())
}

pub fn is_de_wa_sequence(tokens: &[Token], at: usize) -> bool {
    let Some(de) = tokens.get(at) else {
        return false;
    };
    let Some(wa) = tokens.get(at + 1) else {
        return false;
    };
    let is_de = de.is_de_copula_or_case();
    is_de && wa.is_lemma(pos::BINDING_PARTICLE, "は")
}

pub fn is_copula_aux_context(tokens: &[Token], function_end: usize) -> bool {
    let Some(previous) = function_end
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
    else {
        return false;
    };
    if is_da_auxiliary_de_ja(previous) {
        return true;
    }
    if previous.is_surface(pos::CASE_PARTICLE, "で")
        && tokens
            .get(function_end)
            .is_some_and(|candidate| candidate.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る"))
    {
        return true;
    }
    if previous.is_surface(pos::CASE_PARTICLE, "で")
        && function_end >= 2
        && tokens.get(function_end).is_some_and(|candidate| {
            candidate.is_lemma(pos::VERB, "いらっしゃる")
        })
    {
        let head = &tokens[function_end - 2];
        let counts_people = head.surface.ends_with('人')
            || semantic_class::has_sym(head.surface.sym(), SemClass::HitoriFutariCountSurface);
        return (head.is(pos::NOUN) && (!head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) || counts_people))
            || head.is(pos::ADJECTIVAL_NOUN)
            || head.is(pos::SUFFIX_NOMINAL);
    }
    if previous.is_lemma(pos::BINDING_PARTICLE, "は") && function_end >= 2 {
        return is_de_wa_sequence(tokens, function_end - 2);
    }
    false
}

fn stays_with_limited_company(tokens: &[Token], content_end: usize, function_end: usize) -> bool {
    matches!(
        &tokens[content_end..=function_end],
        [limit, de, iru]
            if ["だけ", "ばかり", "のみ"].iter().any(|lemma| limit.is_lemma(pos::ADVERBIAL_PARTICLE, lemma))
                && de.is_da_aux()
                && de.surface.as_ref() == "で"
                && iru.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
    )
}

pub fn splits_de_iru(tokens: &[Token], content_end: usize, function_end: usize) -> bool {
    if stays_with_limited_company(tokens, content_end, function_end) {
        return true;
    }
    if function_end != content_end + 1 || content_end == 0 {
        return false;
    }
    let de = &tokens[content_end];
    let head = &tokens[content_end - 1];
    de.is_da_aux()
        && semantic_class::has_sym(de.surface.sym(), SemClass::DeJaSurface)
        && tokens[function_end].is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
        && (head.is(pos::NOUN)
            || head.is(pos::PRONOUN)
            || head.is(pos::SUFFIX_NOMINAL)
            || head.is(pos::SUFFIX_ADJECTIVAL_NOUN)
            || head.is_lemma(pos::ADVERBIAL_PARTICLE, "きり")
            || head.is(pos::ADJECTIVAL_NOUN_TARI)
            || (head.is(pos::ADJECTIVAL_NOUN_GENERAL)
                && !has_exact_lemma(head, SemClass::LikeDislikeAdjective)))
}

pub fn splits_de_miru(tokens: &[Token], content_end: usize, function_end: usize) -> bool {
    if function_end != content_end + 1 || content_end == 0 {
        return false;
    }
    let de = &tokens[content_end];
    let head = &tokens[content_end - 1];
    let miru = &tokens[function_end];
    de.is_da_aux()
        && de.surface.as_ref() == "で"
        && miru.is_lemma(pos::VERB_NON_INDEPENDENT, "見る")
        && (head.is(pos::NOUN)
            || head.is(pos::ADJECTIVAL_NOUN)
            || head.is(pos::PRONOUN)
            || head.is(pos::SUFFIX_ADJECTIVAL_NOUN))
}

pub fn splits_de_aux_verb(tokens: &[Token], content_end: usize, function_end: usize) -> bool {
    let de_at = if function_end == content_end + 1 {
        content_end
    } else if function_end == content_end && content_end >= 2 {
        content_end - 1
    } else {
        return false;
    };
    if de_at == 0 {
        return false;
    }
    let de = &tokens[de_at];
    let head = &tokens[de_at - 1];
    let candidate = &tokens[function_end];
    de.is_da_aux()
        && de.surface.as_ref() == "で"
        && is_auxiliary_verb_like(candidate)
        && !semantic_class::has_untagged(&candidate.lemma, SemClass::ExistenceUntaggedLemma)
        && (!candidate.has_permission_lemma()
            || candidate.form.is(JaForm::Volitional)
            || candidate.form.is(JaForm::Conditional)
            || candidate.form.is_stem_continuative())
        && (head.is(pos::NOUN)
            || head.is(pos::ADJECTIVAL_NOUN)
            || head.is(pos::PRONOUN)
            || head.is(pos::SUFFIX_NOMINAL)
            || head.is(pos::SUFFIX_ADJECTIVAL_NOUN))
}

pub fn precedes_ppanashi(tokens: &[Token], verb_index: usize) -> bool {
    tokens[verb_index].lemma.as_ref() != "貰う"
        && tokens
            .get(verb_index + 1)
            .is_some_and(|next| next.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し"))
}

pub fn splits_ppanashi_copula(tokens: &[Token], function_end: usize) -> bool {
    function_end >= 2
        && is_da_auxiliary_de_ja(&tokens[function_end - 1])
        && tokens[function_end - 2].is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し")
        && !tokens[function_end].is_nai_adjective()
}

pub fn is_spaced_latin_nominal_function(tokens: &[Token], content_end: usize, function_end: usize) -> bool {
    if function_end != content_end || function_end == 0 {
        return false;
    }
    let (Some(previous), Some(candidate)) = (tokens.get(function_end - 1), tokens.get(function_end)) else {
        return false;
    };
    let ends_latin_nominal = (previous.is(pos::NOUN) || previous.is(pos::SYMBOL_CHARACTER))
        && previous.surface.chars().last().is_some_and(|character| character.is_ascii_alphanumeric());
    let joins_nominal = candidate.is(pos::CASE_PARTICLE)
        || candidate.is(pos::BINDING_PARTICLE)
        || candidate.is(pos::ADVERBIAL_PARTICLE)
        || candidate.is_da_or_desu_aux();
    ends_latin_nominal && joins_nominal
}

pub fn splits_de_wa_aux(tokens: &[Token], function_end: usize) -> bool {
    let Some(candidate) = tokens.get(function_end) else {
        return false;
    };
    function_end >= 3
        && tokens[function_end - 1].is_lemma(pos::BINDING_PARTICLE, "は")
        && (tokens[function_end - 2].is_surface(pos::CASE_PARTICLE, "で")
            || (tokens[function_end - 2].is_da_aux()
                && tokens[function_end - 2].surface.as_ref() == "で"))
        && is_auxiliary_verb_like(candidate)
        && !candidate.has_nai_or_exist_lemma()
        && (candidate.lemma.as_ref() != "行く"
            || candidate.godan_potential_orthography().is_some()
            || lexical_de_wa_iku(tokens, function_end))
}

fn lexical_de_wa_iku(tokens: &[Token], at: usize) -> bool {
    let Some(iku) = tokens.get(at) else {
        return false;
    };
    let Some(head) = at.checked_sub(3).and_then(|index| tokens.get(index)) else {
        return false;
    };
    let after = tokens.get(at + 1);
    iku.conjugation_type.is(ctype::GODAN)
        && (head.is(pos::NOUN)
            || head.is(pos::PRONOUN)
            || head.is(pos::ADJECTIVAL_NOUN)
            || head.is(pos::SUFFIX_NOMINAL)
            || head.is(pos::NOMINALIZING_PARTICLE)
            || head.is(pos::ADVERBIAL_PARTICLE))
        && !after.is_some_and(|negative| {
            iku.form.is(JaForm::Irrealis)
                && negative.is(pos::AUX_VERB)
                && has_exact_lemma(negative, SemClass::ZuNaiAuxLemma)
                && matches!(negative.surface.as_ref(), "ん" | "ン" | "ﾝ")
        })
        && !(iku.form.is_plain(JaForm::Continuative)
            && after.is_some_and(Token::is_te_de))
        && (iku.form != CForm::CONTINUATIVE_SOKUONBIN
            || after.is_some_and(|next| {
                next.is_ta_aux() || next.is_te_de()
            }))
}

pub fn splits_de_yoi(tokens: &[Token], content_end: usize, function_end: usize) -> bool {
    if function_end != content_end + 1 || content_end == 0 {
        return false;
    }
    let de = &tokens[content_end];
    let head = &tokens[content_end - 1];
    let yoi = &tokens[function_end];
    de.is_da_aux()
        && de.surface.as_ref() == "で"
        && ((yoi.has_permission_lemma() && yoi.form.function.ends_clause())
            || closes_conditional_permission(tokens, function_end))
        && (head.is(pos::NOUN)
            || head.is(pos::PRONOUN)
            || head.is(pos::ADJECTIVAL_NOUN)
            || head.is(pos::SUFFIX_NOMINAL)
            || head.is(pos::NOMINALIZING_PARTICLE)
            || head.is(pos::SUFFIX_ADJECTIVAL_NOUN)
            || head.is_surface(pos::ADVERBIAL_PARTICLE, "ずつ"))
}

pub fn closes_conditional_permission(tokens: &[Token], at: usize) -> bool {
    let yoi = &tokens[at];
    yoi.is(pos::ADJECTIVE)
        && yoi.has_permission_or_wide_lemma()
        && (yoi.form == CForm::CONDITIONAL_FUSION
            || tokens.get(at + 1).is_some_and(|closure| {
                (closure.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
                    && yoi.form.is_plain(JaForm::Conditional))
                    || (closure.is_lemma(pos::AUX_VERB, "たら")
                        && closure.form.is_plain(JaForm::Conditional)
                        && yoi.form.is(JaForm::Continuative))
            }))
}

pub fn splits_ari_eru(tokens: &[Token], function_end: usize) -> bool {
    let Some(ari) = tokens.get(function_end) else {
        return false;
    };
    let after_ja_or_wa = function_end
        .checked_sub(1)
        .and_then(|previous| tokens.get(previous))
        .is_some_and(|previous| {
            semantic_class::has_sym(previous.surface.sym(), SemClass::JaJaaWaSurface)
        });
    after_ja_or_wa
        && ari.is_lemma(pos::VERB, "有る")
        && tokens
            .get(function_end + 1)
            .is_some_and(|eru| eru.is(pos::VERB) && eru.lemma.as_ref() == "得る")
}

pub fn permission_lead(tokens: &[Token], at: usize) -> Option<PermissionLead> {
    let token = &tokens[at];
    let follows_non_noun =
        at > 0 && (tokens[at - 1].is(pos::CONJUNCTIVE_PARTICLE) || tokens[at - 1].is(pos::ADVERB));
    if token.is(pos::ADVERBIAL_PARTICLE) && has_exact_lemma(token, SemClass::DakeBakariLemma) {
        Some(PermissionLead::Dake)
    } else if token.is_surface(pos::CASE_PARTICLE, "から") && !follows_non_noun {
        Some(PermissionLead::Kara)
    } else {
        None
    }
}

pub fn splits_te_yokunai(tokens: &[Token], function_end: usize) -> bool {
    let Some(host) = function_end.checked_sub(2).and_then(|at| tokens.get(at)) else {
        return false;
    };
    let (te, yoku) = (&tokens[function_end - 1], &tokens[function_end]);
    te.is_te_de()
        && !host.has_nai_or_aru_lemma()
        && yoku.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "良い")
        && yoku.form.is_plain(JaForm::Continuative)
        && tokens.get(function_end + 1).is_some_and(|nai| nai.is_nai_adjective())
}

pub fn splits_lead_de_yoi(tokens: &[Token], function_end: usize) -> bool {
    let Some(candidate) = tokens.get(function_end) else {
        return false;
    };
    function_end >= 2
        && (candidate.has_permission_lemma() || closes_conditional_permission(tokens, function_end))
        && (tokens[function_end - 1].is_surface(pos::CASE_PARTICLE, "で")
            || (tokens[function_end - 1].is_da_aux()
                && tokens[function_end - 1].surface.as_ref() == "で"))
        && permission_lead(tokens, function_end - 2).is_some()
}

fn follows_open_clause_across_gap(
    tokens: &[Token],
    index: usize,
    phrase_end: usize,
    phrase: &str,
) -> bool {
    let reads_as_verb = semantic_class::has(phrase, SemClass::SentenceAloneVerbReadingPhrase);
    let Some(at) = tokens[..index].iter().rposition(|token| {
        !is_punctuation(token) || token.is_sentence_end_mark() || token.is(pos::BRACKET_OPEN)
    }) else {
        return false;
    };
    let token = &tokens[at];
    let topic_comma = token.is(pos::BINDING_PARTICLE) && tokens[at + 1].is(pos::COMMA);
    !is_quoted_before_particle(tokens, phrase_end)
        && (token.is_te_de() || (reads_as_verb && (token.is(pos::CASE_PARTICLE) || topic_comma)))
}

fn is_quoted_before_particle(tokens: &[Token], phrase_end: usize) -> bool {
    tokens[phrase_end..]
        .iter()
        .find(|token| !is_punctuation(token))
        .is_some_and(Token::is_quote_particle)
}

fn is_sentence_final_tail(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE) || token.is_explanatory_no() || token.is_da_or_desu_aux()
}

fn final_tail_end(tokens: &[Token], from: usize) -> Option<usize> {
    let tail_len = tokens[from..].iter().take_while(|token| is_sentence_final_tail(token)).count();
    let tail_end = from + tail_len;
    let closes = tokens.get(tail_end).is_none_or(is_punctuation)
        || tokens[tail_end - 1].is(pos::FINAL_PARTICLE);
    (tail_len > 0 && closes).then_some(tail_end)
}

pub fn sentence_alone_tail_end(tokens: &[Token], index: usize, k: usize) -> Option<usize> {
    let surface = joined_surface(&tokens[index..index + k]);
    semantic_class::has(&surface, SemClass::SentenceAloneVerbReadingPhrase)
        .then(|| final_tail_end(tokens, index + k))
        .flatten()
}

fn sentence_alone_phrase_blocked(tokens: &[Token], index: usize, k: usize) -> bool {
    let surface = joined_surface(&tokens[index..index + k]);
    let (needs_end, needs_bang) = match &*surface {
        "やった" => (true, true),
        phrase if semantic_class::has(phrase, SemClass::SentenceAloneBarePhrase) => (false, false),
        phrase if semantic_class::has(phrase, SemClass::SentenceAloneEndPhrase) => (true, false),
        _ => return false,
    };
    let previous_ok = index == 0
        || (is_punctuation(&tokens[index - 1])
            && !follows_open_clause_across_gap(tokens, index, index + k, &surface))
        || (surface.starts_with("いい加減") && tokens[index - 1].surface.as_ref() == "もう");
    let felt_good = tokens[index].lemma.as_ref() == "良い_좋다";
    let next = tokens.get(index + k);
    let next_ok = !needs_end
        || next.is_none_or(is_punctuation)
        || sentence_alone_tail_end(tokens, index, k).is_some();
    let bang_ok = !needs_bang
        || next.is_some_and(|next| is_exclamation_surface(next.surface.as_ref()));
    felt_good || !(previous_ok && next_ok && bang_ok)
}

pub fn ato_after_modifier(tokens: &[Token], index: usize) -> bool {
    let Some(previous) = index.checked_sub(1).and_then(|i| tokens.get(i)) else {
        return false;
    };
    if previous.is_surface(pos::CASE_PARTICLE, "の") {
        return true;
    }
    (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::AUX_VERB))
        && previous.form.function.ends_clause()
        && !previous.is_desu_aux()
        && !previous.is_masu()
}

fn mama_ja_wa_blocked(tokens: &[Token], index: usize, k: usize) -> bool {
    let bare = semantic_class::has_sym(tokens[index].surface.sym(), SemClass::MamaNmamaSurface);
    if bare && !index.checked_sub(1).and_then(|i| tokens.get(i)).is_some_and(Token::is_plain_adnominal_predicate) {
        return true;
    }
    tokens.get(index + k).is_some_and(|next| {
        next.has_nai_or_aru_lemma() || next.surface.starts_with("なか") || next.surface.starts_with("なけ")
    })
}

fn ni_adverb_holds(tokens: &[Token], index: usize, k: usize, surface: &str) -> bool {
    let previous = index.checked_sub(1).and_then(|i| tokens.get(i));
    let fact = |cond: NiAdverbCond| match cond {
        NiAdverbCond::PrevNo => previous.is_some_and(|p| p.is_surface(pos::CASE_PARTICLE, "の")),
        NiAdverbCond::PrevAdnominalPredicate => previous.is_some_and(Token::is_plain_adnominal_predicate),
        NiAdverbCond::PrevPredicate => previous.is_some_and(|p| {
            p.is(pos::VERB) || p.is(pos::ADJECTIVE) || p.is(pos::AUX_VERB)
        }),
        NiAdverbCond::PrevPunctOrStart => index == 0 || previous.is_some_and(is_punctuation),
        NiAdverbCond::PrevMadeParticle => {
            previous.is_some_and(|p| p.is_surface(pos::ADVERBIAL_PARTICLE, "まで"))
        }
    };
    let no_class = |_: &str| false;
    let input = NiAdverbBlockRowIn {
        phrase: surface,
        next: LexemeIn {
            lemma: tokens.get(index + k).map(|next| next.lemma.as_ref()),
            class: &no_class,
        },
        fact: fact_cell(&fact),
    };
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(NI_ADVERB_BLOCK_REF, &input)
    else {
        return false;
    };
    matches!(row.out(), Truth::Holds)
}

fn ni_adverb_blocked(tokens: &[Token], index: usize, k: usize) -> bool {
    let last = &tokens[index + k - 1];
    if semantic_class::has_sym(last.surface.sym(), SemClass::JaWaSurface)
        && tokens[index..index + k]
            .iter()
            .any(|t| semantic_class::has_sym(t.surface.sym(), SemClass::MamaNmamaSurface))
    {
        return mama_ja_wa_blocked(tokens, index, k);
    }
    if !semantic_class::has_sym(last.surface.sym(), SemClass::NiDeSurface) {
        return false;
    }
    let surface = joined_surface(&tokens[index..index + k]);
    let next_lemma =tokens.get(index + k).map_or("", |next| next.lemma.as_ref());
    if surface.ends_with("ままで") {
        let copula_aru = tokens[index + k - 1].is(pos::AUX_VERB) && next_lemma == "有る";
        let particle_next = tokens
            .get(index + k)
            .is_some_and(|next| semantic_class::has_sym(next.surface.sym(), SemClass::MoWaSurface));
        let de_iru = next_lemma == "居る" && tokens[index + k - 1].is(pos::AUX_VERB);
        if copula_aru || particle_next || de_iru {
            return true;
        }
    }
    ni_adverb_holds(tokens, index, k, &surface)
}

pub fn is_filler_sa_before_comma(tokens: &[Token], at: usize) -> bool {
    tokens.get(at).is_some_and(|sa| {
        (sa.is(pos::FINAL_PARTICLE) || sa.is(pos::INTERJECTION))
            && semantic_class::has_sym(sa.surface.sym(), SemClass::OrphanInterjectionalSaSurface)
    }) && tokens.get(at + 1).is_some_and(|after| after.is(pos::COMMA))
}

fn phrase_context_blocked(tokens: &[Token], index: usize, k: usize) -> bool {
    let first = &tokens[index];
    if first.is_appearance_sou() {
        return true;
    }
    if semantic_class::has_sym(first.surface.sym(), SemClass::AtoSurface)
        && k == 2
        && tokens
            .get(index + k)
            .is_some_and(Token::has_permission_lemma)
    {
        return true;
    }
    if semantic_class::has_sym(first.surface.sym(), SemClass::AtoSurface)
        && k == 2
        && ato_after_modifier(tokens, index)
    {
        return true;
    }
    if first.surface.as_ref() == "また"
        && k == 2
        && tokens.get(index + k).is_some_and(|next| next.is(pos::COMMA))
    {
        return true;
    }
    if semantic_class::has_sym(first.surface.sym(), SemClass::AssaSurface)
        && k == 2
        && tokens[index + 1].surface.as_ref() == "と"
        && tokens.get(index + k).is_some_and(|next| next.is_say_verb())
    {
        return true;
    }
    if negated_verb_governs_copula_quote(tokens, index, k) {
        return true;
    }
    if sentence_alone_phrase_blocked(tokens, index, k) || ni_adverb_blocked(tokens, index, k) {
        return true;
    }
    if dokoro_phrase_yields(tokens, index, k) {
        return true;
    }
    if !semantic_class::has_sym(first.surface.sym(), SemClass::TokoroSuSonoSurface) {
        return false;
    }
    let surface = joined_surface(&tokens[index..index + k]);
    let next = tokens.get(index + k);
    match &*surface {
        phrase if semantic_class::has(phrase, SemClass::TokoroGaSurface) => {
            let previous_ok = index == 0 || is_punctuation(&tokens[index - 1]);
            let next_ok = next.is_none_or(|next| {
                is_punctuation(next)
                    || next.is(pos::NOUN)
                    || next.is(pos::PRONOUN)
                    || next.is(pos::ADVERB)
                    || next.is(pos::ADNOMINAL)
                    || next.is(pos::INTERJECTION)
                    || next.is(pos::CONJUNCTION)
            }) || is_filler_sa_before_comma(tokens, index + k);
            !(previous_ok && next_ok)
        }
        phrase if semantic_class::has(phrase, SemClass::SonouchiSurface) => {
            next.is_some_and(|next| {
                next.is_surface(pos::CASE_PARTICLE, "の")
                    || next.is(pos::NOUN_NUMERAL)
                    || next.is(pos::COMMA)
                    || next.is(pos::BINDING_PARTICLE)
            })
        }
        _ => false,
    }
}

fn dokoro_phrase_yields(tokens: &[Token], index: usize, k: usize) -> bool {
    let end = index + k;
    if tokens[end - 1].surface.as_ref() != "どころ" || tokens[index].is(pos::PRONOUN) {
        return false;
    }
    match &tokens[end..] {
        [ka, after, ..] if ka.surface.as_ref() == "か" && ka.is(pos::PARTICLE) => {
            !after.is(pos::PARTICLE)
                && after.surface.as_ref() != "どう"
                && (!is_punctuation(after) || after.is(pos::COMMA))
        }
        [ja, after, ..] if ja.is_fused_copula() => after.is_nai() || after.has_nai_or_aru_lemma(),
        [_, _, after, ..] if is_de_wa_sequence(tokens, end) => {
            after.is_nai() || after.has_nai_or_aru_lemma()
        }
        _ => false,
    }
}

fn negated_verb_governs_copula_quote(tokens: &[Token], index: usize, k: usize) -> bool {
    use crate::transfer::grammar::predicate_chain as chain;
    let [verb, negation] = &tokens[index..index + k] else {
        return false;
    };
    index >= 2
        && chain::is_to_particle(&tokens[index - 1])
        && tokens[index - 2].is_da_or_desu_aux()
        && verb.is(pos::VERB)
        && verb.form.is(JaForm::Irrealis)
        && chain::quote_verb_licenses_nominal_copula(std::slice::from_ref(verb), &[])
        && negation.is(pos::AUX_VERB)
        && semantic_class::has_sense_free(&negation.lemma, SemClass::NegativeAuxLemma)
        && !next_predicate_licenses_copula_quote(tokens, index + k)
}

fn next_predicate_licenses_copula_quote(tokens: &[Token], from: usize) -> bool {
    use crate::transfer::grammar::predicate_chain as chain;
    for (at, token) in tokens.iter().enumerate().skip(from) {
        if is_punctuation(token) || chain::is_to_particle(token) {
            return false;
        }
        let sahen_head = token.is(pos::NOUN_COMMON_SURU_CAPABLE)
            && tokens.get(at + 1).is_some_and(|suru| suru.is_lemma(pos::VERB, "為る"));
        if sahen_head || token.is(pos::VERB) || token.is(pos::ADJECTIVE) {
            let head_end = if sahen_head { at + 2 } else { at + 1 };
            return chain::quote_verb_licenses_nominal_copula(&tokens[at..head_end], &[]);
        }
    }
    false
}

const DICT_COMPOUND_MAX_TOKENS: usize = 8;

fn span_break(
    tokens: &[Token],
    origins: Origins,
    index: usize,
    offset: usize,
    head_len: usize,
) -> Option<SpanVeto> {
    let token = &tokens[index + offset];
    if offset > 0 && origins.gap_before(index + offset) {
        Some(SpanVeto::SpanGapBefore)
    } else if is_punctuation(token) {
        Some(SpanVeto::SpanPunctuation)
    } else if origins.bars(tokens, index + offset, BoundaryPurpose::SpanLimit) {
        Some(SpanVeto::SpanBoundaryBar)
    } else if token.is(pos::NOUN_NUMERAL) && offset >= head_len {
        Some(SpanVeto::SpanNumeralTail)
    } else if token.mark.retag == Some(RetagMark::IndirectQuestion) {
        Some(SpanVeto::SpanIndirectQuestion)
    } else {
        None
    }
}

fn compound_span_limit(tokens: &[Token], origins: Origins, index: usize, max_k: usize) -> usize {
    let head_len = numeral_head_len(tokens, index);
    (0..max_k)
        .take_while(|&offset| span_break(tokens, origins, index, offset, head_len).is_none())
        .count()
}

fn log_spans_past_limit(
    site: &CompoundSite,
    spelling: Spelling,
    span_limit: usize,
    max_k: usize,
) {
    let CompoundSite { tokens, origins, dictionary, index } = *site;
    if !rule_log::enabled() || span_limit >= max_k {
        return;
    }
    let head_len = numeral_head_len(tokens, index);
    let Some(cause) = span_break(tokens, origins, index, span_limit, head_len) else {
        return;
    };
    for k in (span_limit + 1).max(2)..=max_k {
        let surface: String = (index..index + k).map(|at| spelling.of(&origins, tokens, at)).collect();
        let site = SpanSite::at(origins, index, k);
        let span = &tokens[index..index + k];
        let query = SelectionQuery { span, surface: &surface, source: None };
        log_span_reject_with_rows(dictionary, query, cause, site);
    }
}

fn spans_longest_first(
    base_lengths: u32,
    gap_lengths: u32,
    span_limit: usize,
) -> impl Iterator<Item = (usize, SpanSource)> {
    (2..=span_limit).rev().flat_map(move |k| {
        [(SpanSource::Base, base_lengths), (SpanSource::Gap, gap_lengths)]
            .into_iter()
            .filter(move |&(_, lengths)| lengths & (1 << k) != 0)
            .map(move |(source, _)| (k, source))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Spelling {
    Written,
    Source,
}

pub struct CompoundCandidate {
    pub k: usize,
    pub row: Option<RowHandle>,
    pub sentence_like: bool,
    pub spelling: Spelling,
    pub word_entry: bool,
}

const DICT_COMPOUND_STAGE: &str = "dict_compound";

#[derive(Clone, Copy)]
struct SpanTrace<'a> {
    index: usize,
    k: usize,
    source: SpanSource,
    spelling: Spelling,
    surface: &'a str,
}

impl SpanTrace<'_> {
    fn record(self, event: &str, result: Outcome, detail: impl FnOnce(&mut Record)) {
        pattern_trace::record(|record| {
            record
                .phase(Phase::Scan)
                .event(event)
                .text("stage", DICT_COMPOUND_STAGE)
                .interval("g", self.index, self.index + self.k)
                .text("path", span_source_name(self.source))
                .text("spelling", self.spelling.name())
                .text("key", self.surface)
                .result(result);
            detail(record);
        });
    }
}

fn span_source_name(source: SpanSource) -> &'static str {
    match source {
        SpanSource::Base => "base",
        SpanSource::Gap => "gap",
    }
}

pub fn record_row(record: &mut Record, row: Option<RowHandle>) {
    match row {
        Some(row) => record.number("row", row.order() as usize).text("side", row.side().label()),
        None => record.unavailable("row").unavailable("side"),
    };
}

impl Spelling {
    pub fn name(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Source => "source",
        }
    }

    fn of<'t, 'a: 't>(self, origins: &Origins<'a>, tokens: &'t [Token], at: usize) -> &'t str {
        match self {
            Self::Written => tokens[at].surface.as_str(),
            Self::Source => origins.spelled_surface(tokens, at),
        }
    }
}

pub fn dict_compound_merge_len(
    tokens: &[Token],
    index: usize,
    origins: Origins,
    dictionary: &Dictionary,
) -> Option<CompoundCandidate> {
    let big_vowel_ahead = tokens[index..].iter().take(DICT_COMPOUND_MAX_TOKENS).any(|token| token.mark.big_vowel);
    if big_vowel_ahead
        && let Some(found) = dict_compound_merge_len_spelled(tokens, index, origins, dictionary, Spelling::Source)
    {
        return Some(found);
    }
    dict_compound_merge_len_spelled(tokens, index, origins, dictionary, Spelling::Written)
}

struct JoinedPrefix {
    joined: String,
    ends: [usize; DICT_COMPOUND_MAX_TOKENS],
}

impl JoinedPrefix {
    fn new(
        spelling: Spelling,
        origins: &Origins,
        tokens: &[Token],
        index: usize,
        span_limit: usize,
    ) -> Self {
        let bytes = (index..index + span_limit)
            .map(|at| spelling.of(origins, tokens, at).len())
            .sum();
        let mut joined = String::with_capacity(bytes);
        let mut ends = [0_usize; DICT_COMPOUND_MAX_TOKENS];
        for (offset, end) in ends.iter_mut().enumerate().take(span_limit) {
            joined.push_str(spelling.of(origins, tokens, index + offset));
            *end = joined.len();
        }
        Self { joined, ends }
    }

    fn surface(&self, k: usize) -> &str {
        &self.joined[..self.ends[k - 1]]
    }
}

#[derive(Clone, Copy)]
struct CompoundSite<'a> {
    tokens: &'a [Token],
    origins: Origins<'a>,
    dictionary: &'a Dictionary,
    index: usize,
}

fn span_veto(site: &CompoundSite, k: usize, source: SpanSource) -> Option<SpanVeto> {
    let CompoundSite { tokens, origins, dictionary, index } = *site;
    let span = &tokens[index..index + k];
    let last = &span[k - 1];
    let following = tokens.get(index + k);
    if phrase_context_blocked(tokens, index, k) {
        Some(SpanVeto::PhraseContextBlocked)
    } else if te_mo_permission_head_at(tokens, index) {
        Some(SpanVeto::PermissionHeadAfterTeMo)
    } else if source == SpanSource::Gap
        && span_inside_longer_word(dictionary, tokens, origins, index, k)
    {
        Some(SpanVeto::InsideLongerWord)
    } else if semantic_class::is_juu_extent_suffix(last) {
        Some(SpanVeto::ExtentSuffixTail)
    } else if is_soo_without_to(&span[0], following) {
        Some(SpanVeto::SouWithoutTo)
    } else if ends_in_ka_before_mo(last, following) {
        Some(SpanVeto::KaBeforeMo)
    } else if ends_in_ka_before_trailing_quote(tokens, index + k) {
        Some(SpanVeto::KaBeforeTrailingQuote)
    } else if ends_in_ni_before_kimaru(last, following) {
        Some(SpanVeto::NiBeforeKimaru)
    } else if is_shaped_ni_before_naru(site, k) {
        Some(SpanVeto::ShapedNiBeforeNaru)
    } else if ends_in_renyou_before_light_verb(last, following) {
        Some(SpanVeto::RenyouBeforeLightVerb)
    } else if ends_in_koto_before_frame_tail(tokens, index + k) {
        Some(SpanVeto::KotoBeforeFrameTail)
    } else if ends_in_te_before_te_auxiliary(site, k) {
        Some(SpanVeto::TeBeforeTeAuxiliary)
    } else if is_to_shite_in_noun_phrase(tokens, index, k) {
        Some(SpanVeto::ToShiteInNounPhrase)
    } else if is_state_with_ni_argument(tokens, index, k) {
        Some(SpanVeto::StateWithNiArgument)
    } else {
        None
    }
}

fn is_soo_without_to(first: &Token, following: Option<&Token>) -> bool {
    first.is_appearance_sou()
        && !following.is_some_and(|next| next.is_surface(pos::CASE_PARTICLE, "と"))
}

fn ends_in_ka_before_mo(last: &Token, following: Option<&Token>) -> bool {
    last.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        && following.is_some_and(|next| next.is_surface(pos::BINDING_PARTICLE, "も"))
}

fn ends_in_ka_before_trailing_quote(tokens: &[Token], end: usize) -> bool {
    tokens[end - 1].surface.as_ref() == "か"
        && tokens.get(end).is_some_and(Token::is_to_case_particle)
        && tokens.get(end + 1).is_none_or(is_punctuation)
}

fn is_to_shite_in_noun_phrase(tokens: &[Token], index: usize, k: usize) -> bool {
    let [noun, .., to, shi, te] = &tokens[index..index + k] else {
        return false;
    };
    noun.is(pos::NOUN)
        && to.is_to_case_particle()
        && shi.is_lemma(pos::VERB, crate::teiru_aspect::SAHEN_LIGHT_VERB)
        && te.is_te_de()
        && (tokens.get(index + k).is_some_and(|next| next.is_surface(pos::CASE_PARTICLE, "の"))
            || index.checked_sub(1).is_some_and(|before| {
                let modifier = &tokens[before];
                modifier.is_surface(pos::CASE_PARTICLE, "の")
                    || modifier.is(pos::ADNOMINAL)
                    || modifier.is_plain_adnominal_predicate()
            }))
}

fn is_state_with_ni_argument(tokens: &[Token], index: usize, k: usize) -> bool {
    let [state, de] = &tokens[index..index + k] else {
        return false;
    };
    state.is(pos::ADJECTIVAL_NOUN)
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && index.checked_sub(1).is_some_and(|before| tokens[before].is_ni_case_particle())
}

fn ends_in_ni_before_kimaru(last: &Token, following: Option<&Token>) -> bool {
    last.is_ni_case_or_copula()
        && following.is_some_and(|next| next.is(pos::VERB) && next.lemma.as_ref() == "決まる")
}

fn is_shaped_ni_before_naru(site: &CompoundSite, k: usize) -> bool {
    let CompoundSite { tokens, dictionary, index, .. } = *site;
    let head = &tokens[index];
    k == 2
        && (head.is(pos::NOUN) || head.is(pos::ADJECTIVAL_NOUN))
        && tokens[index + 1].is_da_aux()
        && tokens[index + 1].form == CForm::CONTINUATIVE_NI
        && tokens.get(index + k).is_some_and(|naru| naru.is_lemma(pos::VERB, "成る"))
        && reads_as_state_without_compound(dictionary, head)
}

fn reads_as_state_without_compound(dictionary: &Dictionary, head: &Token) -> bool {
    if head.is(pos::ADJECTIVAL_NOUN) {
        return adjective_naru_stem(dictionary, std::slice::from_ref(head), true).is_some();
    }
    peek_content_word(dictionary, head).is_some()
}

fn ends_in_koto_before_frame_tail(tokens: &[Token], end: usize) -> bool {
    let [.., predicate, koto] = &tokens[..end] else {
        return false;
    };
    let predicate_host = predicate.form.is(JaForm::Adnominal)
        && (predicate.is(pos::VERB) || predicate.is(pos::ADJECTIVE) || predicate.is(pos::AUX_VERB));
    let frame_tail = match &tokens[end..] {
        [da, shi, ..] => {
            da.is_surface(pos::AUX_VERB, "だ") && shi.is_surface(pos::CONJUNCTIVE_PARTICLE, "し")
        }
        _ => false,
    };
    predicate_host && koto.is_koto_noun() && frame_tail
}

fn ends_in_renyou_before_light_verb(last: &Token, following: Option<&Token>) -> bool {
    last.is(pos::VERB)
        && last.form.is_stem_continuative()
        && following.is_some_and(|next| {
            next.is(pos::VERB_NON_INDEPENDENT)
                && crate::transfer::rewrite_table::CommonList::SahenLightVerbs
                    .contains_exact(next.lemma.text())
        })
}

fn ends_in_te_before_te_auxiliary(site: &CompoundSite, k: usize) -> bool {
    let CompoundSite { tokens, origins, dictionary, index } = *site;
    let [first, .., te] = &tokens[index..index + k] else {
        return false;
    };
    let host = &tokens[index + k - 2];
    let light = host.is_lemma(pos::VERB, crate::teiru_aspect::SAHEN_LIGHT_VERB);
    let benefactive = tokens.get(index + k).is_some_and(|next| {
        semantic_class::has(next.lemma_base_untagged(), SemClass::TeBenefactiveAuxLemma)
    });
    let of_manner = semantic_class::has_base(&first.lemma, SemClass::SuruMannerAdverb);
    let keeps_its_predicate = if of_manner { light } else { !light || benefactive };
    host.is(pos::VERB)
        && keeps_its_predicate
        && te.is_te_de()
        && tokens.get(index + k).is_some_and(segment_core::joins_after_te)
        && !heads_negated_compound(tokens, index + k, origins, dictionary)
        && (verb_chain_closes_in_conditional_good(tokens, index + k)
            || !heads_lexical_te_chain(tokens, index + k))
}

fn heads_lexical_te_chain(tokens: &[Token], at: usize) -> bool {
    let next = &tokens[at];
    semantic_class::has(next.lemma_base_untagged(), SemClass::TeComeGoVerbLemma)
        || semantic_class::has(next.lemma_base_untagged(), SemClass::TeMainVerbLemma)
        || heads_lexical_verb_chain(tokens, at)
}

fn is_benefactive_aux_after_te(token: &Token) -> bool {
    token.form.is_plain(JaForm::Continuative)
        && semantic_class::has(token.lemma_base_untagged(), SemClass::TeBenefactiveAuxLemma)
}

fn heads_lexical_verb_chain(tokens: &[Token], at: usize) -> bool {
    if is_benefactive_aux_after_te(&tokens[at]) {
        return false;
    }
    tokens[at + 1..]
        .iter()
        .take_while(|token| token.is(pos::AUX_VERB) || token.is_te_de() || token.is(pos::VERB))
        .filter(|token| token.is(pos::VERB))
        .any(|chained| {
            chained.is_lemma(pos::VERB, "成る")
                || semantic_class::has(chained.lemma_base_untagged(), SemClass::TeComeGoVerbLemma)
        })
}

pub fn heads_negated_compound(
    tokens: &[Token],
    at: usize,
    origins: Origins,
    dictionary: &Dictionary,
) -> bool {
    let [verb, negation, ..] = &tokens[at..] else {
        return false;
    };
    verb.is(pos::VERB)
        && verb.form.is(JaForm::Irrealis)
        && negation.is(pos::AUX_VERB)
        && semantic_class::has_sense_free(&negation.lemma, SemClass::NegationNuZuAux)
        && dict_compound_merge_len(tokens, at, origins, dictionary)
            .is_some_and(|candidate| candidate.k > 2)
}

fn compound_word_role(span: &[Token], following: Option<&Token>) -> WordRole {
    match word_role(span, following) {
        WordRole::Barred if is_honorific_copula_nominal(span, following) => WordRole::Open,
        role => role,
    }
}

fn is_honorific_copula_nominal(span: &[Token], following: Option<&Token>) -> bool {
    matches!(span, [prefix, last]
        if prefix.is_go_prefix()
            && last.is(pos::VERB)
            && has_exact_lemma(last, SemClass::SusumeruLemma))
        && following.is_some_and(|next| next.is_da_or_desu_aux())
}

fn dict_compound_merge_len_spelled(
    tokens: &[Token],
    index: usize,
    origins: Origins,
    dictionary: &Dictionary,
    spelling: Spelling,
) -> Option<CompoundCandidate> {
    let remaining = tokens.len() - index;
    let max_k = remaining.min(DICT_COMPOUND_MAX_TOKENS);
    if max_k < 2 {
        return None;
    }
    let span_limit = compound_span_limit(tokens, origins, index, max_k);
    let site = CompoundSite { tokens, origins, dictionary, index };
    log_spans_past_limit(&site, spelling, span_limit, max_k);
    if span_limit < 2 {
        return None;
    }
    let widest = &tokens[index..index + span_limit];
    let span_surfaces = (index..index + span_limit).map(|at| spelling.of(&origins, tokens, at));
    let phrase_lengths = dictionary.phrase_span_lengths(span_surfaces.clone());
    let lemma_phrase_lengths = lemma_phrase_span_lengths(dictionary, widest);
    let gap_lengths = if dictionary.has_gap() {
        dictionary.gap_span_candidates(span_surfaces.clone())
    } else {
        0
    };
    let base_lengths =
        phrase_lengths | lemma_phrase_lengths | dictionary.word_span_candidates(span_surfaces);
    let ordered_spans = spans_longest_first(base_lengths, gap_lengths, span_limit);
    pattern_trace::record(|record| {
        record
            .phase(Phase::Scan)
            .event("span_scan")
            .text("stage", DICT_COMPOUND_STAGE)
            .interval("g", index, index + span_limit)
            .text("spelling", spelling.name())
            .display("base_lengths", format_args!("{base_lengths:#b}"))
            .display("gap_lengths", format_args!("{gap_lengths:#b}"));
    });
    let mut prefix: Option<JoinedPrefix> = None;
    for (k, source) in ordered_spans {
        let span: &[Token] = &tokens[index..index + k];
        let here = SpanSite::at(origins, index, k);
        let surface = prefix
            .get_or_insert_with(|| JoinedPrefix::new(spelling, &origins, tokens, index, span_limit))
            .surface(k);
        let trace = SpanTrace { index, k, source, spelling, surface };
        if source == SpanSource::Base
            && (phrase_lengths | lemma_phrase_lengths) & (1 << k) == 0
            && !dictionary.has_word(surface)
        {
            trace.record("index_skip", Outcome::Miss, |record| {
                record.reason("word_index_absent");
            });
            continue;
        }
        if let Some(veto) = span_veto(&site, k, source) {
            let query = SelectionQuery { span, surface, source: Some(source.into()) };
            log_span_reject_with_rows(dictionary, query, veto, here);
            trace.record("span_veto", Outcome::Veto, |record| {
                record.reason(<&str>::from(veto));
            });
            continue;
        }
        let word_role = compound_word_role(span, tokens.get(index + k));
        let entry = match source {
            SpanSource::Base => {
                lookup_compound_entry_with_surface(dictionary, span, surface, word_role, here)
                    .or_else(|| {
                        (lemma_phrase_lengths & (1 << k) != 0)
                            .then(|| lookup_lemma_phrase_entry(dictionary, span, word_role, here))
                            .flatten()
                    })
            }
            SpanSource::Gap => {
                lookup_gap_compound_entry(dictionary, span, surface, word_role, here)
            }
        };
        let Some(entry) = entry else {
            trace.record("lookup_miss", Outcome::Miss, |record| {
                record.text("word_role", word_role.into());
            });
            continue;
        };
        trace.record("lookup_hit", Outcome::Hit, |record| {
            record_row(record, entry.row);
            record.text("word_role", word_role.into()).text("ko", entry.korean);
        });
        if !numeral_span_accepted(tokens, index, k, entry.korean) {
            let query = SelectionQuery { span, surface, source: Some(source.into()) };
            log_span_reject(dictionary, query, SpanVeto::NumeralSpanRejected, here);
            trace.record("span_veto", Outcome::Veto, |record| {
                record.reason(<&str>::from(SpanVeto::NumeralSpanRejected));
            });
            continue;
        }
        if person_gloss_over_side_hou(span, entry.korean) {
            let query = SelectionQuery { span, surface, source: Some(source.into()) };
            log_span_reject(dictionary, query, SpanVeto::PersonGlossOverSideHou, here);
            trace.record("span_veto", Outcome::Veto, |record| {
                record.reason(<&str>::from(SpanVeto::PersonGlossOverSideHou));
            });
            continue;
        }
        trace.record("span_selected", Outcome::Selected, |record| {
            record_row(record, entry.row);
            record
                .text("word_role", word_role.into())
                .display("sentence_like", entry.shape.has(GlossShape::SENTENCE));
        });
        return Some(CompoundCandidate {
            k,
            row: entry.row,
            sentence_like: entry.shape.has(GlossShape::SENTENCE),
            spelling,
            word_entry: word_role.is_allowed(),
        });
    }
    None
}

pub fn merges_adj_noun(previous: &Token, next: &Token) -> bool {
    previous.is(pos::ADJECTIVE)
        && previous.form.is_plain(JaForm::Stem)
        && next.is(pos::SUFFIX_NOMINAL)
}

pub fn merges_teki(previous: &Token, next: &Token) -> bool {
    (previous.is(pos::NOUN) || previous.is(pos::SUFFIX_NOMINAL) || previous.is(pos::PRONOUN))
        && next.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "的")
        || is_chick_pair(previous, next)
}

pub fn is_kana_ippai_noun(token: &Token) -> bool {
    token.is_lemma(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE, "一杯")
        && semantic_class::has_sym(token.surface.sym(), SemClass::IppaiSurface)
}

pub fn merges_derived(previous: &Token, next: &Token) -> bool {
    let noun_like = previous.is(pos::NOUN) || previous.is(pos::SUFFIX_NOMINAL) || previous.is(pos::PRONOUN);
    (noun_like && next.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "だらけ")) || is_verb_derived_pair(previous, next)
}

pub fn is_verb_derived_pair(previous: &Token, next: &Token) -> bool {
    let voice_aux = is_voice_aux(previous) && previous.form.is_plain(JaForm::Continuative);
    let e_row_noun = previous.is(pos::NOUN)
        && next.surface.starts_with(['っ', 'ッ'])
        && previous.surface.chars().last().is_some_and(|c| {
            "えけせてねへめれげぜでべぺエケセテネヘメレゲゼデベペ".contains(c)
        });
    (((previous.is(pos::VERB) && previous.form.is_stem_continuative()) || e_row_noun)
        && (next.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し")
            || next.is_lemma(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE, "がてら")))
        || (voice_aux && next.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し"))
}

fn is_voice_aux(token: &Token) -> bool {
    token.is_passive_aux() || token.is_causative_aux()
}

pub fn is_voice_derived_prefix(tokens: &[Token], index: usize) -> bool {
    let Some(head) = tokens.get(index) else {
        return false;
    };
    let auxiliaries = tokens[index + 1..].iter().take_while(|token| is_voice_aux(token)).count();
    let tail = index + 1 + auxiliaries;
    ((head.is(pos::VERB) && head.form.is(JaForm::Irrealis)) || is_voice_aux(head))
        && auxiliaries > 0
        && tokens[tail - 1].form.is_plain(JaForm::Continuative)
        && tokens.get(tail).is_some_and(|next| next.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し"))
        && !tokens
            .get(tail + 1..(tail + 4).min(tokens.len()))
            .unwrap_or(&[])
            .iter()
            .take_while(|after| !(after.is(pos::PARTICLE) || after.is(pos::AUX_VERB) || after.is(pos::SUPPLEMENTARY_SYMBOL)))
            .any(|after| {
                (after.is(pos::VERB) || after.is(pos::ADJECTIVE))
                    && !after.has_nai_or_aru_lemma()
            })
}

pub fn is_chick_pair(previous: &Token, next: &Token) -> bool {
    (previous.is(pos::ADJECTIVAL_NOUN) || previous.is(pos::NOUN))
        && next.is(pos::ADJECTIVAL_NOUN)
        && next.surface.as_ref() == "チック"
}

fn is_nai_idiom_head(token: &Token) -> bool {
    token.is_lemma(pos::NOUN, "勿体") || token.is_lemma(pos::ADVERB, "とんでも")
}

pub fn merges_nai_idiom(previous: &Token, next: &Token) -> bool {
    let adverb_head_before_renyou = previous.is(pos::ADVERB) && next.form.is_stem_continuative();
    is_nai_idiom_head(previous)
        && next.is_lemma_untagged(pos::ADJECTIVE, "無い")
        && !adverb_head_before_renyou
}

pub fn is_renyou_noun_next_token(token: &Token) -> bool {
    ((token.is(pos::NOUN_COMMON) || token.is(pos::NOUN_PROPER)) && !token.is(pos::NOUN_NUMERAL))
        || token.is(pos::SUFFIX_NOMINAL)
}

pub fn prev_blocks_renyou_noun(tokens: &[Token], result: &[Bunsetsu], index: usize) -> bool {
    let Some(previous) = index.checked_sub(1).and_then(|i| tokens.get(i)) else {
        return false;
    };
    let is_copula_ni = previous.is_da_aux() && previous.form == CForm::CONTINUATIVE_NI;
    let is_disallowed_particle = (previous.is(pos::CASE_PARTICLE) && previous.surface.as_ref() != "の")
        || is_copula_ni
        || previous.is(pos::BINDING_PARTICLE)
        || previous.is(pos::ADVERBIAL_PARTICLE);
    if !is_disallowed_particle {
        return false;
    }
    if previous.surface.as_ref() == "に"
        && matches!(
            result.last(),
            Some(previous_bunsetsu)
                if matches!(previous_bunsetsu.rule_id, SegRule::DictCompound | SegRule::DictPhrase)
                    && previous_bunsetsu.function.is_empty()
        )
    {
        return false;
    }
    !matches!(
        result.last(),
        Some(previous_bunsetsu) if previous_bunsetsu.kind == BunsetsuKind::Independent
    )
}
