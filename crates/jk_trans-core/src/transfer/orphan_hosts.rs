use crate::token::{CopulaForm, joined_surface, pos};
use crate::ja_form::{CForm, JaForm};
use crate::transfer::context::punct::ELLIPSIS_MARKS;
use super::*;
use crate::transfer::table_eval::columns::{FactsIn, ShapeInputs};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, TableRef, expect_column};
use crate::transfer::table_eval;
use crate::case_frame::log_particle;
use crate::transfer::token_repair::broken_tail::is_stretch_char;
use crate::semantic_class::{self, SemClass};
use crate::transfer::grammar::PoliteCloseCode;
use crate::transfer::table_eval::static_tables::{
    COMMA_POLITE_CLOSE_REF, CommaPoliteCloseRow, CommaPoliteCloseRowIn, NoBareRowIn, NoChainRowIn,
    ORPHAN_NO_BARE_REF, ORPHAN_NO_CHAIN_REF,
};
use jk_trans_rules_ir::generate_schema::{NoChainAsk, OrphanSiteCond, PoliteCloseForm, SchemaEnum};
use jk_trans_rules_ir::table_ref::{OutOf, Shape, col};

expect_column!(CommaPoliteCloseRow::TEXT: col::Text<col::Whole>);

pub fn comma_is_ne_or_na(token: &Token) -> bool {
    token.is_final_particle_of(SemClass::FinalNeNa)
}

pub struct OrphanNo {
    pub korean: &'static str,
    pub copula: &'static str,
    pub ask: NoChainAsk,
}

pub fn orphan_no_chain(tokens: &[Token], segment: &Bunsetsu) -> Option<OrphanNo> {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let has_na = span
        .first()
        .is_some_and(|na| na.is_da_aux() && na.surface.as_ref() == "な");
    let rest = if has_na { &span[1..] } else { span };
    let (head, tail) = rest.split_first()?;
    let is_no = head.is(pos::PARTICLE) && head.surface.as_ref() == "の";
    let is_n = head.is_surface(pos::NOMINALIZING_PARTICLE, "ん");
    if !is_no && !is_n {
        return None;
    }
    if tail.iter().any(|token| !(token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))) {
        return None;
    }
    if !tokens.get(segment.span.end).is_none_or(is_punctuation) {
        return None;
    }
    let fact = |cond: OrphanSiteCond| match cond {
        OrphanSiteCond::NoParticle => is_no,
        OrphanSiteCond::NaNominalizer => has_na && is_n,
        _ => false,
    };
    let text = joined_surface(tail);
    let bare = NoBareRowIn { first: tail.first(), fact: fact_cell(&fact) };
    let chain = NoChainRowIn { text: &text, fact: fact_cell(&fact) };
    let forms = selected_out(ORPHAN_NO_BARE_REF, &bare).or_else(|| selected_out(ORPHAN_NO_CHAIN_REF, &chain))?;
    Some(OrphanNo { korean: forms.korean, copula: forms.copula, ask: forms.ask })
}

pub struct OrphanBareTail {
    pub korean: &'static str,
    pub adnominal: bool,
}

pub fn orphan_bare_tail(
    tokens: &[Token],
    segment: &Bunsetsu,
    polite: bool,
    copula_host: bool,
) -> Option<OrphanBareTail> {
    let at_break = tokens.get(segment.span.end).is_none_or(is_punctuation);
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    if !at_break {
        return match span {
            [kara] if kara.is(pos::PARTICLE) && kara.surface.as_ref() == "から" => Some(OrphanBareTail {
                korean: if polite { "거니까요" } else { "거니까" },
                adnominal: true,
            }),
            _ => None,
        };
    }
    let adnominal = |plain, polite_form| {
        Some(OrphanBareTail { korean: if polite { polite_form } else { plain }, adnominal: true })
    };
    let is_yo = |token: &Token| token.is_surface(pos::FINAL_PARTICLE, "よ");
    let is_ne = |token: &Token| token.is(pos::FINAL_PARTICLE) && token.lemma.as_ref() == "ね";
    let is_desu = |token: &Token| token.is_copula(CopulaForm::Polite);
    let casual_close = |korean| Some(OrphanBareTail { korean, adnominal: false });
    if span.iter().all(|token| token.is(pos::PARTICLE)) {
        let text = joined_surface(span);
        match &*text {
            word if semantic_class::has(word, SemClass::WonderKaText) => {
                return adnominal("건가", "건가요");
            }
            word if semantic_class::has(word, SemClass::WonderKamoText) => {
                return adnominal("걸지도", "걸지도요");
            }
            "から" => return adnominal("거니까", "거니까요"),
            _ => {}
        }
    }
    match span {
        rest if is_wonder_tail(rest) => adnominal("건가", "건가요"),
        [rashii, rest @ ..]
            if rashii.is_lemma(pos::AUX_VERB, "らしい")
                && rashii.is_modern_dictionary_form()
                && rest.iter().all(|token| {
                    (token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
                        && !semantic_class::has_exact_lemma(token, SemClass::DesuMasuLemma)
                }) =>
        {
            adnominal("것 같아", "것 같아요")
        }
        [yo, ne] if is_yo(yo) && is_ne(ne) => adnominal("거지", "거죠"),
        [yo] if is_yo(yo) => adnominal("거야", "거예요"),
        [ne] if copula_host && is_ne(ne) => adnominal("거네", "거네요"),
        [da, yo] if is_orphan_da_terminal(da) && is_yo(yo) => adnominal("거야", "거예요"),
        [da, ne] if is_orphan_da_terminal(da) && is_ne(ne) => adnominal("거네", "거네요"),
        [da, yo, tail] if is_orphan_da_terminal(da) && is_yo(yo) && comma_is_ne_or_na(tail) => {
            adnominal("거지", "거죠")
        }
        [desu] if is_desu(desu) => casual_close("요"),
        [desu, tail] if is_desu(desu) && (is_yo(tail) || is_ne(tail) || tail.is_surface(pos::FINAL_PARTICLE, "か")) => {
            casual_close("요")
        }
        [desu, yo, ne] if is_desu(desu) && is_yo(yo) && is_ne(ne) => casual_close("죠"),
        _ => None,
    }
}

pub fn orphan_host_polite(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    span.last().is_some_and(|last| !last.is(pos::PARTICLE))
        && span
            .iter()
            .any(|token| {
                token.is(pos::AUX_VERB)
                    && semantic_class::has_exact_lemma(token, SemClass::DesuMasuLemma)
            })
}

pub fn orphan_copula_host(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && matches!(segment.content(tokens).last(), Some(last)
            if last.is(pos::NOUN) || last.is(pos::PRONOUN))
        && matches!(segment.function(tokens), [da]
            if (is_orphan_da_terminal(da)
                || da.is_copula(CopulaForm::Polite))
                && da.form.is(JaForm::Terminal))
}

pub fn is_orphan_da_past(span: &[Token]) -> bool {
    matches!(span, [da, ta]
        if is_orphan_da_sokuon(da) && ta.is_ta_aux())
}

pub fn orphan_bare_host(tokens: &[Token], segment: &Bunsetsu) -> bool {
    (matches!(segment.kind, BunsetsuKind::Predicate | BunsetsuKind::Nominal)
        && orphan_no_host(tokens, segment))
        || (segment.kind == BunsetsuKind::Predicate && orphan_host_polite(tokens, segment))
        || orphan_copula_host(tokens, segment)
        || (segment.kind == BunsetsuKind::Independent
            && segment.rule_id == SegRule::OrphanFunction
            && is_orphan_da_past(bunsetsu::span_tokens(tokens, &segment.span)))
        || (segment.kind == BunsetsuKind::Adverbial
            && matches!(segment.content(tokens), [only] if only.is(pos::ADVERB)
                && only.is_deictic_adverb_lemma())
            && matches!(segment.function(tokens), [da, ta]
                if da.is_copula(CopulaForm::PlainPast)
                    && ta.is_ta_aux()))
}

pub fn orphan_no_host(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let Some(last) = span.last() else {
        return false;
    };
    match segment.kind {
        BunsetsuKind::Predicate => {
            !last.is(pos::PARTICLE)
                && !(last.is(pos::AUX_VERB)
                    && semantic_class::has_exact_lemma(last, SemClass::DesuMasuLemma))
        }
        BunsetsuKind::Nominal => {
            segment.function.is_empty()
                && matches!(segment.content(tokens), [only] if only.is(pos::ADJECTIVAL_NOUN))
        }
        BunsetsuKind::Adverbial => {
            segment.function.is_empty()
                && matches!(segment.content(tokens), [only] if only.is_lemma(pos::ADVERB, "そう"))
        }
        BunsetsuKind::Independent => {
            segment.rule_id == SegRule::DictPhrase
                && last.is(pos::VERB)
                && last.form.is(JaForm::Terminal)
        }
        _ => false,
    }
}

fn is_copula_no_host(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && match segment.function(tokens) {
            [na] => na.is_plain_adnominal_da(),
            past => is_orphan_da_past(past),
        }
}

pub fn orphan_no_chain_host(tokens: &[Token], segment: &Bunsetsu) -> bool {
    orphan_no_host(tokens, segment) || is_copula_no_host(tokens, segment)
}

pub fn is_ellipsis_only_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let symbol_tokens = &tokens[segment.span.start..segment.span.end];
    segment.kind == BunsetsuKind::Symbol
        && (segment.event().is_some() || !symbol_tokens.is_empty())
        && symbol_tokens
            .iter()
            .all(|token| token.surface.chars().all(|c| matches!(c, '…' | '‥' | '⋯' | '.')))
}

pub fn orphan_no_follows(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let Some((target, after_comma)) = orphan_tail_target(tokens, segments, index) else {
        return false;
    };
    (orphan_no_chain_host(tokens, &segments[index]) && orphan_no_chain(tokens, target).is_some())
        || (after_comma
            && orphan_bare_host(tokens, &segments[index])
            && orphan_bare_tail(tokens, target, false, orphan_copula_host(tokens, &segments[index]))
                .is_some_and(|tail| tail.adnominal))
}

pub fn comma_desu_follows(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<PoliteClose> {
    let segment = &segments[index];
    if segment.kind != BunsetsuKind::Predicate {
        return None;
    }
    let last = tokens.get(segment.span.end.checked_sub(1)?)?;
    let kamo = semantic_class::has_sym(last.surface.sym(), SemClass::TailMo)
        && last.is(pos::PARTICLE)
        && segment.span.end >= segment.span.start + 2
        && semantic_class::has_sym(
            tokens[segment.span.end - 2].surface.sym(),
            SemClass::ParticleKa,
        );
    let te_end = last.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(last.surface.sym(), SemClass::TeDeSurface);
    if !orphan_no_host(tokens, segment) && !kamo && !te_end {
        return None;
    }
    let (target, after_comma) = orphan_tail_target(tokens, segments, index)?;
    if !after_comma {
        return None;
    }
    if te_end && !orphan_no_host(tokens, segment) {
        return None;
    }
    let renyou = last.form.is(JaForm::Continuative) && last.form != CForm::CONTINUATIVE_FUSION;
    let raw = joined_surface(bunsetsu::span_tokens(tokens, &target.span));
    let fact = |cond: OrphanSiteCond| cond == OrphanSiteCond::RenyouEnd && renyou;
    let input = CommaPoliteCloseRowIn { text: raw.trim_end_matches(is_stretch_char), fact: fact_cell(&fact) };
    if let Some(form) = selected_out(COMMA_POLITE_CLOSE_REF, &input) {
        return Some(polite_close_code(form).close());
    }
    orphan_bare_tail(tokens, target, false, false)
        .is_some_and(|tail| !tail.adnominal)
        .then_some(PoliteCloseCode::Plain.close())
}

pub fn polite_close_code(form: PoliteCloseForm) -> PoliteCloseCode {
    match form {
        PoliteCloseForm::Plain => PoliteCloseCode::Plain,
        PoliteCloseForm::Past => PoliteCloseCode::Past,
        PoliteCloseForm::Renyou => PoliteCloseCode::Renyou,
        PoliteCloseForm::RenyouPast => PoliteCloseCode::RenyouPast,
        PoliteCloseForm::RenyouNegative => PoliteCloseCode::RenyouNegative,
        PoliteCloseForm::RenyouPastNegative => PoliteCloseCode::RenyouPastNegative,
    }
}

pub fn orphan_tail_target<'a>(
    tokens: &[Token],
    segments: &'a [Bunsetsu],
    index: usize,
) -> Option<(&'a Bunsetsu, bool)> {
    let mut cursor = index + 1;
    let mut after_comma = false;
    match segments.get(cursor) {
        Some(first)
            if first.kind == BunsetsuKind::Symbol
                && first.span.end - first.span.start == 1
                && tokens[first.span.start].is(pos::COMMA) =>
        {
            cursor += 1;
            after_comma = true;
        }
        _ => {
            let start = cursor;
            while segments
                .get(cursor)
                .is_some_and(|segment| is_ellipsis_only_segment(tokens, segment))
            {
                cursor += 1;
            }
            let has_ellipsis_char = segments[start..cursor].iter().any(|segment| {
                tokens[segment.span.start..segment.span.end]
                    .iter()
                    .any(|token| token.surface.chars().any(|c| ELLIPSIS_MARKS.contains(&c)))
            });
            if cursor == start || !(cursor - start >= 2 || has_ellipsis_char) {
                return None;
            }
        }
    }
    segments
        .get(cursor)
        .filter(|target| {
            target.kind == BunsetsuKind::Independent && target.rule_id == SegRule::OrphanFunction
        })
        .map(|target| (target, after_comma))
}

pub fn is_wonder_ka_na(ka: &Token, na: &Token) -> bool {
    ka.is_surface(pos::FINAL_PARTICLE, "か")
        && na.is(pos::FINAL_PARTICLE)
        && na.lemma.as_ref() == "な"
        && !na.has_wave_dash()
}

pub fn is_wonder_kashira(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "かしら") && !token.has_wave_dash()
}

pub fn is_wonder_tail(rest: &[Token]) -> bool {
    match rest {
        [kashira] => is_wonder_kashira(kashira),
        [first, second] => {
            is_wonder_ka_na(first, second)
                || is_wonder_kashira(first) && second.is_ne_final_without_wave_mark()
        }
        _ => false,
    }
}

pub fn is_orphan_da_terminal(token: &Token) -> bool {
    token.is_copula(CopulaForm::Plain)
}

pub fn is_orphan_da_sokuon(token: &Token) -> bool {
    token.is_copula(CopulaForm::PlainPast)
}

pub fn no_sem_class(_: &str) -> bool {
    false
}

pub fn fact_cell<'a, E: SchemaEnum>(fact: &'a dyn Fn(E) -> bool) -> FactsIn<'a, E> {
    FactsIn { lemma: None, head: None, fact, class: &no_sem_class }
}

pub fn selected_out<'a, S: Shape>(table: TableRef<S>, input: &S::In<'a>) -> Option<OutOf<S>>
where
    S::In<'a>: ShapeInputs,
{
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(table, input) else {
        return None;
    };
    log_particle(row);
    Some(row.out())
}
