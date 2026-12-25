use crate::token::{joined_surface, pos, PosClass};
use super::*;
use super::super::super::guard::{copula_after_to, copula_quote, copula_to};
use super::super::super::stages::first_hit;
use crate::transfer::grammar::has_clause_interrogative_before;
use crate::transfer::grammar::predicate_chain::adnominal::tte_misc::copula_tte_ending;
use super::super::guard::CopulaSite;
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::{DANO_PARTICLE, DEFAULT_SURFACE};

#[derive(Clone, Copy, PartialEq, Eq)]
enum StateBasis {
    Circumstance,
    Ground,
}

struct ToSignals {
    plain_da: bool,
    basis_kind: Option<StateBasis>,
    state_condition: bool,
    ellipsis_condition: bool,
}

pub fn copula_quote_tails(input: CopulaInput<'_>, state: &mut CopulaState) -> CopulaStep {
    if state.ending.is_some() {
        return Ok(());
    }
    let claimed_quote = first_hit!(site = &CopulaSite::at_cursor(&input, &*state),
        |member| { member(&input, &mut *state); state.ending.is_some() };
        copula_quote::COPULA_QUOTE_DANO_ENUMERATION => dano_enumeration,
        copula_quote::COPULA_QUOTE_KA_TO_WONDER => ka_to_wonder,
        "CopulaQuoteQuoteTail" => quote_tail,
        copula_quote::COPULA_QUOTE_TSUU_N_IDIOM => tsuu_n_idiom,
        copula_quote::COPULA_QUOTE_TO_BAKARI => to_bakari,
        copula_quote::COPULA_QUOTE_DATTATTE_QUOTE => dattatte_quote,
        copula_quote::COPULA_QUOTE_TTE_PARTICLE => tte_particle_tail,
        copula_quote::COPULA_QUOTE_KKE_QUOTE => kke_quote,
        copula_quote::COPULA_QUOTE_TO_PARTICLE_TAIL => to_particle_tail,
        copula_quote::COPULA_QUOTE_TSUU_RENTAI => tsuu_rentai,
        "CopulaQuoteNoTail" => no_tail,
        copula_quote::COPULA_QUOTE_TTE_BA_INSISTENT => tte_ba_insistent,
        copula_quote::COPULA_QUOTE_TO_TOKA_OR_HEARSAY => to_toka_or_hearsay,
        copula_quote::COPULA_QUOTE_TOKA_TAIL => toka_tail,
    );
    if claimed_quote.is_some() {
        return Ok(());
    }
    let signals = to_signals(&input, state);
    let claimed_to = first_hit!(site = &CopulaSite::at_cursor(&input, &*state),
        |member| { member(&input, &signals, &mut *state); state.ending.is_some() };
        copula_to::COPULA_QUOTE_PAST_TO => past_to,
        copula_to::COPULA_QUOTE_QUOTATIVE_TO => quotative_to,
        copula_to::COPULA_QUOTE_CONDITIONAL_TO => conditional_to,
    );
    if claimed_to.is_some() {
        return Ok(());
    }
    first_hit!(site = &CopulaSite::at_cursor(&input, &*state),
        |member| { member(&input, &mut *state); state.ending.is_some() };
        copula_after_to::COPULA_QUOTE_TO_NE_CONDITION => to_ne_condition,
        copula_after_to::COPULA_QUOTE_KA_NA_TTE => ka_na_tte,
        copula_after_to::COPULA_QUOTE_KA_NA_TO => ka_na_to,
        copula_after_to::COPULA_QUOTE_TO_EXCLAIM => to_exclaim,
        copula_after_to::COPULA_QUOTE_PAST_KA_NOU => past_ka_nou,
    );
    Ok(())
}

fn dano_enumeration(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { slice, .. } = *input;
    let CopulaState { cursor, tense, .. } = *state;
    let (dano_at, dano_cursor) = if tense == Tense::Past { (2, 2) } else { (0, 1) };
    if cursor == dano_cursor
        && let Some(suffix) = dano_enumeration_suffix(input, dano_at)
    {
        state.cursor = slice.len();
        state.ending = Some(FrameEnding::dano(suffix));
    }
}

pub(in super::super) fn dano_enumeration_suffix(input: &CopulaInput<'_>, dano_at: usize) -> Option<&'static str> {
    let CopulaInput { tokens, bunsetsu, quote_next, slice, .. } = *input;
    let da = slice.get(dano_at)?;
    let no = slice.get(dano_at + 1)?;
    if !is_dano_member_no(da, no) || !dano_enumerated(tokens, bunsetsu.content.end + dano_at + 1) {
        return None;
    }
    dano_tail_suffix(slice.get(dano_at + 2..)?, quote_next.head_is_nominal)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DanoHead {
    Any,
    Nominal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DanoTail {
    Any,
    Ends,
}

struct DanoParticle {
    particle: &'static str,
    pos: Option<PosClass>,
    head: DanoHead,
    tail: DanoTail,
    suffix: &'static str,
}

impl DanoParticle {
    fn applies(&self, particle: &Token, ends_tail: bool, head_is_nominal: bool) -> bool {
        particle.surface.as_ref() == self.particle
            && self.pos.is_none_or(|class| particle.is(class))
            && (self.head == DanoHead::Any || head_is_nominal)
            && (self.tail == DanoTail::Any || ends_tail)
    }
}

static DANO_PARTICLES: DataTable<Vec<DanoParticle>> = DataTable::new(load_dano_particles);

fn load_dano_particles() -> Result<Vec<DanoParticle>, String> {
    data_table::load_rows(&DANO_PARTICLE)?.iter().map(dano_particle_of).collect()
}

fn dano_particle_of(row: &Row<'static>) -> Result<DanoParticle, String> {
    let class = match row.cell(1) {
        DEFAULT_SURFACE => None,
        prefix => match PosClass::of_prefix(prefix) {
            Some(class) => Some(class),
            None => return Err(row.cell_error(1, "unknown part of speech prefix")),
        },
    };
    let head = match row.cell(2) {
        DEFAULT_SURFACE => DanoHead::Any,
        "noun" => DanoHead::Nominal,
        _ => return Err(row.cell_error(2, "head is * or noun")),
    };
    let tail = match row.cell(3) {
        DEFAULT_SURFACE => DanoTail::Any,
        "end" => DanoTail::Ends,
        _ => return Err(row.cell_error(3, "tail is * or end")),
    };
    Ok(DanoParticle { particle: row.cell(0), pos: class, head, tail, suffix: row.cell(4) })
}

fn dano_tail_suffix(tail: &[Token], head_is_nominal: bool) -> Option<&'static str> {
    let Some((particle, rest)) = tail.split_first() else {
        return Some("");
    };
    DANO_PARTICLES
        .get()
        .iter()
        .find(|row| row.applies(particle, rest.is_empty(), head_is_nominal))
        .map(|row| row.suffix)
}

pub(in super::super) fn check_dano_particles() -> Result<(), String> {
    DANO_PARTICLES.check()
}

fn ka_to_wonder(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, head, .. } = *input;
    if (head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::ADJECTIVAL_NOUN))
        && !head.is(pos::NOUN_PROPER)
        && !is_single_hiragana(head)
        && let [ka, to, more @ ..] = &slice[state.cursor..]
        && ka.is(pos::FINAL_PARTICLE)
        && to.is(pos::CASE_PARTICLE)
        && let Some(kind) = match more {
            [] if quote_next.quote.wonder_follow() && !quote_next.quote.licenses_tte_quote() => Some(ir::WONDER_VOLITIONAL),
            [] if quote_next.kind().is_none_or(|kind| kind == BunsetsuKind::Symbol) => Some(FrameEnding::WONDER_WISH),
            [mo] if quote_next.quote.wonder_follow() && mo.is_surface(pos::BINDING_PARTICLE, "も") => Some(ir::WONDER_VOLITIONAL_ALSO),
            [ha] if quote_next.quote.wonder_follow() && ha.is_lemma(pos::BINDING_PARTICLE, "は") => Some(ir::WONDER_VOLITIONAL_TOPIC),
            _ => None,
        }
    {
        state.cursor = slice.len();
        state.ending = Some(kind);
    }
}

fn datte_quote_ending(input: &CopulaInput<'_>, tail: &QuoteTail, cursor: usize) -> Option<FrameEnding> {
    let CopulaInput { tokens, bunsetsu, quote_next, slice, start, .. } = *input;
    let quoted = cursor == 1
        && slice[0].is_copula(crate::token::CopulaForm::Plain)
        && tail.is_tte
        && !tail.has_ka
        && !quote_next.is_final()
        && datte_closes_quote(tokens, bunsetsu, start, quote_next);
    quoted.then(|| {
        if quote_next.next_is_factive_verb() {
            ir::quote_factive()
        } else if next_noun_takes_quote(quote_next) {
            ir::quote_adnominal(QuoteMood::Declarative)
        } else {
            ir::quotative(QuoteMood::Declarative)
        }
    })
}

fn quote_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { tokens, bunsetsu, quote_next, slice, head, is_function_word_content, .. } = *input;
    let CopulaState { cursor, polite, .. } = *state;
    if let Some(tail) = quote_tail_from(slice, cursor).or_else(|| {
        quote_tail_from_connective_to(slice, cursor)
            .filter(|_| licenses_connective_to_quote(quote_next))
    })
        && cursor + tail.consumed == slice.len()
        && !tail.followed_by_iu
        && !is_remote_demonstrative_host(head, &tail, quote_next)
        && let Some(quote_ending) = datte_quote_ending(input, &tail, cursor).or_else(|| {
            (cursor == 1
                && slice[0].is_copula(crate::token::CopulaForm::Plain)
                && tail.is_tte
                && !tail.has_ka
                && datte_echoes(tokens, bunsetsu, input.start, quote_next))
            .then(|| {
                if quote_next.is_comma() && telling_verb_follows(&tokens[input.start + 2..]) {
                    ir::quotative(QuoteMood::Declarative)
                } else {
                    FrameEnding::HEARSAY
                }
            })
        }).or_else(|| {
            copula_quote_ending(
                &tail,
                quote_next,
                head.is(pos::ADVERB),
                is_interrogative_word(head) || has_clause_interrogative_before(tokens, bunsetsu.span.end),
            )
        }).or_else(|| {
            (polite
                && cursor >= 1
                && tail.is_tte
                && !tail.has_ka
                && !is_function_word_content
                && !quote_next.is_final()
                && !quote_next.is_comma()
                && !tokens.get(bunsetsu.span.end).is_some_and(|next| next.surface.starts_with('ば')))
            .then(|| ir::quotative(QuoteMood::Declarative))
        })
        .or_else(|| {
            (!polite
                && cursor == 1
                && slice[0].is_copula(crate::token::CopulaForm::Plain)
                && tail.is_tte
                && !tail.has_ka
                && !is_function_word_content
                && !quote_next.quote.licenses_tte_quote()
                && quote_next.next_is_formal_nominal_head())
            .then(|| ir::quote_adnominal(QuoteMood::Declarative))
        })
    {
        let bare_tte = quote_ending == FrameEnding::HEARSAY
            && slice.last().is_some_and(Token::is_tte_surface_quote);
        state.cursor = cursor + tail.consumed;
        state.ending = Some(if bare_tte {
            quote_next.sentence.final_tte_ending(quote_ending)
        } else {
            quote_ending
        });
    }
}

fn licenses_connective_to_quote(quote_next: QuoteNextContext<'_>) -> bool {
    quote_next.quote.licenses_nominal_copula_quote() || quote_next.next_is_remote_copula_quote()
}

fn is_remote_demonstrative_host(head: &Token, tail: &QuoteTail, quote_next: QuoteNextContext<'_>) -> bool {
    !tail.is_tte
        && semantic_class::has_exact_lemma(head, SemClass::DeicticThingPronoun)
        && !quote_next.quote.licenses_tte_quote()
}

fn tsuu_n_idiom(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    if let Some(kind) = tsuu_n_idiom_kind(&slice[state.cursor..], quote_next.is_final()) {
        state.cursor = slice.len();
        state.ending = Some(kind);
        state.rule_id = "chain.tsuu_n_idiom";
        state.tag = CopulaTag::Other;
    }
}

fn limited_quote(
    limit: &Token,
    rest: &[Token],
    quote_next: QuoteNextContext<'_>,
) -> Option<(FrameEnding, &'static str)> {
    if limit.lemma.as_ref() != "ばかり" {
        return (rest.is_empty() && quote_next.site.kind() == Some(BunsetsuKind::Predicate))
            .then_some((ir::quote_focus(Particle::Only), "chain.quote_dake"));
    }
    let text = match rest {
        [ni] if ni.is_surface(pos::CASE_PARTICLE, "に") => Some(" 듯이"),
        [] => bakari_text(
            &quote_next.site,
            quote_next.thought_follow().is_some() || quote_next.quote.bakari_thinking(),
        ),
        _ => None,
    }?;
    Some((ir::quote_tte_suffix(QuoteMood::Declarative, text), "chain.quote_bakari"))
}

fn to_bakari(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    if let [to, limit, rest @ ..] = &slice[state.cursor..]
        && to.is(pos::CASE_PARTICLE)
        && limit.is(pos::ADVERBIAL_PARTICLE)
        && let Some((ending, rule_id)) = limited_quote(limit, rest, quote_next)
    {
        state.cursor = slice.len();
        state.ending = Some(ending);
        state.rule_id = rule_id;
        state.tag = CopulaTag::Other;
    }
}

fn dattatte_quote(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    let cursor = state.cursor;
    {
        let mid_sentence = !quote_next.is_final();
        let noun_follows = quote_next.next_is_nominal() && !quote_next.is_comma();
        match &slice[cursor..] {
            [tte] if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って") && mid_sentence => {
                state.cursor = slice.len();
                state.ending = Some(if noun_follows && quote_next.next_is_formal_nominal() {
                    ir::quote_adnominal(QuoteMood::Declarative)
                } else {
                    ir::quotative(QuoteMood::Declarative)
                });
                state.rule_id = "chain.dattatte_quote";
                state.tag = CopulaTag::Other;
            }
            [to, ha]
                if to.is_surface(pos::CASE_PARTICLE, "と")
                    && ha.is_lemma(pos::BINDING_PARTICLE, "は")
                    && (noun_follows || quote_next.kind() == Some(BunsetsuKind::Predicate)) =>
            {
                state.cursor = slice.len();
                state.ending = Some(FrameEnding::NANTE);
                state.rule_id = "chain.datta_towa_surprise";
                state.tag = CopulaTag::Other;
            }
            _ => {}
        }
    }
}

fn tte_particle_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    let tail = &slice[state.cursor..];
    let Some((ending, rule_id)) = quoted_dake_tail(tail, quote_next).or_else(|| {
        copula_tte_ending(tail, quote_next.is_final()).map(|ending| (ending, "chain.copula_tte_particle"))
    }) else {
        return;
    };
    state.polite |= tail.get(2).is_some_and(Token::has_desu_lemma);
    state.cursor = slice.len();
    state.ending = Some(ending);
    state.rule_id = rule_id;
    state.tag = CopulaTag::Other;
}

fn kke_quote(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let [kke, _] = &input.slice[state.cursor..] else {
        return;
    };
    if !kke.is(pos::FINAL_PARTICLE) {
        return;
    }
    state.cursor = input.slice.len();
    state.tense = Tense::Past;
    state.ending = Some(ir::quotative(QuoteMood::Question));
    state.rule_id = "chain.copula_kke_quote";
    state.tag = CopulaTag::Other;
}

fn quoted_dake_tail(
    tail: &[Token],
    quote_next: QuoteNextContext<'_>,
) -> Option<(FrameEnding, &'static str)> {
    let [tte, dake, rest @ ..] = tail else {
        return None;
    };
    if !(tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
        && dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ"))
    {
        return None;
    }
    let noun_follows = quote_next.next_is_nominal() && !quote_next.is_comma();
    match rest {
        [] if quote_next.is_final_or_comma() => Some((ir::QUOTE_DAKE_BARE, "chain.dattatte_dake")),
        [da] if da.is(pos::AUX_VERB) && da.has_bare_copula_spelling() => {
            Some((ir::QUOTE_DAKE_FINAL, "chain.dattatte_dake_da"))
        }
        [no] if no.is_surface(pos::CASE_PARTICLE, "の") && noun_follows => Some((
            ir::quote_tte_suffix(QuoteMood::Declarative, " 것뿐인"),
            "chain.dattatte_dake_no",
        )),
        _ => None,
    }
}

fn to_particle_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    let CopulaState { cursor, polite, .. } = *state;
    if let [to, particle] = &slice[cursor..]
        && (to.is(pos::CASE_PARTICLE) || to.is(pos::CONJUNCTIVE_PARTICLE))
        && (quote_next.quote.licenses_tte_quote()
            || quote_next.quote.quote_after_break()
            || (cursor >= 1 && !polite && particle.is_lemma(pos::BINDING_PARTICLE, "は")))
        && let Some(kind) = quote_particle_tail_kind(particle)
    {
        state.cursor = slice.len();
        state.ending = Some(kind);
    }
}

fn tsuu_rentai(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    let CopulaState { cursor, polarity, tense, tag, implicit_da_tte, .. } = *state;
    if let [tsuu] = &slice[cursor..]
        && is_tsuu_rentai(tsuu)
        && (implicit_da_tte
            || (tense == Tense::Past && tag == CopulaTag::Terminal)
            || (polarity == Polarity::Negative
                && tag == CopulaTag::Terminal))
        && (quote_next.head_is_nominal
            || (quote_next.kind() == Some(BunsetsuKind::Predicate) && quote_next.next_is_formal_nominal()))
    {
        state.cursor = slice.len();
        state.ending = Some(ir::quote_adnominal(QuoteMood::Declarative));
        state.rule_id = "chain.quote_adnominal_tsuu";
        state.tag = CopulaTag::Other;
    }
}

fn no_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    if let Some(kind) = quote_no_tail_kind(&slice[state.cursor..]) {
        state.cursor = slice.len();
        state.ending = Some(kind);
    }
}

fn tte_ba_insistent(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { slice, sentence_final, .. } = *input;
    if let [tte, last] = &slice[state.cursor..]
        && ((is_tte_or_tsuu(tte) && last.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば"))
            || (sentence_final
                && tte.is_tsuu_aux()
                && last.is_surface(pos::FINAL_PARTICLE, "の")))
    {
        state.cursor = slice.len();
        state.ending = Some(ir::insistent(QuoteMood::Declarative));
    }
}

fn to_toka_or_hearsay(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { slice, sentence_final, .. } = *input;
    let cursor = state.cursor;
    if let [to, particle] = &slice[cursor..]
        && (to.is(pos::CASE_PARTICLE) || to.is(pos::CONJUNCTIVE_PARTICLE))
    {
        if particle.is(pos::ADVERBIAL_PARTICLE) && particle.surface.as_ref() == "か" {
            state.cursor = slice.len();
            state.ending = Some(ir::TOKA);
        } else if sentence_final
            && particle.is(pos::FINAL_PARTICLE)
            && semantic_class::has_sym(particle.surface.sym(), SemClass::CopulaSaNaFinalSurface)
        {
            state.cursor = slice.len();
            state.ending = Some(FrameEnding::HEARSAY);
        }
    }
}

fn toka_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { slice, sentence_final, .. } = *input;
    let cursor = state.cursor;
    if let Some((consumed, suffix)) = toka_copula_tail(&slice[cursor..], sentence_final)
        && cursor + consumed == slice.len()
    {
        state.cursor = slice.len();
        state.ending = Some(if suffix.is_empty() { ir::TOKA } else { ir::toka_suffix(suffix) });
    }
}

fn state_basis(input: &CopulaInput<'_>) -> Option<StateBasis> {
    let CopulaInput { tokens, bunsetsu, head, .. } = *input;
    let joined = joined_surface(&tokens[bunsetsu.content.start..bunsetsu.content.end]);
    if semantic_class::has_sym(head.surface.sym(), SemClass::CopulaCircumstanceHeadSurface) {
        Some(StateBasis::Circumstance)
    } else if semantic_class::has_sym(head.surface.sym(), SemClass::CopulaGroundHeadSurface)
        || semantic_class::has(&joined, SemClass::CopulaKuchiburiSurface)
        || joined.ends_with("口ぶり")
    {
        Some(StateBasis::Ground)
    } else {
        None
    }
}

fn to_signals(input: &CopulaInput<'_>, state: &CopulaState) -> ToSignals {
    let CopulaInput { tokens, bunsetsu, quote_next, head, .. } = *input;
    let CopulaState { cursor, polarity, tense, polite, tag, .. } = *state;
    let plain_da = cursor == 1
        && tag == CopulaTag::Terminal
        && !polite
        && tense == Tense::NonPast
        && polarity == Polarity::Affirmative;
    let basis_kind = state_basis(input);
    let state_condition = plain_da
        && basis_kind.is_some()
        && !quote_next.quote.licenses_nominal_copula_quote()
        && !quote_next.quote.quote_after_break()
        && !quote_next.next_is_reaction();
    let ellipsis_condition = state_condition
        || plain_da
        && quote_next.punct.ellipsis_only_next
        && !quote_next.quote.quote_after_break()
        && !quote_next.quote.licenses_nominal_copula_quote()
        && ((head.is(pos::ADVERB) && !head.is_deictic_adverb_lemma())
            || head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            || (head.is(pos::SUFFIX) && head.surface.as_ref() == "同士")
            || (head.is(pos::NOUN) && head.lemma.as_ref() == "物")
            || tokens[bunsetsu.content.start].is(pos::ADNOMINAL));
    ToSignals { plain_da, basis_kind, state_condition, ellipsis_condition }
}

fn past_to(input: &CopulaInput<'_>, _: &ToSignals, state: &mut CopulaState) {
    if matches!(&input.slice[state.cursor..], [to] if to.is(pos::CONJUNCTIVE_PARTICLE) || to.is(pos::CASE_PARTICLE)) {
        state.cursor = input.slice.len();
        state.ending = Some(ir::quotative(QuoteMood::Declarative));
    }
}

fn quotative_to(input: &CopulaInput<'_>, signals: &ToSignals, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, head, is_predicate_path, sentence_final, .. } = *input;
    let CopulaState { cursor, tense, .. } = *state;
    if (sentence_final
        || quote_next.quote.quote_after_break()
        || quote_next.quote.licenses_nominal_copula_quote())
        && (tense == Tense::NonPast || !head.is(pos::ADVERB) || is_predicate_path)
        && !signals.ellipsis_condition
        && let [to] = &slice[cursor..]
        && (to.is(pos::CONJUNCTIVE_PARTICLE) || to.is(pos::CASE_PARTICLE))
    {
        state.cursor = slice.len();
        state.ending = Some(ir::quotative(QuoteMood::Declarative));
    }
}

fn conditional_to(input: &CopulaInput<'_>, signals: &ToSignals, state: &mut CopulaState) {
    let CopulaInput { slice, head, is_predicate_path, sentence_final, .. } = *input;
    let CopulaState { cursor, polarity, polite, .. } = *state;
    if (!sentence_final || signals.ellipsis_condition || (polarity == Polarity::Negative && !polite))
        && (!head.is(pos::ADVERB) || signals.plain_da)
        && let [to] = &slice[cursor..]
        && (to.is(pos::CONJUNCTIVE_PARTICLE) || to.is(pos::CASE_PARTICLE))
    {
        state.cursor = slice.len();
        state.ending = Some(if signals.state_condition && signals.basis_kind == Some(StateBasis::Ground) {
            FrameEnding::BY_BASIS
        } else {
            if signals.ellipsis_condition || (head.is(pos::ADVERB) && !is_predicate_path) {
                ir::relation(Rel::CondDeclarative)
            } else {
                ir::relation(Rel::Condition)
            }
        });
    }
}

fn to_ne_condition(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { slice, head, .. } = *input;
    if !head.is(pos::ADVERB)
        && let [to, ne] = &slice[state.cursor..]
        && (to.is(pos::CONJUNCTIVE_PARTICLE) || to.is(pos::CASE_PARTICLE))
        && ne.is(pos::FINAL_PARTICLE)
    {
        state.cursor = slice.len();
        state.ending = Some(ir::relation(Rel::CondDeclarative));
    }
}

fn ka_na_tte(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    if let [ka, na, tte] = &slice[state.cursor..]
        && ka.is(pos::FINAL_PARTICLE)
        && na.is(pos::FINAL_PARTICLE)
        && tte.is(pos::ADVERBIAL_PARTICLE)
    {
        state.cursor = slice.len();
        state.ending = Some(if state.tense == Tense::Past {
            ir::WONDER_NOMINALIZED
        } else {
            ir::WONDER_VOLITIONAL
        });
    }
}

fn ka_na_to(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    if let [ka, na, to] = &slice[state.cursor..]
        && ka.is(pos::FINAL_PARTICLE)
        && na.is(pos::FINAL_PARTICLE)
        && to.is(pos::CASE_PARTICLE)
        && matches!(
            quote_next.kind(),
            None | Some(BunsetsuKind::Symbol | BunsetsuKind::Predicate)
        )
    {
        state.cursor = slice.len();
        state.ending = Some(ir::WONDER_VOLITIONAL);
    }
}

fn to_exclaim(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, .. } = *input;
    if (quote_next.quote.licenses_tte_quote()
        || quote_next.kind().is_none_or(|kind| matches!(kind, BunsetsuKind::Symbol | BunsetsuKind::Predicate)))
        && let Some((to, exclaim)) = slice[state.cursor..].split_last()
        && to.is(pos::CASE_PARTICLE)
        && match exclaim {
            [na] => na.is_surface(pos::FINAL_PARTICLE, "な"),
            [yo, na] => yo.is_surface(pos::FINAL_PARTICLE, "よ") && na.is_surface(pos::FINAL_PARTICLE, "な"),
            _ => false,
        }
    {
        state.cursor = slice.len();
        state.ending = Some(ir::WONDER_EXCLAIM);
    }
}

fn past_ka_nou(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, head, .. } = *input;
    let rest = &slice[state.cursor..];
    if let Some((ka, nou)) = match rest {
            [ka, nou] if nou.is_lemma(pos::FINAL_PARTICLE, "のう") => Some((ka, true)),
            [ka] if is_interrogative_pronoun_head(head) && !quote_next.is_question_punct() => {
                Some((ka, false))
            }
            _ => None,
        }
        && ka.is(pos::FINAL_PARTICLE)
        && !ka.has_wave_dash()
    {
        state.cursor = slice.len();
        state.ending = Some(if is_interrogative_pronoun_head(head) {
            FrameEnding::RECALL
        } else if nou {
            FrameEnding::WONDER
        } else {
            FrameEnding::QUESTION
        });
    }
}

fn toka_copula_tail(rest: &[Token], sentence_final: bool) -> Option<(usize, &'static str)> {
    let is_to = |t: &Token| t.is_enumeration_to();
    let is_ka = |t: &Token| t.is_surface(pos::ADVERBIAL_PARTICLE, "か") || t.is_surface(pos::FINAL_PARTICLE, "か");
    let is_de = |t: &Token| t.surface.as_ref() == "で" && (t.is(pos::CASE_PARTICLE) || t.is_da_aux());
    match rest {
        [to, ka] if is_to(to) && is_ka(ka) => Some((2, "")),
        [to, ka, ha] if is_to(to) && is_ka(ka) && ha.is_lemma(pos::BINDING_PARTICLE, "は") => Some((3, " 하는 건")),
        [to, ka, mo] if is_to(to) && is_ka(ka) && mo.is_surface(pos::BINDING_PARTICLE, "も") => Some((3, " 하는 것도")),
        [to, ka, de] if is_to(to) && is_ka(ka) && is_de(de) => Some((3, " 해서")),
        [to, ka, de, ha] if is_to(to) && is_ka(ka) && is_de(de) && ha.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some((4, " 하는 건"))
        }
        [to, ka, de, mo] if is_to(to) && is_ka(ka) && is_de(de) && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some((4, " 해도"))
        }
        [to, ka, p]
            if sentence_final
                && is_to(to)
                && is_ka(ka)
                && p.is_plain_final_particle(SemClass::FinalNaYoNeLemma) =>
        {
            Some((3, " 말이야"))
        }
        _ => None,
    }
}

fn is_single_hiragana(token: &Token) -> bool {
    token.surface.chars().count() == 1 && token.surface.chars().all(|c| matches!(c, 'ぁ'..='ゖ'))
}
