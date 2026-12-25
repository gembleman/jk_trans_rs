use crate::transfer::bunsetsu::bracketed_host;
use std::borrow::Cow;

use crate::conjugate::ConjOverride;
use crate::dictionary::RowHandle;
use jk_trans_lexicon::lex_record::{LexRecord, SelectStage};
use crate::hada_verb;
use crate::gloss_predicate;
use crate::transfer::benefactive_frame::MorauVoice;
use crate::transfer::layers::StemLayers;
use crate::transfer::lexicon::{
    ContentRow, chosen_sense_row, is_listed_ni_adverb, lookup_gap_word, rows_over_keys,
};
use crate::noun_class::{self, NounClass, NounClassReading};
use crate::transfer::context::punct::{
    COMMA_MARKS, DASH_MARKS, ELLIPSIS_MARKS, is_closing_quote_surface, is_comma_surface,
};
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::HONORIFIC_COPULA_NOUN;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, TableRef};
use crate::transfer::table_eval::{self, RealizationFailure, enum_name};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::table_eval::static_tables::{
    JANAI_ADVERBIAL_LEMMA_REF, JANAI_ADVERBIAL_SURFACE_REF, JanaiNounRow, JanaiNounRowIn,
};
use jk_trans_rules_ir::table_ir::fixed::Realization;
use jk_trans_rules_ir::generate_schema::{CparticleKind, CparticleShape};
use super::*;
use crate::transfer::idiom_value::{Idiom, KeyKind, idiom_value};
use super::copula::{is_nai_sokuon};

pub fn is_toiu_koto_ni(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let Some(koto_index) = bunsetsu.content.end.checked_sub(1) else {
        return false;
    };
    let koto = &tokens[koto_index];
    let [ni] = bunsetsu.function(tokens) else {
        return false;
    };
    koto.is_koto_noun()
        && koto.surface.as_ref() == "こと"
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && koto_index
            .checked_sub(1)
            .and_then(|index| tokens.get(index))
            .is_some_and(|iu| iu.is(pos::VERB) && iu.lemma.as_ref() == "言う")
}

fn orphan_negative_fixed(korean: &str) -> Option<NominalChainMatch> {
    Some(NominalChainMatch::fixed(korean, "chain.orphan_copula_negative").with_effect(ChainEffect::OrphanCopulaNegative))
}

const NEGATION_TO_QUOTE_VERB_CLASSES: [SemClass; 2] =
    [SemClass::QuoteVerbSay, SemClass::QuoteVerbThink];

fn to_opens_quote(tokens: &[Token], segment: &Bunsetsu) -> bool {
    tokens.get(segment.span.end).is_some_and(|after| {
        after.is(pos::VERB)
            && (after.lemma.as_ref() == "為る"
                || semantic_class::has_any_text(
                    after.lemma.text(), &NEGATION_TO_QUOTE_VERB_CLASSES
                ))
    })
}

fn is_orphan_otherwise_condition(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let is_to = |next: &Token| next.is_enumeration_to();
    tokens.get(segment.span.start).is_some_and(|opener| {
        opener.is_de_copula() || opener.is_ja_copula_or_case()
    }) && match span_tokens(tokens, &segment.span) {
        [_, nai, next] => {
            nai.is_nai_adjective()
                && ((nai.form.is(JaForm::Terminal) && is_to(next) && !to_opens_quote(tokens, segment))
                    || (nai.form.is_plain(JaForm::Conditional)
                        && next.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")))
        }
        [_, nai] => {
            nai.is_nai_adjective() && nai.form.fuses_ba()
        }
        _ => false,
    }
}

fn is_ja_nakattara_span(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(
        span_tokens(tokens, &segment.span),
        [ja, nai, tara] if ja.is_ja_copula_or_case() && is_nai_sokuon(nai) && tara.is_tara_aux()
    )
}

fn orphan_condition_phrase(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    if is_orphan_otherwise_condition(tokens, segment) {
        Some("그렇지 않으면")
    } else if is_ja_nakattara_span(tokens, segment) {
        Some("아니라면")
    } else {
        None
    }
}

fn is_ja_nai_te_span(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(
        span_tokens(tokens, &segment.span),
        [ja, nai, te]
            if ja.is_fused_copula()
                && nai.is_nai_adjective()
                && nai.form.is(JaForm::Continuative)
                && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
    )
}

fn opens_sentence_at(tokens: &[Token], start: usize) -> bool {
    start.checked_sub(1).is_none_or(|previous| {
        tokens.get(previous).is_some_and(|mark| {
            mark.is_sentence_end_mark() || mark.is_opening_bracket_mark()
                || (mark.surface.as_ref() == "."
                    && !previous
                        .checked_sub(1)
                        .and_then(|before| tokens.get(before))
                        .is_some_and(|dot| dot.surface.as_ref() == "."))
        })
    })
}

fn is_pause_surface(surface: &str) -> bool {
    !surface.is_empty()
        && surface.chars().all(|c| {
            ELLIPSIS_MARKS.contains(&c) || COMMA_MARKS.contains(&c) || DASH_MARKS.contains(&c)
        })
}

fn opens_sentence_after_pause(tokens: &[Token], start: usize) -> bool {
    let mut at = start;
    while at
        .checked_sub(1)
        .and_then(|before| tokens.get(before))
        .is_some_and(|token| is_pause_surface(token.surface.as_ref()))
    {
        at -= 1;
    }
    opens_sentence_at(tokens, at)
}

fn leading_ja_nai_accepted(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let is_ja_nai = |ja: &Token, nai: &Token| {
        ja.is_ja_copula_or_case() && nai.is_nai_adjective()
    };
    match span_tokens(tokens, &segment.span) {
        [ja, nai, next] => {
            is_ja_nai(ja, nai)
                && (next.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
                    || next.is_surface(pos::CASE_PARTICLE, "と")
                    || next.is_surface(pos::FINAL_PARTICLE, "か")
                    || (next.is(pos::FINAL_PARTICLE)
                        && semantic_class::has_sym(next.lemma.sym(), SemClass::FinalYoNeWaZoNaSa)
                        && !next.has_wave_dash())
                    || next.is_copula(CopulaForm::Polite)
                    || nai.form.is_plain(JaForm::Conditional)
                        && next.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば"))
        }
        [ja, nai] => is_ja_nai(ja, nai),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OrphanTailGate {
    AnyTail,
    WonderTailOnly,
}

fn line_head_tail_gate(tokens: &[Token], segment: &Bunsetsu) -> OrphanTailGate {
    let opens_line = segment.span.start == 0;
    if opens_line && !leading_ja_nai_accepted(tokens, segment) {
        OrphanTailGate::WonderTailOnly
    } else {
        OrphanTailGate::AnyTail
    }
}

fn ends_in_wonder(inflection: &Inflection) -> bool {
    matches!(inflection.frames().last(), Some(ir::Frame::Modal(ir::ModalKind::Wonder)))
}

fn is_shireru_maybe_tail(tokens: &[Token], segment: &Bunsetsu, quote_next: QuoteNextContext<'_>) -> bool {
    let start = segment.span.start;
    quote_next.next_is_shireru()
        && matches!(
            tokens.get(start + 1..segment.span.end),
            Some([nai, ka, mo])
                if nai.is_nai_adjective()
                    && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
                    && mo.is_surface(pos::BINDING_PARTICLE, "も")
        )
}

fn is_ja_nai_ka_mo_tail(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let start = segment.span.start;
    matches!(
        tokens.get(start + 1..segment.span.end),
        Some([nai, ka, mo] | [nai, ka, mo, _])
            if nai.is_nai_adjective()
                && nai.form.is(JaForm::Terminal)
                && (ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") || ka.is_lemma(pos::FINAL_PARTICLE, "か"))
                && mo.is_surface(pos::BINDING_PARTICLE, "も")
    ) && tokens.get(start + 4..segment.span.end).is_none_or(|last| {
        last.is_empty()
            || matches!(last, [fin] if fin.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(fin.lemma.sym(), SemClass::FinalNeYoNa))
    })
}

fn sentence_end_ja_nai_phrase(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let rest = tokens.get(segment.span.start + 1..segment.span.end)?;
    if !matches!(
        rest.first(),
        Some(nai) if nai.is_nai_adjective()
            && nai.form.is(JaForm::Terminal)
    ) {
        return None;
    }
    match rest {
        [_] => Some("아니야"),
        [_, ka] if ka.is_surface(pos::FINAL_PARTICLE, "か") => Some("아니잖아"),
        _ => None,
    }
}

fn orphan_closing_phrase(
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    first: &Token,
    bracket_quote: bool,
) -> Option<&'static str> {
    if bracket_quote {
        return None;
    }
    if is_shireru_maybe_tail(tokens, segment, quote_next) {
        return Some("아닐지도");
    }
    let is_ja = first.is_ja_copula_or_case();
    if is_ja && is_ja_nai_ka_mo_tail(tokens, segment) {
        return Some("아닐지도 몰라");
    }
    if quote_next.is_final() && is_ja {
        return sentence_end_ja_nai_phrase(tokens, segment);
    }
    None
}

fn is_comma_past_negative(
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    inflection: &Inflection,
) -> bool {
    quote_next.is_comma()
        && inflection.tense == Tense::Past
        && inflection.bare_final_mood() == Some(crate::transfer::ir::FinalMood::Declarative)
        && tokens.get(segment.span.start + 1..segment.span.end).is_some_and(|rest| {
            matches!(rest, [nakat, ta]
                if nakat.surface.as_ref() == "なかっ" && ta.is_ta_aux())
        })
}

fn ends_in_negative_continuative(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let before_te = match span_tokens(tokens, &segment.span) {
        [rest @ .., te] if te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") => rest,
        whole => whole,
    };
    before_te.last().is_some_and(|nai| nai.is_nai_adjective() && nai.form.is(JaForm::Continuative))
}

fn corrects_clause_before_comma(
    tokens: &[Token],
    segment: &Bunsetsu,
    head: &Token,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    is_comma_surface(head.surface.as_ref())
        && !opens_sentence_after_pause(tokens, segment.span.start)
        && !quote_next.is_final()
        && ends_in_negative_continuative(tokens, segment)
}

fn whole_span_function_bunsetsu(segment: &Bunsetsu) -> Bunsetsu {
    let (start, end) = (segment.span.start, segment.span.end);
    Bunsetsu::leaf(start, start, end, BunsetsuKind::Nominal, SegRule::Nominal)
}

fn orphan_negative_head_ok(head: &Token, start: usize, bracket_quote: bool) -> bool {
    start == 0
        || (head.is(pos::SUPPLEMENTARY_SYMBOL)
            && (bracket_quote || !matches!(head.surface.as_ref(), ")" | "」" | "』")))
}

pub fn interpret_orphan_copula_negative(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let start = segment.span.start;
    if is_ja_nai_te_span(tokens, segment) && opens_sentence_at(tokens, start) {
        return orphan_negative_fixed("그게 아니라");
    }
    let head = match start.checked_sub(1) {
        Some(previous) => tokens.get(previous)?,
        None => tokens.get(start)?,
    };
    let bracket_quote = start > 0 && is_closing_quote_surface(head.surface.as_ref());
    if !orphan_negative_head_ok(head, start, bracket_quote) {
        return None;
    }
    let first = tokens.get(start)?;
    let condition_phrase = if bracket_quote || !opens_sentence_after_pause(tokens, start) {
        None
    } else {
        orphan_condition_phrase(tokens, segment)
    };
    let starts_copula = first.is_ja_copula_or_case()
        || first.is_surface(pos::CASE_PARTICLE, "で")
        || condition_phrase.is_some();
    if !starts_copula {
        return None;
    }
    if let Some(phrase) = condition_phrase {
        return orphan_negative_fixed(phrase);
    }
    let tail_gate = line_head_tail_gate(tokens, segment);
    if tail_gate == OrphanTailGate::AnyTail
        && let Some(phrase) = orphan_closing_phrase(tokens, segment, quote_next, first, bracket_quote)
    {
        return orphan_negative_fixed(phrase);
    }
    let synthetic = whole_span_function_bunsetsu(segment);
    let (particles, tail) = interpret_function_part(origins, tokens, &synthetic, head, quote_next)?;
    if !particles.is_empty() {
        return None;
    }
    let NominalTail::Copula(inflection) = &tail else {
        return None;
    };
    if inflection.polarity != Polarity::Negative {
        return None;
    }
    let corrects_before = is_comma_past_negative(tokens, segment, quote_next, inflection)
        || corrects_clause_before_comma(tokens, segment, head, quote_next);
    if !bracket_quote && corrects_before {
        return orphan_negative_fixed("아니");
    }
    if tail_gate == OrphanTailGate::WonderTailOnly && !ends_in_wonder(inflection) {
        return None;
    }
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        words: Vec::new(),
        particles,
        tail,
        rule_id: "chain.orphan_copula_negative",
        effect: if bracket_quote { ChainEffect::BracketNegCopula } else { ChainEffect::OrphanCopulaNegative },
    })
}

pub fn interpret_orphan_de_wa_aru(
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let previous = tokens.get(segment.span.start.checked_sub(1)?)?;
    if !previous.is(pos::SUPPLEMENTARY_SYMBOL) || semantic_class::has_sym(previous.surface.sym(), SemClass::ClosingQuoteBracketMark) {
        return None;
    }
    let all = span_tokens(tokens, &segment.span);
    let [de, wa, aru, ..] = all else {
        return None;
    };
    if !de.is_de_copula_or_case()
        || !wa.is_lemma(pos::BINDING_PARTICLE, "は")
        || !aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
    {
        return None;
    }
    let mut head = de.clone();
    head.pos = pos!("形状詞-一般");
    let mut tail = all.to_vec();
    tail[0].pos = pos!("助動詞");
    tail[0].lemma = "だ".into();
    tail[0].conjugation_type = ctype!("助動詞-ダ");
    tail[0].form = CForm::CONTINUATIVE_GENERAL;
    let inflection = interpret_ja_tail_after_head(&head, &tail, quote_next)?;
    if inflection.ending.typed.copula_body != Some(CopulaBody::ConcessiveShaped) {
        return None;
    }
    Some(NominalChainMatch {
        words: vec![NominalWord::plain("그렇", "chain.orphan_de_wa_aru")],
        tail: NominalTail::Copula(inflection),
        rule_id: "chain.orphan_de_wa_aru",
        ..Default::default()
    })
}

pub fn interpret_symbol_copula(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let start = segment.span.start;
    let head = tokens.get(start.checked_sub(1)?)?;
    let symbol_ok =
        semantic_class::has_sym(head.surface.sym(), SemClass::ClosingOrPercentMark);
    if !head.is(pos::SUPPLEMENTARY_SYMBOL) || !symbol_ok {
        return None;
    }
    let first = tokens.get(start)?;
    let is_copula = first.is_da_or_desu_aux();
    let lone_case_de = first.is_surface(pos::CASE_PARTICLE, "で") && segment.span.end == start + 1;
    let starts_copula = !lone_case_de
        && (first.is_surface(pos::CASE_PARTICLE, "で") || is_copula && !first.is_ja_copula_or_case());
    if let [da, tte] = &tokens[start..segment.span.end]
        && is_copula
        && da.surface.as_ref() == "だ"
        && (tte.is_tte_quote())
        && semantic_class::has_sym(head.surface.sym(), SemClass::ClosingQuoteBracketMark)
        && (quote_next.is_final())
    {
        let inflection = Inflection::plain(FrameEnding::HEARSAY, RULE_SYMBOL_COPULA);
        return Some(NominalChainMatch {
            tail: NominalTail::Copula(inflection),
            rule_id: RULE_SYMBOL_COPULA,
            effect: ChainEffect::SymbolCopula,
            ..Default::default()
        });
    }
    let has_quote = tokens[start..segment.span.end].iter().any(|token| {
        token.is_surface(pos::CASE_PARTICLE, "と") || token.surface.as_ref() == "って"
    });
    if !starts_copula || has_quote {
        return None;
    }
    let synthetic = whole_span_function_bunsetsu(segment);
    let (particles, tail) = interpret_function_part(origins, tokens, &synthetic, head, quote_next)?;
    if !particles.is_empty() {
        return None;
    }
    let NominalTail::Copula(mut inflection) = tail else {
        return None;
    };
    if inflection.polarity != Polarity::Affirmative {
        return None;
    }
    if quote_next.is_comma()
        && inflection.tense == Tense::NonPast
        && inflection.ending.same_shape(FrameEnding::DECLARATIVE)
        && parallel_statement_follows(&tokens[segment.span.end..])
    {
        inflection.replace_ending(ir::AND_FORMAL);
    }
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        words: Vec::new(),
        particles,
        tail: NominalTail::Copula(inflection),
        rule_id: RULE_SYMBOL_COPULA,
        effect: ChainEffect::SymbolCopula,
    })
}

pub const RULE_SYMBOL_COPULA: &str = "chain.symbol_copula";

fn parallel_statement_follows(comma_and_rest: &[Token]) -> bool {
    let rest = comma_and_rest.get(1..).unwrap_or_default();
    let end = rest.iter().position(Token::is_sentence_break_mark);
    if end.is_some_and(|at| rest[at].is_question_mark()) {
        return false;
    }
    let clause = &rest[..end.unwrap_or(rest.len())];
    let predicate = clause.iter().rev().find(|token| {
        !token.is(pos::SUPPLEMENTARY_SYMBOL) && !token.is(pos::FINAL_PARTICLE) && !token.is_ta_aux()
    });
    predicate.is_some_and(|last| {
        last.is_da_or_desu_aux()
            || last.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
            || last.is_nai() && clause.iter().any(Token::opens_negated_copula)
    })
}

pub const RULE_DE_YOKATTA: &str = "chain.de_yokatta";

pub fn interpret_de_yokatta(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let function_start = bunsetsu.content.end;
    let [de, yoi, ta, rest @ ..] = tokens.get(function_start..bunsetsu.function.end)? else {
        return None;
    };
    if !de.is_da_aux()
        || de.surface.as_ref() != "で"
        || yoi.lemma.as_ref() != "良い"
        || yoi.form != CForm::CONTINUATIVE_SOKUONBIN
        || !ta.is_ta_aux()
    {
        return None;
    }
    let desu_follows = rest.first().is_some_and(|desu| {
        desu.is_copula(CopulaForm::Polite)
    });
    let mut synthetic: Vec<Token> = tokens[..function_start].to_vec();
    let mut shortened = bunsetsu.clone();
    if desu_follows {
        shortened.span.end -= 3;
        shortened.function.end -= 3;
    } else {
        let mut da = de.clone();
        da.surface = "だ".into();
        da.form = CForm::TERMINAL_GENERAL;
        synthetic.push(da);
        shortened.span.end -= 2;
        shortened.function.end -= 2;
    }
    synthetic.extend_from_slice(&tokens[function_start + 3..]);
    let mut chain = interpret_nominal_chain(
        origins,
        &synthetic,
        &shortened,
        dictionary,
        quote_next,
        LineRegister::Written,
    )?;
    match chain.tail.clone() {
        NominalTail::Copula(inflection) if chain.particles.is_empty() => {
            chain.particles.push(ParticleKind::GladBecause);
            chain.tail = NominalTail::Copula(inflection);
        }
        NominalTail::Predicate(stem, inflection) if chain.words.is_empty() => {
            let connective = Inflection::plain(
                ir::relation(Rel::Sequence),
                "chain.de_yokatta_shaped",
            );
            let text = crate::transfer::inflection::realize(
                &stem,
                &connective,
                crate::transfer::inflection::Register::Casual,
            )?;
            chain.words = vec![NominalWord::plain(format!("{text} 다행"), "lex.de_yokatta")];
            chain.tail = NominalTail::Copula(inflection);
        }
        _ => return None,
    }
    chain.rule_id = RULE_DE_YOKATTA;
    chain.effect = ChainEffect::Plain;
    Some(chain)
}

pub fn peek_shaped_entry<'d>(dictionary: &'d Dictionary, head: &Token) -> Option<EntryRef<'d>> {
    shaped_entry_row(dictionary, head).map(|row| row.entry)
}

pub fn shaped_entry_row<'d>(dictionary: &'d Dictionary, head: &Token) -> Option<ContentRow<'d>> {
    let pos = shaped_pos(head);
    chosen_sense_row(dictionary, head, pos)
        .or_else(|| shaped_row(dictionary, head, pos).map(ContentRow::unchosen))
        .or_else(|| hada_phrase_row(dictionary, head).map(ContentRow::unchosen))
        .or_else(|| gap_predicate_row(dictionary, head).map(ContentRow::unchosen))
}

fn gap_predicate_row<'d>(dictionary: &'d Dictionary, head: &Token) -> Option<EntryRef<'d>> {
    if !head.is(pos::ADJECTIVAL_NOUN) {
        return None;
    }
    lookup_gap_word(dictionary, head).filter(|entry| entry.shape.has(GlossShape::PREDICATE))
}

fn hada_phrase_row<'d>(dictionary: &'d Dictionary, head: &Token) -> Option<EntryRef<'d>> {
    if head.lemma.as_str() != head.surface.as_ref() {
        return None;
    }
    dictionary
        .phrase(&head.surface)
        .filter(|entry| hada_verb::is_basic_hada_adjective(entry.korean, &head.surface))
}

fn shaped_pos(head: &Token) -> &str {
    if head.is(pos::ADJECTIVAL_NOUN) {
        head.pos.as_str()
    } else {
        SHAPED_POS
    }
}

fn shaped_row<'d>(dictionary: &'d Dictionary, head: &Token, pos: &str) -> Option<EntryRef<'d>> {
    let keys = [head.lemma.as_ref(), head.lemma_base(), head.surface.as_ref()];
    rows_over_keys(dictionary, head, keys, pos)
        .next()
        .filter(|entry| !entry.shape.has(GlossShape::EMPTY) && !entry.shape.has(GlossShape::PUNCT))
}

const EOJEOL_SEPARATOR: char = ' ';
const HADA_SUFFIX: &str = "하다";
const NOMINALIZER_SUFFIX: &str = "함";
const NOUN_GLOSS_POS: &str = "名詞";

fn tari_keys(head: &Token) -> [&str; 3] {
    [head.lemma_untagged(), head.lemma_base_untagged(), head.surface.as_ref()]
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdjectiveGloss {
    Predicate,
    BasicHadaNoun,
    NominalPredicate,
}

#[derive(Clone)]
pub struct ShapedAdjective<'d> {
    pub korean: Cow<'d, str>,
    pub kind: Option<PredKind>,
    pub conj: ConjOverride,
    pub shape: GlossShape,
    pub gloss: AdjectiveGloss,
    pub adverbial: Option<&'d str>,
    pub row: Option<RowHandle>,
}

fn is_predicative_head(head: &Token) -> bool {
    head.is(pos::ADJECTIVAL_NOUN_LIKE) || head.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
}

impl<'d> ShapedAdjective<'d> {
    pub fn of_entry(head: &Token, entry: EntryRef<'d>) -> Option<Self> {
        if entry.shape.has(GlossShape::PREDICATE) {
            return Some(Self {
                korean: Cow::Borrowed(entry.korean),
                kind: entry.kind,
                conj: entry.conj,
                shape: entry.shape,
                gloss: AdjectiveGloss::Predicate,
                adverbial: entry.adverbial,
                row: entry.row,
            });
        }
        Self::of_noun_gloss(head, entry.korean)
            .or_else(|| Self::of_nominal_gloss(head, entry.korean))
            .map(|adjective| Self { row: entry.row, ..adjective })
    }

    pub fn of_nominal_gloss(head: &Token, korean: &str) -> Option<Self> {
        if !is_predicative_head(head) {
            return None;
        }
        let predicate = gloss_predicate::recovered(korean)
            .filter(|predicate| !gloss_shape::is_noun_copula(&predicate.dictionary_form))?;
        Some(Self {
            shape: GlossShape::of(&predicate.dictionary_form),
            korean: Cow::Owned(predicate.dictionary_form),
            kind: Some(predicate.kind),
            conj: ConjOverride::Auto,
            gloss: AdjectiveGloss::NominalPredicate,
            adverbial: None,
            row: None,
        })
    }

    pub fn of_noun_gloss(head: &Token, korean: &str) -> Option<Self> {
        let last_eojeol = korean.rsplit(EOJEOL_SEPARATOR).next()?;
        if !hada_verb::is_basic_hada_adjective(last_eojeol, &head.surface) {
            return None;
        }
        let gloss = format!("{korean}{HADA_SUFFIX}");
        Some(Self {
            shape: GlossShape::of(&gloss),
            korean: Cow::Owned(gloss),
            kind: Some(PredKind::Descriptive),
            conj: ConjOverride::Auto,
            gloss: AdjectiveGloss::BasicHadaNoun,
            adverbial: None,
            row: None,
        })
    }

    pub fn of_tari_head(dictionary: &'d Dictionary, head: &Token) -> Option<Self> {
        Self::of_tari_shaped_row(dictionary, head)
            .or_else(|| Self::of_tari_noun_row(dictionary, head))
            .or_else(|| Self::of_tari_origin(head))
    }

    fn of_tari_shaped_row(dictionary: &'d Dictionary, head: &Token) -> Option<Self> {
        let entry = tari_keys(head).into_iter().find_map(|key| {
            dictionary
                .lookup_typed(key, SHAPED_POS)
                .filter(|entry| entry.korean.ends_with(HADA_SUFFIX))
        })?;
        Self::of_entry(head, entry)
    }

    fn of_tari_noun_row(dictionary: &'d Dictionary, head: &Token) -> Option<Self> {
        let entry =
            tari_keys(head).into_iter().find_map(|key| dictionary.lookup(key, NOUN_GLOSS_POS))?;
        Self::of_noun_gloss(head, entry.korean).or_else(|| {
            let root = entry.korean.strip_suffix(NOMINALIZER_SUFFIX)?;
            Self::of_noun_gloss(head, root)
        })
    }

    fn of_tari_origin(head: &Token) -> Option<Self> {
        Self::of_noun_gloss(head, hada_verb::basic_adjective_named_by(head.lemma_untagged())?)
    }

    pub fn stem(&self) -> Option<Stem> {
        self.stem_of_kind(self.kind.unwrap_or(PredKind::Descriptive))
    }

    fn led_stem(&self, lead: &str) -> Option<Stem> {
        let kind = self.kind.unwrap_or(PredKind::Descriptive);
        Stem::from_dictionary_form_with(&crate::hangul::concat(lead, &self.korean), kind, self.conj)
    }

    pub fn stem_of_kind(&self, kind: PredKind) -> Option<Stem> {
        let mut stem = Stem::from_dictionary_form_with(&self.korean, kind, self.conj)?;
        stem.lex.push(|| LexRecord::of_row(SelectStage::PredicateStem, self.row, &self.korean));
        Some(stem)
    }

    pub fn adverbial_stem(&self) -> Option<Stem> {
        let stem = Stem::from_dictionary_form_with(
            self.adverbial?,
            PredKind::Descriptive,
            ConjOverride::FinishedStem,
        )?;
        Some(stem.with_closed())
    }
}

pub fn shaped_adjective<'d>(
    dictionary: &'d Dictionary,
    head: &Token,
) -> Option<ShapedAdjective<'d>> {
    ShapedAdjective::of_entry(head, shaped_entry_row(dictionary, head)?.realize())
}

fn predicate_shaped_adjective<'d>(
    dictionary: &'d Dictionary,
    head: &Token,
) -> Option<ShapedAdjective<'d>> {
    if contains_punctuation(&head.surface) {
        return None;
    }
    let adjective = shaped_adjective(dictionary, head)?;
    (!adjective.shape.has(GlossShape::NOUN_COPULA)).then_some(adjective)
}

pub fn shaped_adjective_stem(dictionary: &Dictionary, head: &Token) -> Option<Stem> {
    let stem = predicate_shaped_adjective(dictionary, head)?.stem()?;
    matches!(stem.kind, PredKind::Descriptive | PredKind::Existence).then_some(stem)
}

pub struct ShapedYouNiHost {
    pub stem: Stem,
    pub manner: Option<String>,
}

pub fn shaped_you_ni_host(dictionary: &Dictionary, head: &Token) -> Option<ShapedYouNiHost> {
    let adjective = predicate_shaped_adjective(dictionary, head)?;
    let stem = adjective.stem()?;
    (stem.kind != PredKind::Copula)
        .then(|| ShapedYouNiHost { stem, manner: adjective.adverbial.map(str::to_owned) })
}

pub fn demonstrative_adverb_stem(dictionary: &Dictionary, head: &Token) -> Option<Stem> {
    if !head.is(pos::ADVERB) {
        return None;
    }
    let entry = dictionary.lookup(&crate::hangul::concat(head.lemma.as_str(), "だ"), "副詞")?;
    if !entry.shape.has(GlossShape::PREDICATE) {
        return None;
    }
    Stem::from_entry(entry, entry.kind.unwrap_or(PredKind::Descriptive))
        .filter(|stem| stem.kind == PredKind::Descriptive)
}

const COPULA_GLOSS_SUFFIX: &str = "이다";

fn noun_copula_root<'a>(adjective: &'a ShapedAdjective<'_>) -> Option<&'a str> {
    if !adjective.shape.has(GlossShape::NOUN_COPULA) {
        return None;
    }
    adjective.korean.strip_suffix(COPULA_GLOSS_SUFFIX)
}

pub fn kamo_head_base(dictionary: &Dictionary, head: &Token, noun: &str, head_at: usize) -> Stem {
    let lead = &noun[..head_at];
    if head.is(pos::ADJECTIVAL_NOUN_LIKE)
        && let Some(adjective) = shaped_adjective(dictionary, head)
    {
        if let Some(root) = noun_copula_root(&adjective) {
            return kamo_noun_base(&crate::hangul::concat(lead, root));
        }
        if let Some(stem) = adjective.led_stem(lead) {
            return stem;
        }
    }
    kamo_noun_base(noun)
}

pub fn copula_noun<'a>(base: &'a Stem, korean: &'a str) -> &'a str {
    match base.text.strip_suffix('이') {
        Some(noun) if base.kind == PredKind::Copula => noun,
        _ => korean,
    }
}

pub fn kamo_noun_base(korean: &str) -> Stem {
    Stem::new(format!("{korean}이"), PredKind::Copula)
}

pub fn kamo_fused_text(prefix: KamoPrefix, head: &str) -> Option<String> {
    let shape = KamoShape {
        head: KamoHead::Nominal,
        prefix,
        shireru: KamoShireru::NextSegment,
        reading: KamoReading::Conjecture,
        tail: &[],
        ka_surface: true,
        ka_lemma: true,
        no_surface: true,
    };
    let chain = kamo_nominal_from_base(kamo_noun_base(head), head, &shape)?;
    match chain.words.as_slice() {
        [word] => Some(word.korean.clone()),
        _ => None,
    }
}

pub fn interpret_kamo_nominal(
    dictionary: &Dictionary,
    head: &Token,
    korean: &str,
    shape: &KamoShape<'_>,
) -> Option<NominalChainMatch> {
    let base = kamo_head_base(dictionary, head, korean, 0);
    kamo_nominal_from_base(base, korean, shape)
}

pub fn kamo_nominal_from_base(
    base: Stem,
    korean: &str,
    shape: &KamoShape<'_>,
) -> Option<NominalChainMatch> {
    let mut chain = kamo_nominal_chain(base, korean, shape)?;
    if let [word] = chain.words.as_mut_slice() {
        word.derived = Some(DerivedForm::KamoFused { prefix: shape.realized_prefix() });
    }
    Some(chain)
}

fn kamo_nominal_chain(
    base: Stem,
    korean: &str,
    shape: &KamoShape<'_>,
) -> Option<NominalChainMatch> {
    debug_assert_eq!(shape.head, KamoHead::Nominal);
    let next_is_shireru = shape.closes_with_next_segment();
    let prefix = shape.realized_prefix();
    let no_shape = match prefix {
        KamoPrefix::DaTtaNo => Some(KamoNoShape::Past),
        KamoPrefix::JaNaiNo => Some(KamoNoShape::Negative),
        KamoPrefix::JaNaiTtaNo => Some(KamoNoShape::NegativePast),
        KamoPrefix::JaNai => Some(KamoNoShape::NegativeGuess),
        _ => None,
    };
    if let Some(no_shape) = no_shape {
        return kamo_no_shaped(base, korean, no_shape, next_is_shireru, shape.tail);
    }
    let (base, present_form) = match prefix {
        KamoPrefix::DaTta => (base.past(), false),
        KamoPrefix::None => (base, false),
        KamoPrefix::NaNo => (base, true),
        _ => return None,
    };
    kamo_conjecture_from_base(base, present_form, next_is_shireru, shape.tail)
}

#[derive(Clone, Copy)]
pub enum KamoNoShape {
    Past,
    Negative,
    NegativePast,
    NegativeGuess,
}

impl KamoNoShape {
    fn negates(self) -> bool {
        !matches!(self, KamoNoShape::Past)
    }
}

pub fn negated_copula_subject_kind(noun: &str) -> ParticleKind {
    if semantic_class::negated_subject_takes_topic(noun) {
        ParticleKind::Topic
    } else {
        ParticleKind::Subject
    }
}

fn wake_subject(korean: &str) -> String {
    idiom_value(Idiom::WakeSubject, KeyKind::Surface, korean)
        .map(|row| row.korean)
        .map_or_else(|| semantic_class::negated_copula_subject(korean), str::to_owned)
}

const KAMO_NO_SHIRERU: &str = "chain.kamo_nominal_no_shireru";

fn kamo_negated_noun_bare(
    base: &Stem,
    korean: &str,
    shape: KamoNoShape,
    tail: &[Token],
) -> Option<NominalChainMatch> {
    if !tail.is_empty() {
        return None;
    }
    let negated = Stem::new(format!("{} 아니", wake_subject(korean)), PredKind::Descriptive)
        .with_layer(base, Layer::negate(NegKind::Copula, PredKind::Descriptive));
    let (prospective, tense) = match shape {
        KamoNoShape::NegativeGuess => (true, Tense::NonPast),
        KamoNoShape::NegativePast => (false, Tense::Past),
        KamoNoShape::Negative | KamoNoShape::Past => (false, Tense::NonPast),
    };
    let ending = ir::embedded_question(prospective, &[ir::Particle::Also]);
    let inflection = Inflection::plain(ending, KAMO_NO_SHIRERU).with_tense(tense);
    Some(NominalChainMatch::predicate(negated, inflection, KAMO_NO_SHIRERU))
}

pub fn kamo_no_shaped(
    base: Stem,
    korean: &str,
    shape: KamoNoShape,
    next_is_shireru: bool,
    tail: &[Token],
) -> Option<NominalChainMatch> {
    let korean = copula_noun(&base, korean);
    let is_noun = base.kind == PredKind::Copula;
    let negated_noun = is_noun && shape.negates();
    if negated_noun && next_is_shireru {
        return kamo_negated_noun_bare(&base, korean, shape, tail);
    }
    let (core, prior): (String, Option<(Stem, Layer)>) = match (shape, is_noun) {
        (KamoNoShape::Past, true) => {
            (format!("{korean}{}는지도", crate::hangul::copula_past_stem(korean)), None)
        }
        (KamoNoShape::Past, false) => {
            let past = base.past();
            let layer = Layer::phrase(Join::Go, "는지도", PredKind::Action);
            (past.attach("는지도"), Some((past, layer)))
        }
        (KamoNoShape::Negative, true) => {
            (format!("{} 아닌지도", wake_subject(korean)), None)
        }
        (KamoNoShape::Negative, false) => {
            let negated = negate_stem_layered(&base);
            let layer = Layer::phrase(Join::Eu, "ㄴ지도", PredKind::Action);
            (negated.attach_eu("ㄴ지도"), Some((negated, layer)))
        }
        (KamoNoShape::NegativePast, true) => {
            (format!("{} 아니었는지도", wake_subject(korean)), None)
        }
        (KamoNoShape::NegativePast, false) => return None,
        (KamoNoShape::NegativeGuess, true) => {
            (format!("{} 아닐지도", wake_subject(korean)), None)
        }
        (KamoNoShape::NegativeGuess, false) => {
            let negated = negate_stem_layered(&base);
            let layer = Layer::phrase(Join::Eu, "ㄹ지도", PredKind::Action);
            (negated.attach_eu("ㄹ지도"), Some((negated, layer)))
        }
    };
    if next_is_shireru {
        if !tail.is_empty() {
            return None;
        }
        return Some(NominalChainMatch::fixed(core, KAMO_NO_SHIRERU));
    }
    let mid = match prior {
        Some((prev, layer)) => Stem::layered_regular(&prev, layer),
        None if negated_noun => Stem::regular(core, PredKind::Action)
            .with_layer(&base, Layer::negate(NegKind::Copula, PredKind::Action)),
        None => Stem::regular(core, PredKind::Action),
    };
    let new_stem = Stem::layered(&mid, Layer::phrase(Join::Text, " 모르", PredKind::Action));
    let (ending, polite) = if tail.is_empty() {
        (FrameEnding::DECLARATIVE, false)
    } else {
        no_kamo_tail_ending(tail)?
    };
    Some(NominalChainMatch {
        tail: NominalTail::Predicate(
            new_stem,
            Inflection::plain(ending, "chain.kamo_nominal_no_shaped").with_polite(polite),
        ),
        rule_id: "chain.kamo_nominal_no_shaped",
        ..Default::default()
    })
}

pub fn kamo_conjecture_from_base(
    base: Stem,
    present_form: bool,
    next_is_shireru: bool,
    tail: &[Token],
) -> Option<NominalChainMatch> {
    if next_is_shireru {
        if !tail.is_empty() {
            return None;
        }
        let text = if !present_form {
            base.attach_eu("ㄹ지도")
        } else if matches!(base.kind, PredKind::Descriptive | PredKind::Copula) {
            base.attach_eu("ㄴ지도")
        } else {
            base.attach("는지도")
        };
        return Some(NominalChainMatch::fixed(text, "chain.kamo_nominal_bare_shireru"));
    }

    let (join, layer_tail) = if present_form {
        if matches!(base.kind, PredKind::Descriptive | PredKind::Copula) {
            (Join::Eu, "ㄴ지도 모르")
        } else {
            (Join::Go, "는지도 모르")
        }
    } else {
        (Join::Eu, "ㄹ지도 모르")
    };
    let new_stem = Stem::layered(&base, Layer::phrase(join, layer_tail, PredKind::Action));
    let (ending, polite) = if tail.is_empty() {
        (FrameEnding::DECLARATIVE, false)
    } else if present_form {
        no_kamo_tail_ending(tail)?
    } else {
        kamo_tail_ending(tail)?
    };
    let rule_id = if present_form {
        "chain.kamo_nominal_no"
    } else {
        "chain.kamo_nominal_bare"
    };
    Some(NominalChainMatch {
        tail: NominalTail::Predicate(
            new_stem,
            Inflection::plain(ending, rule_id).with_polite(polite),
        ),
        rule_id,
        ..Default::default()
    })
}

#[derive(Clone, Copy)]
struct CompoundSplit<'a> {
    particle: CompoundParticle,
    suffix: CompoundSuffix,
    first_function: &'a [Token],
    first_content: &'a [Token],
    host: Option<&'a Token>,
    tail_end: usize,
}

fn quote_even_copula(first_function: &[Token]) -> Option<(Polarity, Tense)> {
    assume_quote_copula(first_function).or_else(|| match first_function {
        [de, aru, ta, to]
            if de.is_da_aux()
                && aru.is_lemma(pos::VERB, "有る")
                && ta.is_ta_aux()
                && to.is_surface(pos::CASE_PARTICLE, "と") =>
        {
            Some((Polarity::Affirmative, Tense::Past))
        }
        _ => None,
    })
}

fn quote_even_nominal(
    dictionary: &Dictionary,
    first_content: &[Token],
    particles: Vec<ParticleKind>,
    (polarity, tense): (Polarity, Tense),
) -> NominalChainMatch {
    NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: translate_content_words(dictionary, first_content),
        particles,
        tail: NominalTail::Copula(
            Inflection::plain(ir::QUOTE_EVEN, "chain.quote_even_nominal")
                .with_polarity(polarity)
                .with_tense(tense),
        ),
        rule_id: "chain.quote_even_nominal",
    }
}

fn quoted_adjective(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    split: CompoundSplit,
    (polarity, tense): (Polarity, Tense),
    inflection: Inflection,
) -> Option<NominalChainMatch> {
    let CompoundSplit { first_function, first_content, .. } = split;
    let head = first_content.last()?;
    let copula = first_function.first().filter(|copula| copula.is_da_aux())?;
    if content::is_adnominally_modified(tokens, bunsetsu) && first_content.len() == 1 {
        return None;
    }
    let owned_by_modifier = is_adnominally_headed(tokens, bunsetsu);
    let base = derived::past_copula_shaped_base(dictionary, first_content, head, copula, owned_by_modifier)
        .filter(|base| !gloss_shape::stem_ends_copula_i(&base.text))?;
    let stem = match polarity {
        Polarity::Negative => negate_stem(&base),
        Polarity::Affirmative => base,
    };
    let rule_id = inflection.rule_id;
    Some(NominalChainMatch::predicate(stem, inflection.with_tense(tense), rule_id))
}

fn suru_te_mo_match(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    split: CompoundSplit,
) -> Option<NominalChainMatch> {
    let CompoundSplit { first_function, first_content, .. } = split;
    let (particles, copula) = match first_function {
        [dake, copula @ ..] if dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") => {
            (vec![ParticleKind::Only], copula)
        }
        _ => (Vec::new(), first_function),
    };
    let reading = quote_even_copula(copula)?;
    let quote_even = Inflection::plain(ir::QUOTE_EVEN, "chain.quote_even_nominal");
    quoted_adjective(tokens, bunsetsu, dictionary, split, reading, quote_even)
        .or_else(|| Some(quote_even_nominal(dictionary, first_content, particles, reading)))
}

fn suru_te_quote_assume_match(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    split: CompoundSplit,
) -> Option<NominalChainMatch> {
    let CompoundSplit { first_function, first_content, .. } = split;
    let (polarity, tense) = assume_quote_copula(first_function)?;
    let quote_assume = Inflection::plain(ir::QUOTE_ASSUME, "chain.quote_assume_nominal");
    if let Some(chain) =
        quoted_adjective(tokens, bunsetsu, dictionary, split, (polarity, tense), quote_assume)
    {
        return Some(chain);
    }
    let mut words = translate_content_words(dictionary, first_content);
    if let [only] = first_content
        && only.is_lemma(pos::NOUN, "訳")
        && previous_licenses_wake_formal_nominal(tokens, bunsetsu)
        && let Some(word) = words.first_mut()
    {
        word.set_text("거");
        word.relabel("lex.wake_formal_nominal");
    }
    let ending = ir::QUOTE_ASSUME;
    let inflection = Inflection::plain(ending, "chain.quote_assume_nominal")
        .with_polarity(polarity)
        .with_tense(tense);
    Some(NominalChainMatch {
        words,
        tail: NominalTail::Copula(inflection),
        rule_id: "chain.quote_assume_nominal",
        ..Default::default()
    })
}

fn compound_content_words(
    dictionary: &Dictionary,
    stem: Option<&Token>,
    first_content: &[Token],
    lead: CompoundSuffixLead,
) -> Vec<NominalWord> {
    match (stem.map_or("", |stem| stem.surface.as_ref()), first_content) {
        ("に", [only]) if only.is(pos::PRONOUN) && semantic_class::has_sym(only.lemma.sym(), SemClass::KorePronoun) => {
            let korean = match (only.lemma.as_ref(), lead) {
                ("此れ", _) => "이",
                (_, CompoundSuffixLead::JosaEul) => "그것",
                _ => "그",
            };
            vec![NominalWord::plain(korean, "lex.pronoun_ni_compound")]
        }
        _ => translate_content_words(dictionary, first_content),
    }
}

fn compound_nominal_tail_match(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    split: CompoundSplit,
    prefix: Vec<ParticleKind>,
    words: Vec<NominalWord>,
) -> Option<NominalChainMatch> {
    let CompoundSplit { particle, suffix, first_function, first_content, host, tail_end } = split;
    let what = first_content.last().is_some_and(|noun| noun.lemma.as_ref() == "何");
    if particle.is(CparticleKind::Suru) && (first_function.len() >= 2 || what) {
        return None;
    }
    let rest_start = tail_end + 1;
    let mut rest = bunsetsu.clone();
    rest.recontent(
        NormalizedSpan::new(bunsetsu.content.start, rest_start),
        CarrySite::NominalPredicateRest,
    );
    rest.drop_merged_pieces();
    let head = host?;
    let (tail_particles, tail) =
        interpret_function_part(origins, tokens, &rest, head, quote_next)?;
    let mut particles = prefix;
    particles.push(ParticleKind::Compound { suffix, passive: false });
    particles.extend(tail_particles);
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words,
        particles,
        tail,
        rule_id: "chain.compound_particle_tail",
    })
}

fn compound_prefix_particles(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    split: &CompoundSplit,
) -> Vec<ParticleKind> {
    let prefix_len = compound_stem_start(split.first_function);
    let Some(head) = split.first_content.last().filter(|_| prefix_len > 0) else {
        return Vec::new();
    };
    let mut host = bunsetsu.clone();
    let prefix_end = bunsetsu.content.end + prefix_len;
    host.function = NormalizedSpan::new(bunsetsu.content.end, prefix_end + 1);
    match interpret_function_prefix(origins, tokens, &host, head, quote_next, prefix_end) {
        Some((particles, NominalTail::None)) => particles,
        _ => Vec::new(),
    }
}

fn compound_plain_match(
    quote_next: QuoteNextContext<'_>,
    split: CompoundSplit,
    prefix: Vec<ParticleKind>,
    words: Vec<NominalWord>,
) -> NominalChainMatch {
    let CompoundSplit { suffix, host, .. } = split;
    let depends_on = quote_next.next_predicate_depends()
        || host
            .is_some_and(|noun| semantic_class::has_sym(noun.lemma.sym(), SemClass::YoruDepends));
    let passive = suffix.passive_text.is_some()
        && (quote_next.next_predicate_has_passive() || !depends_on);
    let mut particles = prefix;
    particles.push(ParticleKind::Compound { suffix, passive });
    NominalChainMatch {
        words,
        particles,
        rule_id: "chain.compound_particle",
        ..Default::default()
    }
}

pub fn interpret_compound_particle(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let Some(record) = bunsetsu.construction.as_ref().and_then(|construction| construction.compound_particle())
    else {
        RealizationFailure::NoCandidate.record(Phase::Realize, "interpret_compound_particle", |trace| {
            trace.text("detail", "compound_particle_record").interval("g", bunsetsu.span.start, bunsetsu.span.end);
        });
        return None;
    };
    let ConstructionOp::CompoundParticle { particle, .. } = record.op else {
        return None;
    };
    let first_function = &tokens[bunsetsu.content.end..record.tail.start];
    let first_content = &tokens[bunsetsu.content.start..bunsetsu.content.end];
    let stem = first_function.last();
    let head = &tokens[record.tail.start];
    let second_function = &tokens[record.tail.end..bunsetsu.span.end];
    let Some(CompoundRealization { shape, suffix, delimiter_kept }) =
        compound_particle_realization(particle, head, first_function, second_function)
    else {
        RealizationFailure::RealizationFailed.record(Phase::Realize, "interpret_compound_particle", |trace| {
            trace.text("row", particle.row_id()).interval("g", bunsetsu.span.start, bunsetsu.span.end);
        });
        return None;
    };
    pattern_trace::record(|trace| {
        trace
            .phase(Phase::Realize)
            .event("compound_particle_tail")
            .result(Outcome::Confirmed)
            .text("row", particle.row_id())
            .text("shape", enum_name(shape))
            .interval("g", bunsetsu.span.start, bunsetsu.span.end);
    });
    let split = CompoundSplit {
        particle,
        suffix,
        first_function,
        first_content,
        host: first_content.last().or_else(|| bracketed_host(tokens, bunsetsu.content.end)),
        tail_end: record.tail.end,
    };

    if particle.is(CparticleKind::Suru)
        && shape == CparticleShape::TeMo
        && let Some(matched) = suru_te_mo_match(tokens, bunsetsu, dictionary, split)
    {
        return Some(matched);
    }
    if particle.is(CparticleKind::Suru)
        && matches!(shape, CparticleShape::Te | CparticleShape::Renyo)
        && let Some(matched) = suru_te_quote_assume_match(tokens, bunsetsu, dictionary, split)
    {
        return Some(matched);
    }
    let words = compound_content_words(dictionary, stem, first_content, suffix.lead);
    let prefix = if delimiter_kept {
        compound_prefix_particles(origins, tokens, bunsetsu, quote_next, &split)
    } else {
        Vec::new()
    };
    if shape == CparticleShape::TeNominalTail {
        return compound_nominal_tail_match(
            origins, tokens, bunsetsu, quote_next, split, prefix, words,
        );
    }
    Some(compound_plain_match(quote_next, split, prefix, words))
}

pub fn assume_quote_copula(function: &[Token]) -> Option<(Polarity, Tense)> {
    let (to, body) = function.split_last()?;
    if !to.is_surface(pos::CASE_PARTICLE, "と") || !body.first()?.is_da_aux() {
        return None;
    }
    if !body.last()?.form.is(JaForm::Terminal) {
        return None;
    }
    let mut polarity = Polarity::Affirmative;
    let mut tense = Tense::NonPast;
    for token in &body[1..] {
        if token.is(pos::BINDING_PARTICLE) && token.surface.as_ref() == "は" {
            continue;
        }
        if token.lemma_untagged() == "無い" || token.is_lemma(pos::AUX_VERB, "ない") {
            polarity = Polarity::Negative;
        } else if token.is_ta_aux() {
            tense = Tense::Past;
        } else {
            return None;
        }
    }
    Some((polarity, tense))
}

pub fn apply_case_frame(
    particles: &mut Vec<ParticleKind>,
    quote_next: QuoteNextContext<'_>,
    head: &Token,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
) {
    if quote_next.te_morau_receiver()
        && !quote_next.morau_topic_receives(bunsetsu)
        && is_person_or_pronoun_token(head)
        && !semantic_class::has_sym(head.lemma.sym(), SemClass::WhPersonWhatLemma)
        && let Some(last) = particles.last_mut()
        && matches!(*last, ParticleKind::Topic | ParticleKind::Subject)
    {
        *last = ParticleKind::Dative { personal: true };
        return;
    }
    if matches!(
        quote_next.morau_giver_voice(bunsetsu),
        Some(MorauVoice::Receives | MorauVoice::TopicReceives)
    ) {
        return;
    }
    let binding = unbind_comitative(particles);
    apply_case_slot(particles, binding, quote_next, head, tokens, bunsetsu);
    if let Some(binding) = binding {
        rebind_comitative(particles, binding);
    }
}

pub fn mark_giver(particles: &mut [ParticleKind]) {
    let Some(last) = particles.last_mut() else {
        return;
    };
    match *last {
        ParticleKind::Dative { .. } | ParticleKind::From(_) => *last = ParticleKind::Subject,
        kind @ (ParticleKind::TopicIn
        | ParticleKind::TopicInPerson
        | ParticleKind::TopicFrom(_)
        | ParticleKind::AlsoIn
        | ParticleKind::AlsoInPerson
        | ParticleKind::AlsoFrom(_)) => *last = marker_particle(kind).unwrap_or(kind),
        _ => {}
    }
}

fn apply_case_slot(
    particles: &mut Vec<ParticleKind>,
    binding: Option<CaseBinding>,
    quote_next: QuoteNextContext<'_>,
    head: &Token,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
) {
    let Some(particle) = particles.last().and_then(case_particle) else {
        return;
    };
    let content = bunsetsu.content(tokens);
    let frame_head = FrameHead {
        head,
        content,
        head_at: HeadAt::new(tokens, head, bunsetsu.content.end),
        site: CaseSite::of(tokens, bunsetsu),
        sole: particles.len() == 1,
        degree_tail: follows_degree_particle(particles),
        dictionary: quote_next.dictionary(),
    };
    let next = quote_next.next_verb();
    let hit = case_frame::lookup(particle, &next, Some(&frame_head.head_at), |atom| frame_head.holds(atom));
    if let Some(hit) = hit {
        case_frame::log_hit(hit, particle, &next);
        if let Some(role) = hit.role {
            let role = binding.map_or(role, |_| role_before_binding(role));
            realize_case_role(role, binding, particles, quote_next, head, content);
        }
    }
}

#[derive(Clone, Copy)]
enum CaseBinding {
    Topic,
    Also,
    EvenRough,
    EvenExtreme,
}

const TOPIC_AFTER_ROLE: ParticleKind = ParticleKind::LikeText("는");
const EVEN_AFTER_ROLE: ParticleKind = ParticleKind::LikeText("조차");

fn unbind_comitative(particles: &mut Vec<ParticleKind>) -> Option<CaseBinding> {
    let binding = match particles.as_slice() {
        [.., ParticleKind::Comitative, ParticleKind::Additive] => CaseBinding::Also,
        [.., ParticleKind::TopicWith] => CaseBinding::Topic,
        [.., ParticleKind::Comitative, ParticleKind::EvenCopula] => CaseBinding::EvenRough,
        [.., ParticleKind::Comitative, last] if *last == EVEN_AFTER_ROLE => CaseBinding::EvenExtreme,
        _ => return None,
    };
    match binding {
        CaseBinding::Also | CaseBinding::EvenRough | CaseBinding::EvenExtreme => {
            particles.pop();
        }
        CaseBinding::Topic => {
            if let Some(last) = particles.last_mut() {
                *last = ParticleKind::Comitative;
            }
        }
    }
    Some(binding)
}

fn rebind_comitative(particles: &mut Vec<ParticleKind>, binding: CaseBinding) {
    match binding {
        CaseBinding::Also => particles.push(ParticleKind::Additive),
        CaseBinding::EvenRough | CaseBinding::EvenExtreme => rebind_even(particles, binding),
        CaseBinding::Topic if matches!(particles.last(), Some(ParticleKind::Comitative)) => {
            particles.pop();
            particles.push(ParticleKind::TopicWith);
        }
        CaseBinding::Topic => particles.push(TOPIC_AFTER_ROLE),
    }
}

fn rebind_even(particles: &mut Vec<ParticleKind>, binding: CaseBinding) {
    let quotes = matches!(particles.last(), Some(ParticleKind::NanteQuote));
    if !quotes && let Some(last) = particles.last_mut() {
        *last = ParticleKind::Comitative;
    }
    match binding {
        CaseBinding::EvenExtreme => particles.push(EVEN_AFTER_ROLE),
        _ if !quotes => particles.push(ParticleKind::EvenCopula),
        _ => {}
    }
}

fn role_before_binding(role: CaseRole) -> CaseRole {
    match role {
        CaseRole::Complement => CaseRole::Instrumental,
        other => other,
    }
}

pub fn head_ni_frame(
    quote_next: &QuoteNextContext<'_>,
    head: &Token,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    preceding: &[ParticleKind],
) -> Option<CaseRole> {
    let next = quote_next.next_verb();
    next.ni_frame?;
    let frame_head = FrameHead {
        head,
        content: bunsetsu.content(tokens),
        head_at: HeadAt::new(tokens, head, bunsetsu.content.end),
        site: CaseSite::of(tokens, bunsetsu),
        sole: preceding.is_empty(),
        degree_tail: matches!(preceding.last(), Some(ParticleKind::About)),
        dictionary: quote_next.dictionary(),
    };
    case_frame::head_ni_frame(&next, Some(&frame_head.head_at), |atom| frame_head.holds(atom))
}

pub fn is_person_evidence(head: &Token, content: &[Token]) -> bool {
    let non_person = semantic_class::has_sym(head.lemma.sym(), SemClass::NonPersonPronoun);
    !non_person
        && (is_person_or_pronoun_token(head)
            || is_person_like_suffix(head, content)
            || crate::transfer::context::is_agent_noun(content)
            || crate::transfer::context::is_org_agent_noun(content)
            || super::head::is_dative_personal(head))
}

#[derive(Clone, Copy)]
pub struct MorauVerb {
    pub predicate_start: usize,
    pub causative: bool,
    pub passive: bool,
    pub complement_filled: bool,
}

pub fn marks_morau_giver(
    particle: CaseParticle,
    verb: MorauVerb,
    head: &Token,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
) -> bool {
    let bare = case_frame::NextVerb {
        te_morau: true,
        causative: verb.causative,
        passive: verb.passive,
        adjacent: true,
        ..Default::default()
    };
    let next = if verb.complement_filled {
        bare
    } else {
        super::head::with_clause_verb(tokens, verb.predicate_start, &bare)
    };
    let content = bunsetsu.content(tokens);
    let frame_head = FrameHead {
        head,
        content,
        head_at: HeadAt::new(tokens, head, bunsetsu.content.end),
        site: CaseSite::of(tokens, bunsetsu),
        sole: true,
        degree_tail: false,
        dictionary: None,
    };
    case_frame::lookup(particle, &next, Some(&frame_head.head_at), |atom| frame_head.holds(atom))
        .is_some_and(|hit| hit.role == Some(CaseRole::Subject))
}

struct FrameHead<'a> {
    head: &'a Token,
    content: &'a [Token],
    head_at: HeadAt<'a>,
    site: CaseSite,
    sole: bool,
    degree_tail: bool,
    dictionary: Option<&'a Dictionary>,
}

impl FrameHead<'_> {
    fn holds(&self, atom: HeadAtom) -> bool {
        match atom {
            HeadAtom::Class(class) => semantic_class::has_sym(self.head.lemma.sym(), class),
            HeadAtom::Cond(cond) => head_cond_holds(cond, self),
            HeadAtom::Base(_) => false,
        }
    }
}

pub fn marker_particle(kind: ParticleKind) -> Option<ParticleKind> {
    match kind {
        ParticleKind::TopicIn | ParticleKind::TopicInPerson | ParticleKind::TopicFrom(_) => {
            Some(ParticleKind::Topic)
        }
        ParticleKind::AlsoIn | ParticleKind::AlsoInPerson | ParticleKind::AlsoFrom(_) => {
            Some(ParticleKind::Additive)
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub enum DativeMarker {
    None,
    Topic,
    Also,
}

pub fn dative_kind(role: Option<BaseRole>, marker: DativeMarker) -> ParticleKind {
    let personal = role == Some(BaseRole::DativePerson);
    match (marker, role) {
        (DativeMarker::None, Some(BaseRole::Experiencer)) => ParticleKind::Subject,
        (DativeMarker::Topic, Some(BaseRole::Experiencer)) => ParticleKind::Topic,
        (DativeMarker::Also, Some(BaseRole::Experiencer)) => ParticleKind::Additive,
        (DativeMarker::None, _) => ParticleKind::Dative { personal },
        (DativeMarker::Topic, _) if personal => ParticleKind::TopicInPerson,
        (DativeMarker::Topic, _) => ParticleKind::TopicIn,
        (DativeMarker::Also, _) if personal => ParticleKind::AlsoInPerson,
        (DativeMarker::Also, _) => ParticleKind::AlsoIn,
    }
}

fn case_particle(kind: &ParticleKind) -> Option<CaseParticle> {
    match kind {
        ParticleKind::Dative { .. }
        | ParticleKind::TopicIn
        | ParticleKind::TopicInPerson
        | ParticleKind::AlsoIn
        | ParticleKind::AlsoInPerson => Some(CaseParticle::Ni),
        ParticleKind::Comitative => Some(CaseParticle::To),
        ParticleKind::From(_) | ParticleKind::TopicFrom(_) | ParticleKind::AlsoFrom(_) => {
            Some(CaseParticle::Kara)
        }
        _ => None,
    }
}

fn follows_degree_particle(particles: &[ParticleKind]) -> bool {
    particles
        .len()
        .checked_sub(2)
        .and_then(|at| particles.get(at))
        .is_some_and(|kind| matches!(kind, ParticleKind::About))
}

fn head_cond_holds(cond: HeadCond, frame_head: &FrameHead) -> bool {
    let &FrameHead { head, ref head_at, content, site, sole, degree_tail, dictionary } = frame_head;
    match cond {
        HeadCond::Pronoun => head.is(pos::PRONOUN),
        HeadCond::Katakana => head.surface.chars().all(|c| ('\u{30A0}'..='\u{30FF}').contains(&c)),
        HeadCond::PersonEvidence => is_person_evidence(head, content),
        HeadCond::PersonLike => {
            is_person_or_pronoun_token(head) || is_person_like_suffix(head, content)
        }
        HeadCond::SecondPerson => is_second_person_content(content),
        HeadCond::FirstPerson => is_first_person_content(content),
        HeadCond::Adjectival => head.is(pos::ADJECTIVAL_NOUN),
        HeadCond::ShapedNoun => head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE),
        HeadCond::TimeNoun => is_time_noun(head, content, degree_tail),
        HeadCond::AdverbialNoun => is_adverbial_noun(head, content, degree_tail),
        HeadCond::PlaceSense => has_place_sense(head, content),
        HeadCond::AdverbTo => is_adverbial_to_head(head, content),
        HeadCond::RoleTitle => ends_with_role_title(content),
        HeadCond::CountedPerson => {
            matches!(content, [.., number, person]
                if number.is(pos::NOUN_NUMERAL) && person.surface.as_ref() == "人")
        }
        HeadCond::RatioHead => {
            matches!(content, [.., first, ratio, last]
                if first.is(pos::NOUN_NUMERAL) && ratio.lemma_base() == "対"
                    && last.is(pos::NOUN_NUMERAL))
        }
        HeadCond::ResultHead => is_result_head(head, content),
        HeadCond::AbstractResultHead => is_abstract_result_head(head, head_at),
        HeadCond::OrdinaryThing => is_ordinary_thing_head(head),
        HeadCond::LocativeOrAdverbial => is_locative_or_adverbial_noun(head, content),
        HeadCond::ChanNonperson => {
            head.is(pos::SUFFIX)
                && head.surface.as_ref() == "ちゃん"
                && content.len() >= 2
                && content[content.len() - 2].is(pos::NOUN_COMMON)
                && !is_person_or_pronoun_token(&content[content.len() - 2])
        }
        HeadCond::AfterTo => site.after_to,
        HeadCond::ObjectBefore => site.object_before,
        HeadCond::ObjectAfter => site.object_after,
        HeadCond::WoAdjacent => site.wo_adjacent,
        HeadCond::NiAfterObject => site.ni_after_object,
        HeadCond::ObjectOpen => site.object_open,
        HeadCond::ScheduleObject => site.schedule_object,
        HeadCond::SpeechObject => site.speech_object,
        HeadCond::PersonSubjectBefore => site.person_subject_before,
        HeadCond::Sole => sole,
        HeadCond::ListedNiAdverb => {
            dictionary.is_some_and(|dictionary| is_listed_ni_adverb(dictionary, head))
        }
    }
}

#[derive(Clone, Copy)]
pub struct CaseSite {
    after_to: bool,
    person_subject_before: bool,
    object_before: bool,
    object_open: bool,
    object_after: bool,
    wo_adjacent: bool,
    ni_after_object: bool,
    schedule_object: bool,
    speech_object: bool,
}

impl CaseSite {
    pub fn of(tokens: &[Token], bunsetsu: &Bunsetsu) -> Self {
        let before = crate::transfer::context::clause_tokens_before(tokens, bunsetsu.span.start);
        Self {
            after_to: bunsetsu_after_case(tokens, bunsetsu, "と"),
            person_subject_before: separate_subject_is_person(before),
            object_before: before.iter().any(is_wo),
            object_open: object_open_before(before),
            object_after: object_before_verb(tokens, bunsetsu.span.end),
            wo_adjacent: bunsetsu_after_case(tokens, bunsetsu, "を"),
            ni_after_object: ni_after_object(tokens, bunsetsu.span.end),
            schedule_object: is_schedule_object(before),
            speech_object: is_speech_object(before),
        }
    }
}

const OBJECT_SCAN_TOKENS: usize = 12;

fn is_subject_marker(token: &Token) -> bool {
    token.is_lemma(pos::BINDING_PARTICLE, "は")
        || token.is_surface(pos::BINDING_PARTICLE, "も")
        || token.is_surface(pos::CASE_PARTICLE, "が")
}

fn is_subject_host(token: &Token) -> bool {
    !token.is(pos::PARTICLE) && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
}

fn separate_subject_content(before: &[Token]) -> Option<&[Token]> {
    let host = before.windows(2).rposition(|pair| is_subject_host(&pair[0]) && is_subject_marker(&pair[1]))?;
    Some(&before[..=host])
}

pub fn has_separate_subject(before: &[Token]) -> bool {
    separate_subject_content(before).is_some()
}

pub(super) fn separate_subject_is_person(before: &[Token]) -> bool {
    separate_subject_content(before).and_then(|content| Some((content.last()?, content))).is_some_and(
        |(host, content)| is_person_or_pronoun_token(host) || is_person_like_suffix(host, content),
    )
}

fn nearest_object(before: &[Token]) -> Option<&Token> {
    before.iter().rposition(is_wo).and_then(|at| at.checked_sub(1)).and_then(|at| before.get(at))
}

fn is_schedule_object(before: &[Token]) -> bool {
    nearest_object(before).is_some_and(|object| {
        object.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            || semantic_class::has_base(&object.lemma, SemClass::ScheduleNoun)
    })
}

fn is_speech_object(before: &[Token]) -> bool {
    nearest_object(before)
        .is_some_and(|object| semantic_class::has_base(&object.lemma, SemClass::SpeechObjectNoun))
}

fn object_open_before(before: &[Token]) -> bool {
    before
        .iter()
        .rposition(is_wo)
        .is_some_and(|at| !before[at..].iter().any(|token| token.is(pos::VERB)))
}

pub fn has_open_object_before(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    object_open_before(crate::transfer::context::clause_tokens_before(tokens, bunsetsu.span.start))
}

fn tokens_before_verb(tokens: &[Token], from: usize) -> impl Iterator<Item = &Token> {
    tokens
        .iter()
        .skip(from)
        .take(OBJECT_SCAN_TOKENS)
        .take_while(|t| !t.is(pos::PERIOD) && !t.is(pos::COMMA) && !t.is(pos::VERB))
}

fn is_wo(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, "を")
}

fn object_before_verb(tokens: &[Token], from: usize) -> bool {
    tokens_before_verb(tokens, from).any(is_wo)
}

fn ni_after_object(tokens: &[Token], from: usize) -> bool {
    tokens_before_verb(tokens, from)
        .skip_while(|t| !is_wo(t))
        .any(|t| t.is_surface(pos::CASE_PARTICLE, "に") || t.is_surface(pos::CASE_PARTICLE, "へ"))
}

fn bunsetsu_after_case(tokens: &[Token], bunsetsu: &Bunsetsu, surface: &str) -> bool {
    bunsetsu
        .span
        .start
        .checked_sub(1)
        .and_then(|before| tokens.get(before))
        .is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, surface))
}

fn is_person_or_pronoun_token(head: &Token) -> bool {
    is_personal(head)
        || semantic_class::has_sym(head.surface.sym(), SemClass::Person)
        || semantic_class::has_sym(head.lemma.sym(), SemClass::Person)
        || semantic_class::has_sym(head.surface.sym(), SemClass::PersonPronoun)
        || semantic_class::has_sym(head.lemma.sym(), SemClass::PersonPronoun)
}

fn is_person_like_suffix(head: &Token, content: &[Token]) -> bool {
    head.is(pos::SUFFIX_NOMINAL)
        && (is_dative_personal(head)
            || semantic_class::has_sym(head.lemma.sym(), SemClass::PersonGroupSuffix)
            || has_person_noun_class(head, content)
            || (!is_abstract_suffix(head) && preceded_by_person(head, content)))
}

fn has_person_noun_class(head: &Token, content: &[Token]) -> bool {
    reads_as_person(table_noun_classes(head, content), head_facet_classes(head, content))
}

fn preceded_by_person(head: &Token, content: &[Token]) -> bool {
    let Some(before) = head_position(head, content).and_then(|at| at.checked_sub(1)) else {
        return false;
    };
    let Some(previous) = content.get(before) else {
        return false;
    };
    is_person_or_pronoun_token(previous)
        || reads_as_person(
            noun_class::token_noun_classes(previous),
            noun_class::facet_noun_classes(content, before),
        )
}

fn reads_as_person(table: &'static [NounClass], facets: Vec<NounClass>) -> bool {
    NounClassReading::Table(table).contains_any(&PERSON_NOUN_CLASSES)
        || facets.contains(&NounClass::Person)
}

fn is_abstract_suffix(head: &Token) -> bool {
    let own = NounClassReading::Table(noun_class::token_noun_classes(head));
    own.holds_any(&ABSTRACT_SUFFIX_CLASSES)
}

fn is_result_head(head: &Token, content: &[Token]) -> bool {
    let surface = joined_surface(content);
    semantic_class::ends_with_class(&surface, SemClass::ResultHead) || is_result_count(head, content)
}

fn is_time_noun(head: &Token, content: &[Token], degree_tail: bool) -> bool {
    is_adverbial_time_noun(head, content) || is_time_expression(head, content, degree_tail)
}

fn is_adverbial_noun(head: &Token, content: &[Token], degree_tail: bool) -> bool {
    head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) || is_time_expression(head, content, degree_tail)
}

fn is_time_expression(head: &Token, content: &[Token], degree_tail: bool) -> bool {
    (is_counter_pos(head) && semantic_class::has_base(&head.lemma, SemClass::TimeUnitLemma))
        || is_time_point_span(head, content)
        || is_time_suffix(head)
        || (degree_tail && is_time_interrogative_degree(head))
}

fn is_adverbial_time_noun(head: &Token, content: &[Token]) -> bool {
    head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && (has_time_sense(head, content) || !has_space_or_person_sense(head, content))
}

fn has_space_or_person_sense(head: &Token, content: &[Token]) -> bool {
    let reading = head_class_reading(head, content);
    holds_place_sense(&reading) || reading.contains_any(&PERSON_NOUN_CLASSES)
}

fn has_place_sense(head: &Token, content: &[Token]) -> bool {
    holds_place_sense(&head_class_reading(head, content))
}

fn holds_place_sense(reading: &NounClassReading) -> bool {
    reading.holds(NounClass::Place) || reading.contains_any(&[NounClass::Setting])
}

fn has_time_sense(head: &Token, content: &[Token]) -> bool {
    let table = table_noun_classes(head, content);
    if table.is_empty() {
        head_position(head, content)
            .is_some_and(|at| noun_class::has_facet_sense(content, at, NounClass::Time))
    } else {
        table.contains(&NounClass::Time)
    }
}

fn is_time_suffix(head: &Token) -> bool {
    head.is(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE)
        && semantic_class::has_sym(head.lemma.sym(), SemClass::TimeSuffixLemma)
}

fn is_time_interrogative_degree(head: &Token) -> bool {
    head.is(pos::PRONOUN) && semantic_class::has_sym(head.lemma.sym(), SemClass::TimeInterrogativeLemma)
}

fn is_time_point_span(head: &Token, content: &[Token]) -> bool {
    is_counter_pos(head)
        && semantic_class::has_base(&head.lemma, SemClass::FromTimeSpanLemma)
        && !content.len().checked_sub(2).and_then(|at| content.get(at)).is_some_and(is_numeral_token)
}

fn is_numeral_token(token: &Token) -> bool {
    token.is(pos::NOUN_NUMERAL)
        || token.surface.as_ref().chars().all(|c| c.is_ascii_digit())
}

fn is_result_count(head: &Token, content: &[Token]) -> bool {
    head.is(pos::SUFFIX_NOMINAL_COUNTER)
        && semantic_class::has_sym(head.surface.sym(), SemClass::ResultCounter)
        && content.len() >= 2
        && content[content.len() - 2].is(pos::NOUN_NUMERAL)
}

fn ends_with_role_title(content: &[Token]) -> bool {
    let surface = joined_surface(content);
    semantic_class::ends_with_class(&surface, SemClass::RoleTitle)
}

const LOCATIVE_OR_ADVERBIAL_CLASSES: [NounClass; 4] = [
    NounClass::Place,
    NounClass::Container,
    NounClass::Adverbial,
    NounClass::Time,
];
const PERSON_NOUN_CLASSES: [NounClass; 2] = [NounClass::Person, NounClass::Group];
const ABSTRACT_SUFFIX_CLASSES: [NounClass; 4] =
    [NounClass::Abstract, NounClass::Ability, NounClass::Manner, NounClass::Emotion];

fn is_locative_or_adverbial_noun(head: &Token, content: &[Token]) -> bool {
    head_class_reading(head, content).contains_any(&LOCATIVE_OR_ADVERBIAL_CLASSES)
}

fn head_class_reading(head: &Token, content: &[Token]) -> NounClassReading {
    let table = table_noun_classes(head, content);
    if table.is_empty() {
        NounClassReading::Facets(head_facet_classes(head, content))
    } else {
        NounClassReading::Table(table)
    }
}

fn head_position(head: &Token, content: &[Token]) -> Option<usize> {
    content.iter().rposition(|token| std::ptr::eq(token, head))
}

fn head_facet_classes(head: &Token, content: &[Token]) -> Vec<NounClass> {
    head_position(head, content)
        .map(|at| noun_class::facet_noun_classes(content, at))
        .unwrap_or_default()
}

fn table_noun_classes(head: &Token, content: &[Token]) -> &'static [NounClass] {
    let previous = head_position(head, content)
        .and_then(|at| at.checked_sub(1))
        .and_then(|before| content.get(before));
    noun_class::token_noun_classes_after(previous, head)
}

fn is_adverbial_to_head(head: &Token, content: &[Token]) -> bool {
    crate::transfer::bunsetsu::is_manner_to_host(head)
        || head.surface.as_ref() == "自然"
        || (semantic_class::has_sym(head.surface.sym(), SemClass::DoMeSurface)
            && content.len() >= 2
            && content[content.len() - 2].is(pos::NOUN_NUMERAL))
}

fn realize_case_role(
    role: CaseRole,
    binding: Option<CaseBinding>,
    particles: &mut Vec<ParticleKind>,
    quote_next: QuoteNextContext<'_>,
    head: &Token,
    content: &[Token],
) {
    match role {
        CaseRole::Subject => {
            apply_actor_particle(particles, head, content, quote_next.next_verb().te_morau_causative, quote_next);
        }
        CaseRole::ListenerSubject => {
            apply_actor_particle(particles, head, content, false, quote_next);
        }
        CaseRole::Quote => realize_quote_role(binding, particles, quote_next),
        CaseRole::AppearAs => realize_appear_as_role(particles),
        _ => {
            if let Some(last) = particles.last_mut() {
                *last = role_particle(role, *last, head);
            }
        }
    }
}

fn realize_quote_role(
    binding: Option<CaseBinding>,
    particles: &mut Vec<ParticleKind>,
    quote_next: QuoteNextContext<'_>,
) {
    let Some(last) = particles.last_mut() else {
        return;
    };
    if *last != ParticleKind::Comitative {
        return;
    }
    if binding.is_none() && quote_next.next_is_factive_verb() {
        *last = ParticleKind::QuoteAsNominal;
        particles.push(ParticleKind::LikeText(ir::QUOTE_FACTIVE_TEXT));
    } else {
        *last = ParticleKind::NanteQuote;
    }
}

fn realize_appear_as_role(particles: &mut Vec<ParticleKind>) {
    let Some(last) = particles.last_mut() else {
        return;
    };
    let delimiter = match *last {
        ParticleKind::Dative { .. } => None,
        ParticleKind::TopicIn | ParticleKind::TopicInPerson => Some(TOPIC_AFTER_ROLE),
        ParticleKind::AlsoIn | ParticleKind::AlsoInPerson => Some(ParticleKind::Additive),
        _ => return,
    };
    *last = ParticleKind::Instrumental;
    particles.extend(delimiter);
}

fn role_particle(role: CaseRole, last: ParticleKind, head: &Token) -> ParticleKind {
    match (role, last) {
        (CaseRole::Complement, ParticleKind::Dative { .. } | ParticleKind::Comitative) => {
            ParticleKind::Complement
        }
        (CaseRole::QuoteAdjective, ParticleKind::Comitative) => ParticleKind::QuoteAdjective,
        (CaseRole::QuoteAdjective, other) => other,
        (CaseRole::Adverbial, ParticleKind::Comitative) => ParticleKind::Adverbial,
        (CaseRole::Adverbial, other) => other,
        (CaseRole::Choice, ParticleKind::Dative { .. }) => ParticleKind::Instrumental,
        (CaseRole::Choice, other) => other,
        (CaseRole::ObjectImpersonal, ParticleKind::Dative { personal: false })
            if is_impersonal_ni_object(head) =>
        {
            ParticleKind::Object
        }
        (CaseRole::ObjectImpersonal, other) => other,
        (CaseRole::Object | CaseRole::ObjectKeepTopic, ParticleKind::Dative { .. }) => {
            ParticleKind::Object
        }
        (CaseRole::ObjectKeepTopic, other) => other,
        (CaseRole::Comparative, ParticleKind::Dative { .. }) => ParticleKind::Comparative,
        (CaseRole::Comparative, other) => other,
        (CaseRole::Comitative, ParticleKind::Dative { .. }) => ParticleKind::Comitative,
        (CaseRole::Instrumental, ParticleKind::Dative { .. } | ParticleKind::Comitative) => {
            ParticleKind::Instrumental
        }
        (
            CaseRole::Instrumental,
            other @ (ParticleKind::TopicIn
            | ParticleKind::AlsoIn
            | ParticleKind::TopicInPerson
            | ParticleKind::AlsoInPerson),
        ) => other,
        (CaseRole::Katsu, ParticleKind::Dative { personal: true }) => ParticleKind::Object,
        (CaseRole::Katsu, ParticleKind::Dative { personal: false }) => ParticleKind::Locative,
        (_, other) => marker_particle(other).unwrap_or(other),
    }
}

fn apply_actor_particle(
    particles: &mut [ParticleKind],
    head: &Token,
    content: &[Token],
    causative: bool,
    quote_next: QuoteNextContext<'_>,
) {
    if semantic_class::has_sym(head.lemma.sym(), SemClass::NaniDonataLemma) {
        return;
    }
    let is_first_person = is_first_person_content(content);
    if is_first_person && !causative {
        return;
    }
    let Some(last) = particles.last_mut() else {
        return;
    };
    if causative
        && matches!(
            *last,
            ParticleKind::From(_) | ParticleKind::TopicFrom(_) | ParticleKind::AlsoFrom(_)
        )
    {
        let person_from = matches!(
            *last,
            ParticleKind::From(FromSense::Person)
                | ParticleKind::TopicFrom(FromSense::Person)
                | ParticleKind::AlsoFrom(FromSense::Person)
        );
        let ni_ahead = person_from && !quote_next.kara_order() && quote_next.ni_ahead();
        if is_first_person || ni_ahead {
            *last = marker_particle(*last).unwrap_or(ParticleKind::Subject);
        } else if quote_next.kara_order() {
            *last = match *last {
                ParticleKind::TopicFrom(_) => ParticleKind::TopicFrom(FromSense::Time),
                ParticleKind::AlsoFrom(_) => ParticleKind::AlsoFrom(FromSense::Time),
                _ => ParticleKind::From(FromSense::Time),
            };
        }
        return;
    }
    match *last {
        ParticleKind::Dative { personal: true } | ParticleKind::From(FromSense::Person) => {
            *last = ParticleKind::Subject;
        }
        kind @ (ParticleKind::TopicInPerson
        | ParticleKind::TopicFrom(FromSense::Person)
        | ParticleKind::AlsoInPerson
        | ParticleKind::AlsoFrom(FromSense::Person)) => {
            *last = marker_particle(kind).unwrap_or(kind);
        }
        _ => {}
    }
}

pub fn is_first_person_content(content: &[Token]) -> bool {
    is_single_word_with_optional_plural_suffix(content)
        && content
            .first()
            .is_some_and(|first| first.is(pos::PRONOUN) && first.is_first_person_or_self_surface())
}

pub fn is_second_person_content(content: &[Token]) -> bool {
    is_single_word_with_optional_plural_suffix(content)
        && content.first().is_some_and(|first| {
            first.is(pos::PRONOUN)
                && semantic_class::has_sym(first.surface.sym(), SemClass::SecondPersonPronounSurface)
        })
}

fn is_tachi_domo_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX)
        && semantic_class::has_sym(token.surface.sym(), SemClass::TachiDomoSurface)
}

fn is_single_word_with_optional_plural_suffix(content: &[Token]) -> bool {
    content.len() == 1 || matches!(content, [_, suffix] if is_tachi_domo_suffix(suffix))
}

pub fn plural_suffix_host_head<'a>(content: &'a [Token], head: &'a Token) -> &'a Token {
    match content {
        [host, suffix] if std::ptr::eq(suffix, head) && is_tachi_domo_suffix(suffix) => host,
        _ => head,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostAspect {
    Plain,
    ResultState,
}

pub struct HonorificHostRow {
    noun: &'static str,
    korean: &'static str,
    kind: PredKind,
    verb: &'static str,
    aspect: HostAspect,
}

pub static HONORIFIC_HOST_ROWS: DataTable<Vec<HonorificHostRow>> =
    DataTable::new(load_honorific_host_rows);

fn load_honorific_host_rows() -> Result<Vec<HonorificHostRow>, String> {
    data_table::load_rows(&HONORIFIC_COPULA_NOUN)?.iter().map(honorific_host_row_of).collect()
}

fn honorific_host_row_of(row: &Row<'static>) -> Result<HonorificHostRow, String> {
    let kind = match row.cell(2) {
        "action" => PredKind::Action,
        "descriptive" => PredKind::Descriptive,
        _ => return Err(row.cell_error(2, "honorific host stem kind is action or descriptive")),
    };
    let aspect = match row.cell(4) {
        "plain" => HostAspect::Plain,
        "result_state" => HostAspect::ResultState,
        _ => return Err(row.cell_error(4, "honorific host aspect is plain or result_state")),
    };
    Ok(HonorificHostRow { noun: row.cell(0), korean: row.cell(1), kind, verb: row.cell(3), aspect })
}

pub struct HonorificHost {
    pub stem: Stem,
    pub aspect: HostAspect,
}

impl HonorificHost {
    pub fn clause_tense(&self) -> Tense {
        match self.aspect {
            HostAspect::Plain => Tense::NonPast,
            HostAspect::ResultState => Tense::Past,
        }
    }

    pub fn clause_adnominal(&self) -> String {
        realize_adnominal(&self.stem, self.clause_tense())
    }

    pub fn bare_final_tense(&self, inflection: &Inflection) -> Tense {
        if self.aspect == HostAspect::ResultState
            && inflection.is_bare_final()
            && inflection.tense == Tense::NonPast
        {
            Tense::Past
        } else {
            inflection.tense
        }
    }
}

const ZONZURU_HONORIFIC_STEM: &str = "아시";
const HONORIFIC_DE_WA_NEGATED_NOMINAL: &str = " 거 아니";

fn is_honorific_de_wa(function: &[Token]) -> bool {
    matches!(
        function,
        [de, wa]
            if de.is_de_copula_or_case()
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
    )
}

fn honorific_verb_stem(dictionary: &Dictionary, verb: &Token) -> Option<Stem> {
    if semantic_class::has_sym(verb.lemma.sym(), SemClass::SusumeruVerb) {
        return None;
    }
    if semantic_class::has_sym(verb.lemma.untagged_sym(), SemClass::ZonzuruVerb) {
        return Some(Stem::regular(ZONZURU_HONORIFIC_STEM, PredKind::Action).as_honorific_si());
    }
    if let Some(row) = idiom_value(Idiom::HonorificVerb, KeyKind::Lemma, verb.lemma.as_ref()) {
        return Some(Stem::regular(row.korean, PredKind::Descriptive).as_honorific_si());
    }
    honorific_si_base_stem(dictionary, verb)
}

fn honorific_row_stem(row: &HonorificHostRow) -> Option<Stem> {
    let base = Stem::from_dictionary_form(row.korean, row.kind)?;
    Some(
        Stem::layered_regular(&base, Layer::honorific_as(Join::Eu, "으시", row.kind))
            .as_honorific_si(),
    )
}

fn honorific_host_content(content: &[Token]) -> Option<&Token> {
    match content {
        [prefix, x] if prefix.is_go_prefix() => Some(x),
        _ => None,
    }
}

fn honorific_row_of<'a>(rows: &'a [HonorificHostRow], x: &Token) -> Option<&'a HonorificHostRow> {
    if x.is(pos::VERB) && x.form.is_stem_continuative() {
        return rows.iter().find(|row| row.verb == x.lemma.as_ref());
    }
    if x.is(pos::NOUN) {
        return rows.iter().find(|row| row.noun == x.lemma.as_ref());
    }
    None
}

pub fn honorific_row_host(content: &[Token]) -> Option<HonorificHost> {
    let x = honorific_host_content(content)?;
    let row = honorific_row_of(HONORIFIC_HOST_ROWS.get(), x)?;
    Some(HonorificHost { stem: honorific_row_stem(row)?, aspect: row.aspect })
}

pub fn honorific_host(dictionary: &Dictionary, content: &[Token]) -> Option<HonorificHost> {
    if let Some(host) = honorific_row_host(content) {
        return Some(host);
    }
    let x = honorific_host_content(content)?;
    if !(x.is(pos::VERB) && x.form.is_stem_continuative()) {
        return None;
    }
    let stem = honorific_verb_stem(dictionary, x)?;
    Some(HonorificHost { stem, aspect: HostAspect::Plain })
}

fn honorific_de_wa(tokens: &[Token], bunsetsu: &Bunsetsu, stem: Stem) -> Option<(Stem, Inflection)> {
    let after = tokens.get(bunsetsu.function.end);
    if !after.is_none_or(|token| token.is_question_mark()) {
        return None;
    }
    let tense = if stem.kind == PredKind::Action {
        Tense::Past
    } else {
        Tense::NonPast
    };
    let layer = Layer::new(
        LayerOp::Negate(NegKind::Copula),
        Join::Adnominal { past: tense == Tense::Past },
        HONORIFIC_DE_WA_NEGATED_NOMINAL,
        PredKind::Descriptive,
    );
    Some((
        Stem::layered_regular(&stem, layer),
        Inflection::plain(FrameEnding::DECLARATIVE, "chain.honorific_de_wa").with_polite(true),
    ))
}

struct HonorificKamoTail<'a> {
    tense: Tense,
    no: &'a Token,
    ka: &'a Token,
    mo: &'a Token,
}

fn honorific_kamo_shape(function: &[Token]) -> Option<HonorificKamoTail<'_>> {
    match function {
        [datta, ta, no, ka, mo]
            if datta.is_da_aux()
                && datta.form == CForm::CONTINUATIVE_SOKUONBIN
                && ta.is_ta_aux() =>
        {
            Some(HonorificKamoTail { tense: Tense::Past, no, ka, mo })
        }
        [na, no, ka, mo] if na.is_da_aux() && na.surface.as_ref() == "な" => {
            Some(HonorificKamoTail { tense: Tense::NonPast, no, ka, mo })
        }
        _ => None,
    }
}

fn honorific_kamo_tail(function: &[Token], quote_next: QuoteNextContext<'_>) -> Option<Inflection> {
    let tail = honorific_kamo_shape(function)?;
    (tail.no.is(pos::NOMINALIZING_PARTICLE)
        && tail.ka.is_lemma(pos::PARTICLE, "か")
        && tail.mo.is_surface(pos::BINDING_PARTICLE, "も")
        && quote_next.next_is_shireru())
    .then(|| {
        Inflection::plain(
            ir::embedded_question(false, &[ir::Particle::Also]),
            "chain.honorific_no_kamo",
        )
        .with_tense(tail.tense)
    })
}

pub fn interpret_honorific_copula(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<(Stem, Inflection)> {
    let copula = tokens.get(bunsetsu.content.end)?;
    let function = bunsetsu.function(tokens);
    let is_de_wa = is_honorific_de_wa(function);
    if !(is_de_wa || copula.is_da_or_desu_aux()) {
        return None;
    }
    let host = honorific_host(dictionary, bunsetsu.content(tokens))?;
    if is_de_wa {
        return honorific_de_wa(tokens, bunsetsu, host.stem);
    }
    if let Some(inflection) = honorific_kamo_tail(function, quote_next) {
        return Some((host.stem, inflection));
    }
    let mut inflection = parse_copula_chain(
        tokens,
        bunsetsu.content.end,
        bunsetsu,
        quote_next,
        false,
        true,
    )?;
    inflection.tense = host.bare_final_tense(&inflection);
    ask_listener_directly(&mut inflection, function, quote_next);
    Some((host.stem, inflection))
}

fn ask_listener_directly(
    inflection: &mut Inflection,
    function: &[Token],
    quote_next: QuoteNextContext<'_>,
) {
    let polite_guess_asked = matches!(
        function,
        [.., darou, ka] if darou.surface.as_ref() == "でしょう"
            && ka.is_surface(pos::FINAL_PARTICLE, "か")
    );
    let wonders = inflection.ending.frames.contains(&ir::Frame::Modal(ir::ModalKind::Wonder));
    if polite_guess_asked && wonders && inflection.tense == Tense::NonPast && quote_next.is_final() {
        inflection.ending = FrameEnding::QUESTION.keep_marks(inflection.ending);
    }
}

pub fn interpret_ja_tail_after_head(
    head: &Token,
    tail: &[Token],
    quote_next: QuoteNextContext<'_>,
) -> Option<Inflection> {
    let mut tokens: Vec<Token> = Vec::with_capacity(tail.len() + 1);
    tokens.push(head.clone());
    tokens.extend_from_slice(tail);
    let end = tokens.len();
    let synthetic = Bunsetsu::one_token_content(0, end, BunsetsuKind::Nominal, SegRule::Nominal);
    parse_copula_chain(&tokens, 1, &synthetic, quote_next, false, false)
}

fn plain_head_pos(head: &Token) -> Option<crate::token::Pos> {
    if head.is(pos::ADJECTIVAL_NOUN_AUX_STEM) {
        Some(pos!("形状詞-一般"))
    } else if head.is(pos::NOUN_AUX_STEM) {
        Some(pos!("名詞-普通名詞-一般"))
    } else {
        None
    }
}

pub fn is_bare_tte_tail(tail: &[Token]) -> bool {
    is_bare_tte_function(tail)
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum HeadOrigin {
    Construction,
    NounHeadRow,
}

impl HeadOrigin {
    fn opens_function_run(self, head: &Token) -> bool {
        self == HeadOrigin::NounHeadRow && head.is(pos::NOUN) && !head.is(pos::NOUN_AUX_STEM)
    }
}

pub fn interpret_copula_after_head(
    head: &Token,
    tail: &[Token],
    quote_next: QuoteNextContext<'_>,
    origin: HeadOrigin,
) -> Option<Inflection> {
    let mut tokens: Vec<Token> = Vec::with_capacity(tail.len() + 1);
    tokens.push(head.clone());
    if let Some(pos) = plain_head_pos(head) {
        tokens[0].pos = pos;
    }
    tokens.extend_from_slice(tail);
    let start = if is_bare_tte_function(tail) {
        1
    } else {
        copula_entry_point(&tokens, 1, origin.opens_function_run(head))?
    };
    let end = tokens.len();
    let synthetic = Bunsetsu::one_token_content(0, end, BunsetsuKind::Nominal, SegRule::Nominal);
    if has_de_conjecture(tail)
        && let Some((virtual_tokens, virtual_bunsetsu)) = rewrite_de_aru(&tokens, &synthetic, 1)
        && let Some(parsed) = parse_copula_chain(&virtual_tokens, start, &virtual_bunsetsu, quote_next, false, true)
    {
        return Some(parsed);
    }
    parse_copula_chain(&tokens, start, &synthetic, quote_next, false, true)
}

fn has_de_conjecture(tail: &[Token]) -> bool {
    tail.windows(2).any(|pair| {
        pair[0].is_da_aux()
            && pair[0].surface.as_ref() == "で"
            && pair[1].is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
            && pair[1].form.is(JaForm::Volitional)
    })
}

fn is_ja_token(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(token, SemClass::DaJaLemma)
        && token.has_ja_surface()
}

fn is_baka_surface(surface: &str) -> bool {
    semantic_class::has(surface, SemClass::BakkaSurface)
}

fn starts_with_copula_de_wa(tokens: &[Token]) -> bool {
    matches!(
        tokens,
        [de, wa, ..] if de.is_de_copula() && wa.is_lemma(pos::BINDING_PARTICLE, "は")
    )
}

fn ja_copula_len(tokens: &[Token]) -> Option<usize> {
    if tokens.first().is_some_and(is_ja_token) {
        Some(1)
    } else if starts_with_copula_de_wa(tokens) {
        Some(2)
    } else {
        None
    }
}

fn ja_negative_follows(tail: &[Token]) -> bool {
    ja_copula_len(tail).is_some_and(|len| {
        tail.get(len).is_some_and(|nai| {
            nai.is_lemma_untagged(pos::ADJECTIVE, "無い") || nai.is_lemma(pos::VERB, "有る") || nai.surface.as_ref() == "ない"
        })
    })
}

fn janai_adverbial_noun(head: &Token) -> Option<&'static str> {
    table_word(JANAI_ADVERBIAL_LEMMA_REF, head.lemma.as_ref())
        .or_else(|| table_word(JANAI_ADVERBIAL_SURFACE_REF, head.surface.as_ref()))
}

fn table_word(table: TableRef<JanaiNounRow>, text: &str) -> Option<&'static str> {
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(table, &JanaiNounRowIn { word: text })
    else {
        return None;
    };
    let Realization::Word(word) = row.out() else { return None };
    Some(word)
}

pub fn interpret_independent_head_janai(
    tokens: &[Token],
    segment: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let all = span_tokens(tokens, &segment.span);
    let (head_len, noun, ironic_guard): (usize, String, bool) = match all {
        [to, ka, ja, ..] if to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") && is_ja_token(ja) => {
            (2, "같은 것".to_owned(), false)
        }
        [de, mo, ja, ..]
            if de.is_de_copula_or_case()
                && mo.is_surface(pos::BINDING_PARTICLE, "も")
                && is_ja_token(ja) =>
        {
            (2, "하지만".to_owned(), false)
        }
        [da, tte, ja, ..]
            if da.is_copula(CopulaForm::Plain)
                && tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
                && is_ja_token(ja) =>
        {
            (2, "그치만".to_owned(), false)
        }
        [da, kara, ja, ..]
            if da.is_copula(CopulaForm::Plain)
                && kara.surface.as_ref() == "から"
                && is_ja_token(ja) =>
        {
            (2, "그래서".to_owned(), false)
        }
        [h, ja, ..]
            if h.is(pos::ADVERBIAL_PARTICLE) && is_baka_surface(h.surface.as_ref()) && is_ja_token(ja) =>
        {
            (1, "바보".to_owned(), false)
        }
        [h, ja @ ..] if h.is(pos::ADVERBIAL_PARTICLE) && ja_copula_len(ja).is_some() => {
            let noun = janai_adverbial_noun(h)?;
            (1, noun.to_owned(), semantic_class::has_sym(h.lemma.sym(), SemClass::DakeBakariLemma))
        }
        [h, ja, ..] if h.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "過ぎ") && is_ja_token(ja) => (1, "너무 심한 것".to_owned(), false),
        [h, ja, ..] if h.is(pos::INTERJECTION) && is_ja_token(ja) => {
            let is_stretched_ii = h.surface.chars().all(|c| matches!(c, 'い' | 'ぃ' | 'ー' | 'イ'));
            if is_stretched_ii {
                return None;
            }
            if is_baka_surface(h.surface.as_ref()) {
                (1, "바보".to_owned(), false)
            } else {
                let words = translate_content_words(dictionary, std::slice::from_ref(h));
                if words.iter().any(|word| word.unknown) {
                    return None;
                }
                (1, join_nominal_words(&words)?, false)
            }
        }
        _ => return None,
    };
    let tail = &all[head_len..];
    if !ja_negative_follows(tail) {
        return None;
    }
    if tail.last().is_some_and(|t| t.surface.as_ref() == "なかっ")
        || (matches!(tail, [_, nai] if nai.form.is_plain(JaForm::Continuative)) && quote_next.next_naru_negated())
    {
        return None;
    }
    if ironic_guard
        && quote_next.is_final()
        && tail[2..].iter().any(|t| t.is(pos::FINAL_PARTICLE) && t.lemma.as_ref() == "か")
    {
        return None;
    }
    if let [_, nai, ka, mo, after @ ..] = tail
        && nai.is_nai_adjective()
        && nai.form.is(JaForm::Terminal)
        && (ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") || ka.is_lemma(pos::FINAL_PARTICLE, "か"))
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
    {
        let base = Stem::new(
            format!("{} 아니", semantic_class::negated_copula_subject(&noun)),
            PredKind::Descriptive,
        );
        return kamo_conjecture_from_base(base, false, quote_next.next_is_shireru(), after);
    }
    let head = &all[head_len - 1];
    let inflection = interpret_ja_tail_after_head(head, tail, quote_next)?;
    if inflection.polarity != Polarity::Negative {
        return None;
    }
    Some(NominalChainMatch {
        words: vec![NominalWord::plain(noun, "chain.independent_head_janai")],
        tail: NominalTail::Copula(inflection),
        rule_id: "chain.independent_head_janai",
        ..Default::default()
    })
}
