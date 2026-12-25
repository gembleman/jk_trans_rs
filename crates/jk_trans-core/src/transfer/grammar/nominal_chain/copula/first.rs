use crate::transfer::grammar::adverbial_frame::adverbial_particle_ending;
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::{DEFAULT_SURFACE, NA_NO_CLAUSE_PARTICLE};
use super::*;
use super::tails::quote::dano_enumeration_suffix;

#[derive(Clone, Copy)]
enum FirstShape {
    DanoMember,
    TerminalDa,
    TerminalDesu,
    ColloquialTerminalDesu,
    Datt,
    Deshi,
    De,
    Ja,
    NaNoDeNi,
    NaNoNiParticle,
    NaNoClause,
    NaExplanation,
    Late,
}

impl FirstShape {
    fn name(self) -> &'static str {
        match self {
            FirstShape::DanoMember => "dano_member",
            FirstShape::TerminalDa => "terminal_da",
            FirstShape::TerminalDesu => "terminal_desu",
            FirstShape::ColloquialTerminalDesu => "colloquial_terminal_desu",
            FirstShape::Datt => "datt",
            FirstShape::Deshi => "deshi",
            FirstShape::De => "de",
            FirstShape::Ja => "ja",
            FirstShape::NaNoDeNi => "na_no_de_ni",
            FirstShape::NaNoNiParticle => "na_no_ni_particle",
            FirstShape::NaNoClause => "na_no_clause",
            FirstShape::NaExplanation => "na_explanation",
            FirstShape::Late => "late",
        }
    }
}

type FirstResult = Result<&'static str, Option<Inflection>>;
type FirstBranch = Option<FirstResult>;
type FirstBranchFn = fn(&CopulaInput<'_>, &mut CopulaState) -> FirstBranch;

fn fired(rule_id: &'static str) -> FirstBranch {
    Some(Ok(rule_id))
}

fn rejected() -> FirstBranch {
    Some(Err(None))
}

fn first_or_reject(
    branches: &[FirstBranchFn],
    input: &CopulaInput<'_>,
    m: &mut CopulaState,
) -> FirstResult {
    branches.iter().find_map(|branch| branch(input, m)).unwrap_or(Err(None))
}

fn retry_after_first_morpheme(input: &CopulaInput<'_>) -> Option<Inflection> {
    parse_copula_chain(
        input.tokens,
        input.start + 1,
        input.bunsetsu,
        input.quote_next,
        input.preceded_by_locative,
        input.is_predicate_path,
    )
}

pub fn copula_first_morpheme(input: CopulaInput<'_>, state: &mut CopulaState) -> CopulaStep {
    let shape = classify_first(&input);
    let mut m = CopulaState { tag: CopulaTag::Other, ..*state };
    m.rule_id = match shape {
        FirstShape::DanoMember => first_dano_member(&input, &mut m)?,
        FirstShape::TerminalDa => {
            m.cursor = 1;
            m.tag = CopulaTag::Terminal;
            "nominal.copula_terminal"
        }
        FirstShape::TerminalDesu | FirstShape::ColloquialTerminalDesu => {
            m.cursor = 1;
            m.polite = true;
            m.tag = CopulaTag::Terminal;
            "nominal.copula_terminal"
        }
        FirstShape::Datt => first_datt(&input, &mut m)?,
        FirstShape::Deshi => first_deshi(&input, &mut m)?,
        FirstShape::De => first_de(&input, &mut m)?,
        FirstShape::Ja => first_ja(&input, &mut m)?,
        FirstShape::NaNoDeNi => first_na_no_de_ni(&input, &mut m)?,
        FirstShape::NaNoNiParticle => first_na_no_ni_particle(&input, &mut m)?,
        FirstShape::NaNoClause => first_na_no_clause(&input, &mut m)?,
        FirstShape::NaExplanation => first_na_explanation(&input, &mut m)?,
        FirstShape::Late => first_late(&input, &mut m)?,
    };
    crate::transfer::rule_log::push_branch("copula", || format!("{}.{}", shape.name(), m.rule_id));
    *state = m;
    Ok(())
}

struct FirstShapeRow {
    is_shape: fn(&CopulaInput<'_>) -> bool,
    shape: FirstShape,
}

const FIRST_SHAPES: [FirstShapeRow; 12] = [
    FirstShapeRow { is_shape: is_dano_member_shape, shape: FirstShape::DanoMember },
    FirstShapeRow { is_shape: is_terminal_da_shape, shape: FirstShape::TerminalDa },
    FirstShapeRow { is_shape: is_terminal_desu_shape, shape: FirstShape::TerminalDesu },
    FirstShapeRow {
        is_shape: is_colloquial_terminal_desu_shape,
        shape: FirstShape::ColloquialTerminalDesu,
    },
    FirstShapeRow { is_shape: is_datt_shape, shape: FirstShape::Datt },
    FirstShapeRow { is_shape: is_deshi_shape, shape: FirstShape::Deshi },
    FirstShapeRow { is_shape: is_de_shape, shape: FirstShape::De },
    FirstShapeRow { is_shape: is_ja_shape, shape: FirstShape::Ja },
    FirstShapeRow { is_shape: is_na_no_de_ni_shape, shape: FirstShape::NaNoDeNi },
    FirstShapeRow { is_shape: is_na_no_ni_particle_shape, shape: FirstShape::NaNoNiParticle },
    FirstShapeRow { is_shape: is_na_no_clause_shape, shape: FirstShape::NaNoClause },
    FirstShapeRow { is_shape: is_na_explanation_shape, shape: FirstShape::NaExplanation },
];

fn classify_first(input: &CopulaInput<'_>) -> FirstShape {
    FIRST_SHAPES
        .iter()
        .find(|row| (row.is_shape)(input))
        .map_or(FirstShape::Late, |row| row.shape)
}

fn is_dano_member_shape(input: &CopulaInput<'_>) -> bool {
    input.slice[0].is_plain_adnominal_da() && dano_enumeration_suffix(input, 0).is_some()
}

fn is_terminal_da_shape(input: &CopulaInput<'_>) -> bool {
    input.slice[0].is_copula(CopulaForm::Plain)
}

fn is_terminal_desu_shape(input: &CopulaInput<'_>) -> bool {
    input.slice[0].is_copula(CopulaForm::Polite)
}

fn is_colloquial_terminal_desu_shape(input: &CopulaInput<'_>) -> bool {
    colloquial_terminal_desu(input, &input.slice[0])
}

fn is_datt_shape(input: &CopulaInput<'_>) -> bool {
    input.slice[0].is_copula(CopulaForm::PlainPast)
}

fn is_deshi_shape(input: &CopulaInput<'_>) -> bool {
    input.slice[0].is_copula(CopulaForm::PolitePast)
}

fn is_de_shape(input: &CopulaInput<'_>) -> bool {
    input.slice[0].is_de_copula() || is_case_de_after_copula_head(input.tokens, input.start)
}

fn is_ja_shape(input: &CopulaInput<'_>) -> bool {
    let first = &input.slice[0];
    first.is_fused_copula() || first.is_lemma(pos::BINDING_PARTICLE, "は")
}

fn is_na_no_de_ni_shape(input: &CopulaInput<'_>) -> bool {
    let slice = input.slice;
    !input.is_function_word_content
        && slice[0].is_plain_adnominal_da()
        && slice.len() == 3
        && slice[1].is_explanatory_no()
        && (slice[2].is_de_copula() || slice[2].is_surface(pos::CASE_PARTICLE, "に"))
}

fn is_na_no_ni_particle_shape(input: &CopulaInput<'_>) -> bool {
    let slice = input.slice;
    !input.is_function_word_content
        && slice[0].is_plain_adnominal_da()
        && slice.len() >= 4
        && slice[1].is_surface(pos::NOMINALIZING_PARTICLE, "の")
        && slice[2].is_surface(pos::CASE_PARTICLE, "に")
        && (trailing_final_particles_only(&slice[3..])
            || slice[3..].iter().all(|t| t.is_surface(pos::FINAL_PARTICLE, "のう")))
}

fn is_na_no_clause_case(token: &Token) -> bool {
    token.is(pos::CASE_PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::CopulaNaNoClauseCaseSurface)
}

fn is_na_no_clause_shape(input: &CopulaInput<'_>) -> bool {
    let slice = input.slice;
    slice[0].is_plain_adnominal_da()
        && slice.len() == 3
        && slice[1].is_explanatory_no()
        && (slice[2].is_lemma(pos::BINDING_PARTICLE, "は")
            || is_na_no_clause_case(&slice[2])
            || slice[2].is_mo_particle())
}

fn is_na_explanation_shape(input: &CopulaInput<'_>) -> bool {
    let slice = input.slice;
    !input.is_function_word_content
        && slice[0].is_plain_adnominal_da()
        && slice.len() >= 2
        && slice[1].is_explanatory_no()
}

fn colloquial_terminal_desu(input: &CopulaInput<'_>, token: &Token) -> bool {
    if !token.is_desu_aux() || !token.form.is(JaForm::Terminal) {
        return false;
    }
    let nominal_host = input.bunsetsu.kind == BunsetsuKind::Nominal
        && (input.head.is(pos::NOUN)
            || input.head.is(pos::PRONOUN)
            || input.head.is(pos::SUFFIX_NOMINAL)
            || input.head.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し")
            || input.head.is(pos::ADJECTIVAL_NOUN))
        && !input.head.is(pos::NOUN_AUX_STEM)
        && !kana_surface_uses_kanji_lemma_fallback(input.head);
    let canonical_sou_host = input.bunsetsu.kind == BunsetsuKind::Adverbial
        && input.is_predicate_path
        && input.head.is_lemma(pos::ADVERB, "そう");
    match token.surface.as_ref() {
        _ if semantic_class::has_sym(token.surface.sym(), SemClass::CopulaSouSurface) => {
            nominal_host || canonical_sou_host
        }
        "す" => canonical_sou_host,
        _ => false,
    }
}

fn kana_surface_uses_kanji_lemma_fallback(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_GENERAL)
        && token
            .surface
            .chars()
            .all(|ch| ('\u{3040}'..='\u{309f}').contains(&ch))
        && token
            .lemma
            .as_str().chars()
            .any(|ch| ('\u{3400}'..='\u{9fff}').contains(&ch))
}

fn is_tomo_conjunctive(token: &Token) -> bool {
    token.is_surface(pos::CONJUNCTIVE_PARTICLE, "とも")
}

fn is_hoshii_clause_end(token: &Token) -> bool {
    token.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい") && token.form.function.ends_clause()
}

fn is_dearu_sokuonbin(input: &CopulaInput<'_>) -> bool {
    input.slice[1].form == CForm::CONTINUATIVE_SOKUONBIN
}

fn is_dearu_volitional_to(input: &CopulaInput<'_>) -> bool {
    input.slice[1].form.is(JaForm::Volitional)
        && matches!(&input.slice[2..], [to] if predicate_chain::is_to_particle(to))
}

fn dearu_wish_te_hoshii(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(is_dearu_sokuonbin(input)
        && slice.get(2).is_some_and(is_te_conjunctive)
        && slice.get(3).is_some_and(is_hoshii_clause_end))
    {
        return None;
    }
    let (consumed, tail) = match slice.get(4..) {
        Some([]) => (4, "좋겠다"),
        Some([to]) if predicate_chain::is_to_particle(to) => (5, "좋겠다고"),
        Some([desu]) if desu.is_desu_aux() => (5, "좋겠어요"),
        _ => return rejected(),
    };
    m.cursor = consumed;
    m.ending = Some(ir::cond_wish(tail));
    fired("chain.dearu_wish")
}

fn dearu_te_wa(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !is_dearu_sokuonbin(input) {
        return None;
    }
    let te_wa = crate::token::te_wa_at(input.slice, 2)?;
    m.cursor = 2 + te_wa.len;
    m.ending = Some(ir::TE_WA);
    fired("chain.dearu")
}

fn dearu_te_continuation(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(is_dearu_sokuonbin(input) && slice.get(2).is_some_and(is_te_conjunctive)) {
        return None;
    }
    let (cursor, rel) = if slice.get(3).is_some_and(Token::is_mo_particle) {
        (4, Rel::Even)
    } else {
        (3, Rel::And)
    };
    m.cursor = cursor;
    m.ending = Some(ir::relation(rel));
    fired("chain.dearu")
}

fn dearu_volitional_intention(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !(is_dearu_volitional_to(input) && input.quote_next.next_is_suru()) {
        return None;
    }
    m.cursor = 3;
    m.ending = Some(ir::relation(Rel::Intention));
    fired("chain.dearu")
}

fn dearu_volitional_guess_quote(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !(is_dearu_volitional_to(input) && guess_quote_follows(&input.quote_next)) {
        return None;
    }
    m.cursor = 3;
    m.ending = Some(ir::GUESS_QUOTE);
    fired("chain.dearu")
}

fn dearu_volitional_adnominal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, quote_next, .. } = *input;
    let adnominal = slice.len() == 2
        && slice[1].form.is(JaForm::Volitional)
        && quote_next.kind() == Some(BunsetsuKind::Nominal);
    if !adnominal {
        return None;
    }
    m.cursor = 2;
    m.ending = Some(FrameEnding::ADNOMINAL_PROSPECTIVE);
    fired("chain.dearu")
}

fn dearu_volitional_even(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    let to_or_tomo = slice.get(2).is_some_and(|token| {
        predicate_chain::is_to_particle(token) || is_tomo_conjunctive(token)
    });
    if !(slice[1].form.is(JaForm::Volitional) && to_or_tomo) {
        return None;
    }
    let tomo = slice.get(2).is_some_and(is_tomo_conjunctive);
    let mo_follows = slice.get(3).is_some_and(Token::is_mo_particle);
    m.cursor = if tomo || !mo_follows { 3 } else { 4 };
    m.ending = Some(ir::relation(Rel::Even));
    fired("chain.dearu")
}

fn dearu_volitional_ga_either(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, quote_next, .. } = *input;
    let concessive_site = quote_next.sentence.concessive_cue && quote_next.site.clause_continues();
    let ga_follows = slice.get(2).is_some_and(|token| token.is_surface(pos::CONJUNCTIVE_PARTICLE, "が"));
    if !(slice[1].form.is(JaForm::Volitional) && ga_follows && concessive_site) {
        return None;
    }
    m.cursor = 3;
    m.ending = Some(ir::relation(Rel::Either));
    fired("chain.dearu")
}

fn dearu_conditional_ba(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(slice[1].form.is_plain(JaForm::Conditional) && slice.get(2).is_some_and(is_ba_conjunctive))
    {
        return None;
    }
    m.cursor = 3;
    m.ending = Some(ir::relation(Rel::Condition));
    fired("chain.dearu")
}

fn dearu_past(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !(is_dearu_sokuonbin(input) && input.slice.get(2).is_some_and(Token::is_ta_aux_surface)) {
        return None;
    }
    m.cursor = 3;
    m.tense = Tense::Past;
    fired("chain.dearu")
}

fn dearu_tara(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(is_dearu_sokuonbin(input) && slice.get(2).is_some_and(Token::is_tara_aux)) {
        return None;
    }
    Some(dattara_conditional(input, m, &slice[3..]))
}

fn dearu_wish_be(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !slice[1].form.is_stem_continuative() {
        return None;
    }
    let (consumed, wish_past, wish_polite) = dearu_wish_shape(slice)?;
    m.cursor = consumed;
    m.polite = m.polite || wish_polite;
    if wish_past {
        m.tense = Tense::Past;
    }
    let last = &slice[consumed - 1];
    let next_noun = input.tokens.get(input.start + consumed).is_some_and(|next| next.is(pos::NOUN));
    m.ending = Some(if predicate_chain::is_to_particle(last) {
        FrameEnding::WISH_BE_QUOTE
    } else if next_noun && last.form.is(JaForm::Adnominal) {
        FrameEnding::WISH_BE_MODIFIER
    } else {
        FrameEnding::WISH_BE
    });
    fired("chain.dearu_wish_be")
}

fn dearu_stem_end(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !(input.slice[1].form.is_stem_continuative() && input.slice.len() == 2) {
        return None;
    }
    m.cursor = 2;
    m.ending = Some(ir::relation(Rel::And));
    fired("chain.dearu")
}

fn dearu_adnominal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !(input.slice[1].form.is_plain(JaForm::Adnominal) && input.slice.len() == 2) {
        return None;
    }
    m.cursor = 2;
    m.ending = Some(if input.quote_next.next_is_before_head() {
        FrameEnding::NOMINALIZED
    } else if input.quote_next.next_is_time_head() {
        FrameEnding::ADNOMINAL_PROSPECTIVE
    } else {
        FrameEnding::ADNOMINAL
    });
    fired("chain.dearu")
}

fn dearu_terminal_to_mo(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(slice[1].form.is_plain(JaForm::Terminal)
        && slice.get(3).is_some_and(Token::is_mo_particle)
        && slice.get(2).is_some_and(predicate_chain::is_to_particle))
    {
        return None;
    }
    m.cursor = 4;
    m.ending = Some(ir::relation(Rel::Even));
    fired("chain.dearu")
}

const DE_ARU_BRANCHES: [FirstBranchFn; 15] = [
    dearu_wish_te_hoshii,
    dearu_te_wa,
    dearu_te_continuation,
    dearu_volitional_intention,
    dearu_volitional_guess_quote,
    dearu_volitional_even,
    dearu_volitional_adnominal,
    dearu_volitional_ga_either,
    dearu_conditional_ba,
    dearu_past,
    dearu_tara,
    dearu_wish_be,
    dearu_stem_end,
    dearu_adnominal,
    dearu_terminal_to_mo,
];

fn first_de_aru(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    DE_ARU_BRANCHES
        .iter()
        .find_map(|branch| branch(input, m))
        .unwrap_or_else(|| {
            m.cursor = 2;
            Ok("chain.dearu")
        })
}

fn guess_quote_follows(quote_next: &QuoteNextContext<'_>) -> bool {
    quote_next.darou_site().quote_verb
        && (!quote_next.sentence.concessive_cue || quote_next.thought_follow().is_some())
        && !quote_next.site.is_comma()
}

fn first_de_aux_verb(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { is_predicate_path, head, slice, .. } = *input;
    m.cursor = 1;
    m.ending = Some(if slice[0].is_cause_te()
        || (head.is(pos::ADJECTIVAL_NOUN_GENERAL)
            && semantic_class::has_sym(head.lemma.sym(), SemClass::CausalDeAuxShapedLemma))
    {
        ir::relation(Rel::Sequence)
    } else if is_predicate_path {
        ir::relation(Rel::And)
    } else {
        FrameEnding::ADVERBIAL
    });
    Ok("chain.copula_de_aux")
}

fn first_de_connective(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { tokens, end, head, slice, .. } = *input;
    m.cursor = 1;
    let rule_id = if is_nominalizer_head(head) || slice[0].is_cause_te() {
        m.ending = Some(ir::relation(Rel::Sequence));
        "chain.copula_and"
    } else if let Some(site) =
        de_manner_predicate(tokens, end).filter(|_| is_de_manner_head(head))
    {
        m.ending = Some(de_manner_ending(head, &tokens[site.lemma_at], site.reading));
        "chain.copula_de_manner"
    } else if is_compound_deficiency(tokens, end - slice.len(), head) {
        m.ending = Some(FrameEnding::ADVERBIAL);
        "chain.copula_de_manner"
    } else {
        m.ending = Some(ir::relation(Rel::And));
        "chain.copula_and"
    };
    Ok(rule_id)
}

fn is_compound_deficiency(tokens: &[Token], copula_at: usize, head: &Token) -> bool {
    semantic_class::has_sym(head.lemma.untagged_sym(), SemClass::DeficientState)
        && copula_at.checked_sub(2).is_some_and(|modifier| tokens[modifier].is(pos::NOUN))
}

fn is_de_manner_head(head: &Token) -> bool {
    head.is(pos::ADJECTIVAL_NOUN_GENERAL) || head.is(pos::ADJECTIVAL_CAPABLE)
}

#[derive(Clone, Copy)]
enum DeMannerPredicate {
    Open,
    NegatedAuxVerb,
}

#[derive(Clone, Copy)]
struct DeMannerSite {
    lemma_at: usize,
    predicate_at: usize,
    reading: DeMannerPredicate,
}

fn de_manner_predicate(tokens: &[Token], at: usize) -> Option<DeMannerSite> {
    let next = tokens.get(at)?;
    let (predicate_at, reading) = if next.is(pos::VERB_GENERAL) && !next.is_exist_verb() {
        (at, DeMannerPredicate::Open)
    } else if is_de_manner_aux_verb(tokens, at) {
        let negated = is_negated_verb_phrase(tokens, at);
        (at, if negated { DeMannerPredicate::NegatedAuxVerb } else { DeMannerPredicate::Open })
    } else if next.is(pos::NOUN_SURU_CAPABLE)
        && tokens.get(at + 1).is_some_and(|suru| suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"))
    {
        (at + 1, DeMannerPredicate::Open)
    } else {
        return None;
    };
    let predicate = &tokens[predicate_at];
    let after = tokens.get(predicate_at + 1);
    let takes_suffix = after.is_some_and(|after| after.is(pos::SUFFIX));
    let heads_compound_noun = predicate.has_continuative_surface()
        && after.is_some_and(|after| after.is(pos::NOUN));
    if takes_suffix || heads_compound_noun {
        None
    } else {
        Some(DeMannerSite { lemma_at: at, predicate_at, reading })
    }
}

fn is_de_noun_manner_head(head: &Token) -> bool {
    (head.is(pos::NOUN) || head.is(pos::ADJECTIVAL_NOUN))
        && semantic_class::has_sym(head.lemma.sym(), SemClass::DeNounMannerHead)
}

fn head_has_own_subject(input: &CopulaInput<'_>) -> bool {
    let before = input.bunsetsu.content.end.checked_sub(2).and_then(|at| input.tokens.get(at));
    before.is_some_and(|token| {
        token.is_lemma(pos::CASE_PARTICLE, "が")
            || token.is_lemma(pos::BINDING_PARTICLE, "も")
            || (token.is(pos::NOUN) && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
    })
}

fn takes_de_noun_manner(input: &CopulaInput<'_>) -> bool {
    let CopulaInput { tokens, end, slice, head, head_nominalizer, .. } = *input;
    slice.len() == 1
        && !head_nominalizer
        && !slice[0].is_cause_te()
        && is_de_noun_manner_head(head)
        && !head_has_own_subject(input)
        && de_noun_manner_predicate(tokens, end).is_some()
}

fn de_noun_manner_predicate(tokens: &[Token], end: usize) -> Option<DeMannerSite> {
    let mut at = end;
    loop {
        if let Some(site) = de_manner_predicate(tokens, at) {
            let skipped = at > end;
            let negated = skipped && is_negated_through_ability(tokens, site.predicate_at);
            return (!negated).then_some(site);
        }
        at = skip_before_predicate(tokens, at)?;
    }
}

fn skip_before_predicate(tokens: &[Token], at: usize) -> Option<usize> {
    if tokens.get(at)?.is(pos::ADVERB) {
        return Some(at + 1);
    }
    let phrase_len = tokens[at..].iter().take_while(|token| is_object_phrase_member(token)).count();
    let marker_at = at + phrase_len;
    let ends_in_object_marker =
        tokens.get(marker_at).is_some_and(|token| token.is_lemma(pos::CASE_PARTICLE, "を"));
    (phrase_len > 0 && ends_in_object_marker).then_some(marker_at + 1)
}

fn is_object_phrase_member(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::PREFIX)
        || token.is(pos::SUFFIX_NOMINAL)
        || token.is(pos::ADNOMINAL)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is_lemma(pos::CASE_PARTICLE, "の")
}

fn is_negated_through_ability(tokens: &[Token], predicate_at: usize) -> bool {
    tokens[predicate_at + 1..]
        .iter()
        .take_while(|token| extends_verb_phrase(token) || is_ability_complement(token))
        .any(is_negator)
}

fn is_ability_complement(token: &Token) -> bool {
    token.is_lemma(pos::CASE_PARTICLE, "が") || token.is_lemma(pos::VERB, "出来る")
}

fn is_causal_de_manner_head(head: &Token) -> bool {
    semantic_class::has_sym(head.lemma.sym(), SemClass::CausalDeAuxShapedLemma)
        || semantic_class::has_sym(head.lemma.untagged_sym(), SemClass::DeStatePredicate)
}

fn takes_de_manner_route(head: &Token, reading: DeMannerPredicate) -> bool {
    match reading {
        DeMannerPredicate::Open => true,
        DeMannerPredicate::NegatedAuxVerb => is_causal_de_manner_head(head),
    }
}

fn de_manner_ending(head: &Token, predicate: &Token, reading: DeMannerPredicate) -> FrameEnding {
    let causal_head = is_causal_de_manner_head(head);
    let causal_predicate =
        semantic_class::has_sym(predicate.lemma.untagged_sym(), SemClass::DeStatePredicate);
    match reading {
        DeMannerPredicate::NegatedAuxVerb => ir::relation(Rel::Sequence),
        DeMannerPredicate::Open if causal_head || causal_predicate => ir::relation(Rel::Sequence),
        DeMannerPredicate::Open => FrameEnding::ADVERBIAL,
    }
}

fn is_de_manner_aux_verb(tokens: &[Token], end: usize) -> bool {
    tokens.get(end).is_some_and(|next| {
        next.is(pos::VERB_NON_INDEPENDENT)
            && !next.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
            && !semantic_class::has_sym(next.lemma.untagged_sym(), SemClass::ExistencePoliteWord)
    }) && !is_kagen_at(tokens, end + 1)
}

fn is_kagen_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(|token| token.surface.as_ref() == "加減")
}

fn is_negated_verb_phrase(tokens: &[Token], verb: usize) -> bool {
    tokens[verb + 1..].iter().take_while(|token| extends_verb_phrase(token)).any(is_negator)
}

fn extends_verb_phrase(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        || token.is(pos::VERB_NON_INDEPENDENT)
        || token.is(pos::ADJECTIVE_NON_INDEPENDENT)
        || token.is(pos::BINDING_PARTICLE)
        || token.is_te_de()
        || token.is_formal_noun()
}

fn is_negator(token: &Token) -> bool {
    token.is_nai_adjective()
        || (token.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(token, SemClass::NaiNuZuLemma))
}

fn is_after_dake(input: &CopulaInput<'_>) -> bool {
    input.start > 0 && input.tokens[input.start - 1].is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
}

fn dattara_conditional(
    input: &CopulaInput<'_>,
    m: &mut CopulaState,
    after_tara: &[Token],
) -> FirstResult {
    let CopulaInput { quote_next, slice, sentence_final, .. } = *input;
    let rule_id = if after_tara.is_empty() {
        m.ending = Some(ir::relation(Rel::CondDeclarative));
        "chain.dattara_conditional"
    } else {
        let tail_kind = cond_tail_kind(
            CondSite::Dattara,
            after_tara,
            CondTailContext {
                is_final: sentence_final,
                is_comma: quote_next.is_comma(),
                quote_ok: quote_next.quote.licenses_tte_quote(),
                tte_ok: true,
                quote_after_comma: false,
                wishful_stem: false,
            },
        );
        m.ending = Some(tail_kind.ok_or(None)?);
        "chain.dattara_cond_tail"
    };
    m.cursor = slice.len();
    Ok(rule_id)
}

fn is_nara_after_ta(slice: &[Token]) -> bool {
    let Some(nara) = slice.get(2) else {
        return false;
    };
    nara.is_da_aux()
        && nara.surface.as_ref() == "なら"
        && (slice.len() == 3
            || (slice.len() == 4 && slice[3].is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")))
}

fn datt_nara_conditional(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, head, .. } = *input;
    if !(slice.get(1).is_some_and(Token::is_ta_aux_surface)
        && head.lemma.as_ref() != "何"
        && is_nara_after_ta(slice))
    {
        return None;
    }
    m.cursor = slice.len();
    m.tense = Tense::Past;
    m.ending = Some(ir::relation(Rel::CondDeclarative));
    fired("chain.dattara_nara_conditional")
}

fn is_datt_adnominal_site(input: &CopulaInput<'_>) -> bool {
    let CopulaInput { quote_next, slice, .. } = *input;
    slice.len() == 2
        && slice[1].is_ta_aux_surface()
        && (quote_next.head_is_nominal || quote_next.next_is_resemblance_stem())
        && !quote_next.is_comma()
        && !quote_next.next_is_hazu()
        && (is_after_dake(input)
            || slice[1].form.is_plain(JaForm::Adnominal)
            || quote_next.follow.orphan_no_follows
            || quote_next.next_is_resemblance_stem())
}

fn datt_adnominal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !is_datt_adnominal_site(input) {
        return None;
    }
    let quote_next = input.quote_next;
    m.cursor = 2;
    m.tense = Tense::Past;
    if quote_next.next_is_before_head() {
        m.tense = Tense::NonPast;
        m.ending = Some(FrameEnding::NOMINALIZED);
        fired("chain.datta_before_nominalized")
    } else if quote_next.next_is_time_head() || quote_next.next_is_presumptive_head() {
        m.ending = Some(FrameEnding::ADNOMINAL_DAKE);
        fired("chain.datta_time_adnominal")
    } else {
        m.ending = Some(FrameEnding::ADNOMINAL);
        fired("chain.dake_datta_adnominal")
    }
}

fn datt_past_terminal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !input.slice.get(1).is_some_and(Token::is_ta_aux_surface) {
        return None;
    }
    m.cursor = 2;
    m.tense = Tense::Past;
    m.tag = CopulaTag::Terminal;
    fired("nominal.copula_terminal")
}

fn datt_tara(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, head, .. } = *input;
    if !slice.get(1).is_some_and(Token::is_tara_aux) {
        return None;
    }
    if head.lemma.as_ref() == "何" {
        return rejected();
    }
    Some(dattara_conditional(input, m, &slice[2..]))
}

fn is_tari_alternative(slice: &[Token]) -> bool {
    slice.get(1).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "たり"))
        && match &slice[2..] {
            [] => true,
            [to] => to.is_enumeration_to(),
            _ => false,
        }
}

fn datt_tari_alternative(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !is_tari_alternative(input.slice) {
        return None;
    }
    m.cursor = input.slice.len();
    m.ending = Some(ir::relation(Rel::Alternative));
    fired("chain.dattari_alternative")
}

const DATT_BRANCHES: [FirstBranchFn; 5] = [
    datt_nara_conditional,
    datt_adnominal,
    datt_past_terminal,
    datt_tara,
    datt_tari_alternative,
];

fn first_datt(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    first_or_reject(&DATT_BRANCHES, input, m)
}

fn first_deshi(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { slice, sentence_final, .. } = *input;
    let rule_id = if slice.get(1).is_some_and(Token::is_ta_aux_surface) {
        m.cursor = 2;
        m.polite = true;
        m.tense = Tense::Past;
        m.tag = CopulaTag::Terminal;
        "nominal.copula_terminal"
    } else if slice.get(1).is_some_and(Token::is_tara_aux) {
        if slice.len() != 2 {
            return Err(None);
        }
        m.cursor = 2;
        m.polite = true;
        m.ending = Some(ir::relation(Rel::CondDeclarative));
        "chain.dattara_conditional"
    } else if slice.len() == 2 && slice[1].is_surface(pos::CONJUNCTIVE_PARTICLE, "て") {
        m.cursor = 2;
        m.polite = true;
        m.ending = Some(if sentence_final {
            ir::relation_final(Rel::Sequence)
        } else {
            ir::relation(Rel::Sequence)
        });
        "chain.deshite_connective"
    } else {
        return Err(None);
    };
    Ok(rule_id)
}

fn is_negative_past_tail(slice: &[Token]) -> bool {
    slice.get(1).is_some_and(is_nai_sokuon) && slice.get(2).is_some_and(Token::is_ta_aux_surface)
}

fn negative_past_terminal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !is_negative_past_tail(input.slice) {
        return None;
    }
    m.cursor = 3;
    m.polarity = Polarity::Negative;
    m.tense = Tense::Past;
    m.tag = CopulaTag::Terminal;
    fired("nominal.copula_terminal")
}

fn nai_adjective_terminal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !input.slice.get(1).is_some_and(Token::is_nai_adjective) {
        return None;
    }
    m.cursor = 2;
    m.polarity = Polarity::Negative;
    m.tag = CopulaTag::Terminal;
    fired("nominal.copula_terminal")
}

fn negative_connective_of(input: &CopulaInput<'_>) -> Option<NegativeConnective> {
    copula_negative_connective(
        input.slice,
        input.is_predicate_path,
        input.quote_next,
        !input.bunsetsu.content.is_empty(),
    )
}

fn read_negative_connective(m: &mut CopulaState, connective: NegativeConnective) -> FirstBranch {
    m.cursor = connective.consumed;
    m.polarity = Polarity::Negative;
    m.polite = m.polite || connective.polite;
    m.ending = Some(connective.ending);
    fired("chain.copula_neg_conn")
}

fn has_sore_tomo_idiom(input: &CopulaInput<'_>) -> bool {
    input.head.is_lemma(pos::PRONOUN, "其れ")
        && (input.slice.iter().any(is_tomo_conjunctive)
            || input.slice.windows(2).any(|pair| {
                pair[0].is_surface(pos::CASE_PARTICLE, "と") && pair[1].is_mo_particle()
            }))
}

fn de_negative_connective(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let connective = negative_connective_of(input).filter(|_| !has_sore_tomo_idiom(input))?;
    read_negative_connective(m, connective)
}

fn de_even(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, head, .. } = *input;
    if !(slice.len() == 2 && slice[1].is_mo_particle() && !is_nominalizer_head(head)) {
        return None;
    }
    m.cursor = 2;
    m.ending = Some(ir::relation(Rel::Even));
    fired("chain.copula_even")
}

fn naranai_tail(slice: &[Token]) -> Option<(usize, bool)> {
    match slice.get(2..) {
        Some([nai])
            if nai.is_lemma(pos::AUX_VERB, "ない")
                && matches!(nai.surface.as_ref(), "ない" | "ん" | "ぬ") =>
        {
            Some((3, false))
        }
        Some([mase, n]) if is_mase(mase) && n.is_zu_n() => Some((4, true)),
        _ => None,
    }
}

fn de_naranai(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !slice.get(1).is_some_and(|naru| naru.is_lemma(pos::VERB_NON_INDEPENDENT, "成る")) {
        return None;
    }
    let (consumed, polite) = naranai_tail(slice)?;
    m.cursor = consumed;
    m.polite = polite;
    m.ending = Some(FrameEnding::CANNOT_BEAR);
    fired("chain.de_naranai")
}

fn de_aru(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !input.slice.get(1).is_some_and(is_aru_predicative) {
        return None;
    }
    Some(first_de_aru(input, m))
}

fn is_gozaimasu_stem(slice: &[Token], masu_surface: &str) -> bool {
    slice[1].is_lemma(pos::VERB_NON_INDEPENDENT, "御座る")
        && slice[2].is_masu()
        && slice[2].surface.as_ref() == masu_surface
}

fn de_gozaimasu(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(slice.len() >= 3 && is_gozaimasu_stem(slice, "ます")) {
        return None;
    }
    m.cursor = 3;
    m.polite = true;
    fired("chain.de_gozaimasu")
}

fn de_gozaimashita(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(slice.len() >= 4 && is_gozaimasu_stem(slice, "まし") && slice[3].is_ta_aux_surface()) {
        return None;
    }
    m.cursor = 4;
    m.polite = true;
    m.tense = Tense::Past;
    fired("chain.de_gozaimasu")
}

fn de_iru(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { tokens, end, slice, head_nominalizer, .. } = *input;
    let iru_follows = tokens
        .get(end)
        .is_some_and(|next| next.is_lemma(pos::VERB_NON_INDEPENDENT, "居る"));
    if !(slice.len() == 1 && !head_nominalizer && iru_follows) {
        return None;
    }
    m.cursor = 1;
    m.ending = Some(FrameEnding::ADVERBIAL.with_manner());
    fired("chain.copula_de_iru")
}

fn de_noun_manner(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !takes_de_noun_manner(input) {
        return None;
    }
    m.cursor = 1;
    m.ending = Some(FrameEnding::ADVERBIAL);
    fired("chain.copula_de_noun_manner")
}

fn takes_de_manner_connective(input: &CopulaInput<'_>) -> bool {
    let CopulaInput { tokens, end, slice, head, head_nominalizer, .. } = *input;
    slice.len() == 1
        && !head_nominalizer
        && is_de_manner_head(head)
        && de_manner_predicate(tokens, end)
            .is_some_and(|site| takes_de_manner_route(head, site.reading))
}

fn de_manner_connective(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !takes_de_manner_connective(input) {
        return None;
    }
    Some(first_de_connective(input, m))
}

fn takes_de_aux_verb(input: &CopulaInput<'_>) -> bool {
    let CopulaInput { tokens, end, slice, head, .. } = *input;
    slice.len() == 1
        && tokens.get(end).is_some_and(|next| {
            let depends_on_adjective =
                next.is(pos::ADJECTIVE_NON_INDEPENDENT) && !head.is(pos::SUFFIX_ADJECTIVAL_NOUN);
            (next.is(pos::VERB_NON_INDEPENDENT) || depends_on_adjective)
                && !semantic_class::has_sym(next.lemma.untagged_sym(), SemClass::ExistencePoliteWord)
        })
        && !is_kagen_at(tokens, end + 1)
}

fn de_aux_verb(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !takes_de_aux_verb(input) {
        return None;
    }
    Some(first_de_aux_verb(input, m))
}

fn de_request_quote(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, head, .. } = *input;
    let [de, tte] = slice else {
        return None;
    };
    if !(de.is_de_copula()
        && tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
        && head.is(pos::ADJECTIVAL_NOUN_LIKE))
    {
        return None;
    }
    m.cursor = 2;
    m.ending = Some(ir::quotative(QuoteMood::Imperative));
    fired("chain.de_request_quote")
}

fn de_connective(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !(input.slice.len() == 1 && !input.head_nominalizer) {
        return None;
    }
    Some(first_de_connective(input, m))
}

fn de_topic_retry(input: &CopulaInput<'_>, _m: &mut CopulaState) -> FirstBranch {
    if !input.slice.get(1).is_some_and(|token| token.is_lemma(pos::BINDING_PARTICLE, "は")) {
        return None;
    }
    Some(Err(retry_after_first_morpheme(input)))
}

fn apologizes(input: &CopulaInput<'_>) -> bool {
    let next = |offset: usize| input.tokens.get(input.end + offset);
    let polite = next(0).is_some_and(|verb| verb.is_lemma(pos::VERB, "済む"))
        && next(1).is_some_and(|masu| masu.is_lemma(pos::AUX_VERB, "ます"))
        && next(2).is_some_and(|nu| nu.is_lemma(pos::AUX_VERB, "ず"));
    polite
        || next(0).is_some_and(|adjective| {
            semantic_class::has_sym(adjective.lemma.sym(), SemClass::ApologyPredicateLemma)
        })
}

fn de_before_apology(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let emphasizes =
        semantic_class::has_sym(input.head.lemma.sym(), SemClass::ApologyEmphasisHead);
    if emphasizes
        || !(input.slice.len() == 1 && input.slice[0].is_de_copula() && apologizes(input))
    {
        return None;
    }
    m.cursor = 1;
    m.ending = Some(ir::relation(Rel::Sequence));
    fired("chain.copula_de_apology")
}

const DE_BRANCHES: [FirstBranchFn; 16] = [
    de_before_apology,
    de_negative_connective,
    de_even,
    de_naranai,
    de_aru,
    de_gozaimasu,
    de_gozaimashita,
    negative_past_terminal,
    nai_adjective_terminal,
    de_iru,
    de_noun_manner,
    de_manner_connective,
    de_aux_verb,
    de_request_quote,
    de_connective,
    de_topic_retry,
];

fn first_de(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    first_or_reject(&DE_BRANCHES, input, m)
}

fn ja_negative_connective(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    read_negative_connective(m, negative_connective_of(input)?)
}

fn ja_polite_negative(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let tail = polite_negative_tail(input.slice)?;
    let is_past = matches!(
        tail,
        [deshi, ta, ..] if is_deshi_renyou(deshi) && ta.is_ta_aux_surface()
    );
    m.cursor = POLITE_NEGATIVE_STEM_LEN + if is_past { 2 } else { 0 };
    m.polarity = Polarity::Negative;
    m.polite = true;
    if is_past {
        m.tense = Tense::Past;
    }
    m.tag = CopulaTag::Terminal;
    fired("nominal.copula_terminal")
}

fn ja_de_wa_aru(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { is_predicate_path, slice, head, .. } = *input;
    if is_predicate_path
        || head.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
        || !slice[0].is_lemma(pos::BINDING_PARTICLE, "は")
    {
        return None;
    }
    let (consumed, shape_polite, shape_tense) = de_wa_aru_shape(&slice[1..])?;
    m.cursor = 1 + consumed;
    m.polite = shape_polite;
    m.tense = shape_tense;
    if head.is(pos::ADJECTIVAL_NOUN_LIKE) || head.is(pos::ADVERB) {
        m.tag = CopulaTag::DeWaAruShaped;
        fired(RULE_DE_WA_ARU_SHAPED)
    } else {
        m.tag = CopulaTag::DeWaAru;
        fired(RULE_DE_WA_ARU)
    }
}

const JA_BRANCHES: [FirstBranchFn; 5] = [
    ja_negative_connective,
    negative_past_terminal,
    nai_adjective_terminal,
    ja_polite_negative,
    ja_de_wa_aru,
];

fn first_ja(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    first_or_reject(&JA_BRANCHES, input, m)
}

fn first_dano_member(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let Some(suffix) = dano_enumeration_suffix(input, 0) else {
        return Err(None);
    };
    m.cursor = input.slice.len();
    m.ending = Some(FrameEnding::dano(suffix));
    Ok("nominal.copula_dano_member")
}

fn first_na_no_de_ni(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { slice, sentence_final, .. } = *input;
    m.cursor = 3;
    m.ending = Some(if slice[2].surface.as_ref() == "で" {
        ir::relation(Rel::Sequence)
    } else if sentence_final {
        ir::relation_final(Rel::Background)
    } else {
        ir::relation(Rel::Background)
    });
    Ok("chain.na_no_connective")
}

fn first_na_no_ni_particle(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { slice, sentence_final, .. } = *input;
    m.cursor = slice.len();
    m.ending = Some(if sentence_final {
        ir::relation_final(Rel::Background)
    } else {
        ir::relation(Rel::Background)
    });
    Ok("chain.na_no_connective")
}

fn first_na_no_clause(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { slice, quote_next, .. } = *input;
    m.cursor = 3;
    let particle = match na_no_clause_particle(slice[2].surface.as_ref()) {
        ir::Particle::Subject if quote_next.next_is_factive_verb() => ir::Particle::Object,
        particle => particle,
    };
    m.ending = Some(ir::noun_clause(particle));
    Ok("chain.na_no_clause")
}

struct NaNoClauseParticle {
    surface: &'static str,
    particle: ir::Particle,
}

static NA_NO_CLAUSE_PARTICLES: DataTable<Vec<NaNoClauseParticle>> =
    DataTable::new(load_na_no_clause_particles);

fn load_na_no_clause_particles() -> Result<Vec<NaNoClauseParticle>, String> {
    let rows = data_table::load_rows(&NA_NO_CLAUSE_PARTICLE)?
        .iter()
        .map(na_no_clause_particle_of)
        .collect::<Result<Vec<_>, _>>()?;
    if rows.iter().any(|row| row.surface == DEFAULT_SURFACE) {
        Ok(rows)
    } else {
        Err(format!("{}: there must be a default row (*)", NA_NO_CLAUSE_PARTICLE.file))
    }
}

fn na_no_clause_particle_of(row: &Row<'static>) -> Result<NaNoClauseParticle, String> {
    let particle = particle_named(row.cell(1))
        .ok_or_else(|| row.cell_error(1, "particle name is an ir::Particle variant name"))?;
    Ok(NaNoClauseParticle { surface: row.cell(0), particle })
}

fn particle_named(name: &str) -> Option<ir::Particle> {
    Some(match name {
        "Topic" => ir::Particle::Topic,
        "Also" => ir::Particle::Also,
        "Subject" => ir::Particle::Subject,
        "Object" => ir::Particle::Object,
        "Genitive" => ir::Particle::Genitive,
        "Dative" => ir::Particle::Dative,
        "Locative" => ir::Particle::Locative,
        "Means" => ir::Particle::Means,
        "With" => ir::Particle::With,
        "Only" => ir::Particle::Only,
        "Bakke" => ir::Particle::Bakke,
        "Until" => ir::Particle::Until,
        "EvenRado" => ir::Particle::EvenRado,
        "EvenJocha" => ir::Particle::EvenJocha,
        "Koso" => ir::Particle::Koso,
        _ => return None,
    })
}

fn na_no_clause_particle(surface: &str) -> ir::Particle {
    let rows = NA_NO_CLAUSE_PARTICLES.get();
    rows.iter()
        .find(|row| row.surface == surface)
        .or_else(|| rows.iter().find(|row| row.surface == DEFAULT_SURFACE))
        .expect("the default row is checked at load")
        .particle
}

pub fn check_na_no_clause_particles() -> Result<(), String> {
    NA_NO_CLAUSE_PARTICLES.check()
}

fn explanation_rest<'a>(input: &CopulaInput<'a>) -> &'a [Token] {
    &input.slice[2..]
}

fn na_explanation_ending(input: &CopulaInput<'_>, tail_ending: FrameEnding) -> FrameEnding {
    let CopulaInput { quote_next, slice, head, .. } = *input;
    let rest = explanation_rest(input);
    let tail_ending = match tail_ending {
        e if slice[1].kana.as_ref() == "なんか"
            && ir::is_not_that_tail(e, false, ir::NotThatEnd::bare(false)) =>
        {
            ir::with_not_that_tail(e, ir::NotThatEnd::DENY)
        }
        e if e == ir::NOUN_CLAUSE_DE_ATTA && slice[1].surface.as_ref() == "ん" => {
            ir::NOUN_CLAUSE_DE_ATTA_CASUAL
        }
        other => other,
    };
    let tail_ending = haeche_zo_explanation(tail_ending, &slice[1], rest);
    let site = ExplanationSite { next: quote_next.site, modal_stem: false };
    let tail_ending = polite_yo_explanation(tail_ending, rest, site);
    mark_bare_noun_if_formal(tail_ending, head)
}

fn na_explanation_tail(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let (tail_ending, tail_polite, tail_negate) =
        explanation_tail_ending(explanation_rest(input), &input.quote_next, &input.quote_next.quote)?;
    m.cursor = input.slice.len();
    m.polite = tail_polite;
    if tail_negate {
        m.polarity = Polarity::Negative;
    }
    m.ending = Some(na_explanation_ending(input, tail_ending));
    fired("chain.na_explanation")
}

fn na_no_ka_clause(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { tokens, start, quote_next, slice, head, .. } = *input;
    let ending = copula_no_ka_clause(
        explanation_rest(input),
        quote_next,
        head,
        start == 0 || tokens[start - 1].is(pos::SUPPLEMENTARY_SYMBOL),
        slice[1].kana.as_ref() == "なんか",
        nan_exclaim_in_clause(&tokens[..start]),
    )?;
    m.cursor = slice.len();
    m.ending = Some(ending);
    fired("chain.copula_no_ka_clause")
}

fn na_final_particle_mood(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, head, .. } = *input;
    let rest = explanation_rest(input);
    let (mood, consumed) = final_particle_mood(
        mood_token_before(slice, 2),
        rest,
        MoodSite::Copula { bare: false, interrogative_head: is_interrogative_pronoun_head(head) },
    )?;
    if consumed != rest.len() {
        return None;
    }
    m.cursor = slice.len();
    m.ending = Some(mood);
    fired("chain.na_explanation")
}

fn asks_itself(input: &CopulaInput<'_>) -> bool {
    let CopulaInput { quote_next, head, sentence_final, .. } = *input;
    (quote_next.darou_site().wondering
        || quote_next.sentence.degree_scope_before
        || is_interrogative_pronoun_head(head)
        || head.lemma.as_ref() == "どう")
        && (sentence_final || quote_next.is_comma() || quote_next.is_closing_bracket_only())
}

fn na_self_question(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !asks_itself(input) || !matches!(explanation_rest(input), [only] if only.surface.as_ref() == "でしょう") {
        return None;
    }
    na_volitional_darou(input, m)
}

fn na_volitional_darou(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, .. } = *input;
    let [only] = explanation_rest(input) else {
        return None;
    };
    if !(only.is_da_or_desu_aux() && only.form.is(JaForm::Volitional)) {
        return None;
    }
    m.cursor = slice.len();
    m.polite = only.has_desu_lemma();
    let asking = asks_itself(input);
    m.ending = Some(if asking { FrameEnding::WONDER } else { FrameEnding::CONFIRM });
    fired("chain.na_explanation")
}

fn na_ka_mo(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let [a, b] = explanation_rest(input) else {
        return None;
    };
    if !(a.is_lemma(pos::ADVERBIAL_PARTICLE, "か") && b.is_mo_particle()) {
        return None;
    }
    if semantic_class::has_sym(input.head.surface.sym(), SemClass::SooKooAaAdverb) {
        return rejected();
    }
    m.cursor = input.slice.len();
    m.ending = Some(FrameEnding::WONDER);
    fired("chain.na_explanation")
}

fn na_embedded_question(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let particle = copula_embedded_question_particle(explanation_rest(input), &input.quote_next)?;
    m.cursor = input.slice.len();
    m.ending = Some(ir::embedded_question(false, particle));
    fired("chain.copula_embedded_question")
}

fn na_no_ka_tail(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { quote_next, slice, sentence_final, .. } = *input;
    let tail_ending = copula_no_ka_tail(explanation_rest(input), false, quote_next, sentence_final)?;
    m.cursor = slice.len();
    m.ending = Some(tail_ending);
    fired("chain.copula_no_ka_tail")
}

fn na_wonder_that(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let [ka, i] = explanation_rest(input) else {
        return None;
    };
    if !(input.sentence_final
        && ka.is_lemma(pos::FINAL_PARTICLE, "か")
        && i.is_surface(pos::FINAL_PARTICLE, "い"))
    {
        return None;
    }
    m.cursor = input.slice.len();
    m.ending = Some(FrameEnding::WONDER_THAT);
    fired("chain.copula_wonder_that")
}

fn na_wonder_is(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let [ka, x] = explanation_rest(input) else {
        return None;
    };
    let questioning = input.sentence_final || input.quote_next.is_question_punct();
    if !(questioning
        && ka.is_lemma(pos::FINAL_PARTICLE, "か")
        && x.is(pos::FINAL_PARTICLE)
        && semantic_class::has_sym(x.surface.sym(), SemClass::CopulaNoEFinalSurface))
    {
        return None;
    }
    m.cursor = input.slice.len();
    m.ending = Some(FrameEnding::WONDER_IS);
    fired("chain.copula_wonder_is")
}

fn na_wonder_geol(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, head, sentence_final, .. } = *input;
    let [darou, tail] = explanation_rest(input) else {
        return None;
    };
    let tail_asks = tail.is_lemma(pos::FINAL_PARTICLE, "か")
        || (tail.is_lemma(pos::FINAL_PARTICLE, "ね")
            && (head.lemma.as_ref() == "どう" || is_interrogative_pronoun_head(head)));
    if !(sentence_final
        && darou.is(pos::AUX_VERB)
        && darou.form.is(JaForm::Volitional)
        && darou.has_da_or_desu_lemma()
        && tail_asks)
    {
        return None;
    }
    m.cursor = slice.len();
    m.polite = darou.has_desu_lemma();
    m.ending = Some(FrameEnding::WONDER_GEOL);
    fired("chain.copula_wonder_geol")
}

fn na_darou_tail(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { quote_next, slice, head, sentence_final, .. } = *input;
    let (tail_ending, tail_polite) =
        explanation_darou_tail(explanation_rest(input), false, sentence_final, quote_next, head)?;
    m.cursor = slice.len();
    m.polite = tail_polite;
    m.ending = Some(tail_ending);
    fired("chain.na_darou_tail")
}

const NA_EXPLANATION_BRANCHES: [FirstBranchFn; 12] = [
    na_self_question,
    na_explanation_tail,
    na_no_ka_clause,
    na_final_particle_mood,
    na_volitional_darou,
    na_ka_mo,
    na_embedded_question,
    na_no_ka_tail,
    na_wonder_that,
    na_wonder_is,
    na_wonder_geol,
    na_darou_tail,
];

fn first_na_explanation(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    first_or_reject(&NA_EXPLANATION_BRANCHES, input, m)
}

fn first_na_adnominal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { quote_next, slice, .. } = *input;
    m.cursor = 1;
    if let [_, until, ni] = slice
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && ni.is_surface(pos::CASE_PARTICLE, "に")
    {
        m.cursor = 3;
        m.ending = Some(ir::ONLY_AS_MUCH);
        return Ok("chain.na_made_ni");
    }
    let rule_id = if slice.len() == 1
        && (quote_next.next_wake_nai_idiom() || quote_next.next_is_hazu() || quote_next.next_is_time_head()
            || quote_next.next_is_presumptive_head())
    {
        m.ending = Some(FrameEnding::ADNOMINAL_PROSPECTIVE);
        "chain.na_adnominal_prospective_wake"
    } else {
        m.ending = Some(FrameEnding::ADNOMINAL);
        "chain.na_adnominal"
    };
    Ok(rule_id)
}

fn first_ni(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { slice, .. } = *input;
    let rule_id = if slice.len() == 2 && slice[1].is_lemma(pos::BINDING_PARTICLE, "は") {
        m.cursor = 2;
        m.ending = Some(FrameEnding::ADVERBIAL_TOPIC.with_manner());
        "chain.ni_adverbial_topic"
    } else if slice.len() == 2 && slice[1].is_surface(pos::BINDING_PARTICLE, "も") {
        m.cursor = 2;
        m.ending = Some(FrameEnding::ADVERBIAL_ALSO.with_manner());
        "chain.ni_adverbial_also"
    } else if let [_, focus] = slice
        && let Some(ending) = adverbial_particle_ending(focus)
    {
        m.cursor = 2;
        m.ending = Some(ending.with_manner());
        "chain.ni_adverbial_focus"
    } else {
        m.cursor = 1;
        m.ending = Some(FrameEnding::ADVERBIAL.with_manner());
        m.tag = CopulaTag::NiAdverbial;
        "chain.ni_adverbial"
    };
    Ok(rule_id)
}

fn first_nara(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { slice, head, .. } = *input;
    let nara_ba = slice.len() == 2 && slice[1].is_surface(pos::CONJUNCTIVE_PARTICLE, "ば");
    if (slice.len() != 1 && !nara_ba) || head.lemma.as_ref() == "何" {
        return Err(None);
    }
    m.cursor = slice.len();
    m.ending = Some(ir::relation(Rel::CondDeclarative));
    Ok("chain.copula_conditional")
}

fn first_darou(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    let CopulaInput { quote_next, slice, head, sentence_final, .. } = *input;
    let first = &slice[0];
    let polite_flag = first.has_desu_lemma();
    let Some(found) =
        nominal_darou_tail(DarouPlace::Head, first, &slice[1..], polite_flag, sentence_final, quote_next, head)
    else {
        return Err(None);
    };
    let particle_left_out = input.tokens.get(input.end).is_some_and(|t| t.is(pos::PARTICLE));
    m.cursor = 1 + found.consumed;
    m.polite = found.polite;
    let asks_opinion = head.lemma.as_ref() == "どう" && slice.len() == 1 && found.ending == FrameEnding::CONFIRM;
    let asks_how = found.consumed == 0 && head.is_lemma(pos::ADJECTIVAL_NOUN_GENERAL, "如何");
    m.ending = Some(if asks_opinion || asks_how {
        FrameEnding::WONDER
    } else if particle_left_out && found.ending == FrameEnding::GUESS_WILL_FINAL {
        FrameEnding::CONFIRM
    } else {
        found.ending
    });
    Ok("chain.darou_confirm")
}

fn late_na_no_question(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    if !(slice[0].is_plain_adnominal_da()
        && slice.len() == 2
        && slice[1].is_surface(pos::FINAL_PARTICLE, "の"))
    {
        return None;
    }
    m.cursor = 2;
    m.ending = Some(FrameEnding::QUESTION);
    fired("chain.na_no_question")
}

fn late_na_adnominal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if !input.slice[0].is_plain_adnominal_da() {
        return None;
    }
    Some(first_na_adnominal(input, m))
}

fn late_bare_copula_retry(input: &CopulaInput<'_>, _m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    let first = &slice[0];
    if !(first.is_da_aux()
        && first.form == CForm::CONTINUATIVE_NI
        && slice.get(1).is_some_and(|da| da.is(pos::AUX_VERB) && da.has_bare_copula_spelling()))
    {
        return None;
    }
    Some(Err(retry_after_first_morpheme(input)))
}

fn late_naru_adnominal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    let first = &slice[0];
    if !(first.is_lemma(pos::AUX_VERB, "なり-断定")
        && first.surface.as_ref() == "なる"
        && slice.len() == 1)
    {
        return None;
    }
    m.cursor = 1;
    m.ending = Some(FrameEnding::ADNOMINAL);
    fired("chain.na_adnominal")
}

fn late_nari_terminal(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let [nari] = input.slice else { return None };
    if !(nari.is_lemma(pos::AUX_VERB, "なり-断定") && nari.surface.as_ref() == "なり") {
        return None;
    }
    m.cursor = 1;
    if input.quote_next.head_is_nominal && input.head.is(pos::ADJECTIVAL_NOUN_LIKE) {
        m.ending = Some(FrameEnding::ADNOMINAL);
        return fired("chain.na_adnominal");
    }
    m.tag = CopulaTag::Terminal;
    fired("nominal.copula_terminal")
}

fn late_ni(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let first = &input.slice[0];
    if !(first.is_da_aux() && first.form == CForm::CONTINUATIVE_NI) {
        return None;
    }
    Some(first_ni(input, m))
}

fn late_nara(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let first = &input.slice[0];
    if input.is_function_word_content
        || !(first.is_da_aux() && first.form.is_plain(JaForm::Conditional))
    {
        return None;
    }
    Some(first_nara(input, m))
}

fn late_darou(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let first = &input.slice[0];
    if !(first.is(pos::AUX_VERB) && first.form.is(JaForm::Volitional)) {
        return None;
    }
    Some(first_darou(input, m))
}

fn is_after_dake_bakari(input: &CopulaInput<'_>) -> bool {
    let before = input.start.checked_sub(1).map(|index| &input.tokens[index]);
    before.is_some_and(|token| {
        token.is(pos::ADVERBIAL_PARTICLE)
            && semantic_class::has_sym(token.lemma.sym(), SemClass::DakeBakariLemma)
    })
}

fn late_only_final_na(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    let first = &slice[0];
    if !(first.is_lemma(pos::FINAL_PARTICLE, "な")
        && slice.len() == 1
        && !first.has_wave_dash()
        && is_after_dake_bakari(input))
    {
        return None;
    }
    m.cursor = 1;
    m.ending = Some(FrameEnding::ASSERTIVE);
    fired("chain.only_final_na")
}

fn late_bare_final(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let CopulaInput { slice, sentence_final, .. } = *input;
    let adverbial_ka_run = sentence_final && adverbial_ka_run_len(slice) == Some(slice.len());
    if !(slice[0].is(pos::FINAL_PARTICLE) || adverbial_ka_run) {
        return None;
    }
    m.bare_copula = true;
    fired("chain.bare_final")
}

fn late_nagara_mo(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if input.is_function_word_content {
        return None;
    }
    let [nagara, mo] = input.slice else {
        return None;
    };
    if !(nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") && mo.is_mo_particle()) {
        return None;
    }
    m.cursor = 2;
    m.ending = Some(ir::relation_focus(Rel::While, Particle::Also));
    fired("chain.nominal_while_also")
}

fn late_nagara(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    if input.is_function_word_content {
        return None;
    }
    let [nagara] = input.slice else {
        return None;
    };
    if !nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") {
        return None;
    }
    m.cursor = 1;
    m.ending = Some(ir::relation(Rel::While));
    fired("chain.nominal_while")
}

fn late_implicit_tte(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstBranch {
    let slice = input.slice;
    let tte_function = is_bare_tte_function(slice)
        || matches!(slice, [tte, ba] if is_tte_or_tsuu(tte) && is_ba_conjunctive(ba));
    if !(input.is_predicate_path && tte_function) {
        return None;
    }
    m.implicit_da_tte = true;
    fired("nominal.copula_implicit_tte")
}

const LATE_BRANCHES: [FirstBranchFn; 13] = [
    late_na_no_question,
    late_na_adnominal,
    late_bare_copula_retry,
    late_naru_adnominal,
    late_nari_terminal,
    late_ni,
    late_nara,
    late_darou,
    late_only_final_na,
    late_bare_final,
    late_nagara_mo,
    late_nagara,
    late_implicit_tte,
];

fn first_late(input: &CopulaInput<'_>, m: &mut CopulaState) -> FirstResult {
    first_or_reject(&LATE_BRANCHES, input, m)
}
