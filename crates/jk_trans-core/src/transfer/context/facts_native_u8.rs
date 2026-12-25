use super::ahead;
use super::facts::{
    ContextEnumNative, EnumFact, FactData, OptFact, encode_adjacent_main_clause_after,
    encode_comma_desu_close, encode_main_clause_after, encode_no_ka_next_shape,
    encode_thought_follow_class,
};
use super::symbol_mask::SymbolMask;
use super::*;
use crate::verb_transitivity::is_intransitive_verb;

const NO_KA_CUE_MAX_CHARS: usize = 16;
const NO_KA_INVERTED_MAX_SEGMENTS: usize = 3;
const NO_KA_INVERTED_MAX_CHARS: usize = 12;

pub(super) fn enum_native_u8(native: ContextEnumNative, env: &FactData, at: usize) -> u8 {
    match native {
        ContextEnumNative::NoKaNextShape => encode_no_ka_next_shape(no_ka_next_at(env, at)),
        ContextEnumNative::MainClauseAfter => encode_main_clause_after(ahead::main_clause_from(env, at)),
        ContextEnumNative::AdjacentMainClauseAfter => {
            encode_adjacent_main_clause_after(ahead::adjacent_main_clause_from(env, at))
        }
        ContextEnumNative::ThoughtFollowClass => {
            encode_thought_follow_class(thought_follow(env.tokens, &env.segments[at]))
        }
        ContextEnumNative::CommaDesuClose => encode_comma_desu_close(
            comma_desu_follows(env.tokens, env.segments, at).map(grammar::PoliteCloseCode::of),
        ),
        _ => unreachable!("enum native outside the u8 set"),
    }
}

pub fn te_morau_skips_adjective_adverbial(env: &FactData, at: usize) -> bool {
    ahead::is_adjective_adverbial_predicate(env.tokens, &env.segments[at])
}

pub fn te_morau_predicate_ok(env: &FactData, at: usize) -> bool {
    ahead::te_morau_predicate_target(env, at).is_some()
}

pub fn te_hoshii_recipient_verb(env: &FactData, at: usize) -> bool {
    let segment = &env.segments[at];
    ahead::dative_target_verb(env.tokens, segment, false)
        || ahead::ni_recipient_verb(env.tokens, segment)
}

pub fn te_morau_causative_function(env: &FactData, at: usize) -> bool {
    ahead::te_morau_predicate_target(env, at).is_some_and(|target| target.causative)
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum MorauReading {
    Received,
    Learned,
    Aided,
    Asked,
    Carried,
    Unable,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum MorauAdjunct {
    Purpose,
    Carried,
    Described,
}

pub fn morau_carries_on(after: &[Token]) -> bool {
    matches!(after, [te, motion, ..] if te.is_te_de()
        && motion.is(pos::VERB_NON_INDEPENDENT)
        && semantic_class::has_exact_lemma(motion, SemClass::TeComeGoVerbLemma))
}

fn morau_adjunct(morau: &Token, after: &[Token]) -> Option<MorauAdjunct> {
    let first = after.first()?;
    let linked = morau.form.is(JaForm::Continuative);
    if linked && first.is(pos::CASE_PARTICLE) && first.surface.as_ref() == "に" {
        return Some(MorauAdjunct::Purpose);
    }
    if morau_carries_on(after) {
        return Some(MorauAdjunct::Carried);
    }
    let repeats = first.is_te_de()
        && after.get(1).is_some_and(|next| {
            matches!(next.surface.as_ref(), "から" | "ばかり" | "ばっかり" | "ばっか")
        });
    let accompanies = linked && first.surface.as_ref() == "ながら";
    let aimed = !linked && first.lemma.as_ref() == "為";
    (repeats || accompanies || aimed || grammar::predicate_chain::morau_ongoing(after))
        .then_some(MorauAdjunct::Described)
}

fn potential_denied(after: &[Token]) -> bool {
    let asks = after.iter().any(|token| token.is_surface(pos::FINAL_PARTICLE, "か"));
    let mut rest = after.iter().skip_while(|token| token.is_te_de());
    rest.find(|token| !matches!(token.lemma.as_ref(), "居る" | "てる") && (asks || !token.is_masu()))
        .is_some_and(|token| matches!(token.lemma.as_ref(), "ない" | "無い" | "ず" | "ぬ"))
}

pub fn morau_reading(
    verb: &Token,
    noun_verb: bool,
    morau: &Token,
    after: &[Token],
) -> Option<MorauReading> {
    if !morau.is_lemma(pos::VERB_NON_INDEPENDENT, "貰う") || morau.form.is(JaForm::Volitional) {
        return None;
    }
    let tabled = semantic_class::has_sym(verb.lemma.sym(), SemClass::MorauReceive);
    if !morau.conjugation_type.is(ctype::GODAN) {
        return (tabled && potential_denied(after)).then_some(MorauReading::Unable);
    }
    if tabled {
        return Some(MorauReading::Received);
    }
    let adjunct = morau_adjunct(morau, after)?;
    if semantic_class::has_sym(verb.lemma.sym(), SemClass::MorauLearn) {
        Some(MorauReading::Learned)
    } else if semantic_class::has_sym(verb.lemma.sym(), SemClass::MorauAided) {
        Some(MorauReading::Aided)
    } else if adjunct == MorauAdjunct::Carried {
        let receivable = !is_intransitive_verb(verb.lemma_base_untagged());
        receivable.then_some(MorauReading::Carried)
    } else if adjunct != MorauAdjunct::Purpose {
        None
    } else if noun_verb {
        Some(MorauReading::Received)
    } else {
        Some(MorauReading::Asked)
    }
}

pub fn is_noun_verb(content: &[Token]) -> bool {
    content.len() > 1
        && content.last().is_some_and(|verb| verb.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"))
}

pub fn te_morau_receive_verb(env: &FactData, at: usize) -> bool {
    let predicate = &env.segments[at];
    let function = predicate.function(env.tokens);
    let Some(morau) = function
        .windows(2)
        .find(|pair| pair[0].is_te_de() && pair[1].is_lemma(pos::VERB_NON_INDEPENDENT, "貰う"))
        .map(|pair| &pair[1])
    else {
        return false;
    };
    let after = env
        .tokens
        .iter()
        .position(|token| std::ptr::eq(token, morau))
        .map_or(&[][..], |at| &env.tokens[at + 1..]);
    let content = predicate.content(env.tokens);
    let desire = function.iter().any(|token| token.is_lemma(pos::AUX_VERB, "たい"));
    let suggests = function.iter().any(|token| token.form.is(JaForm::Volitional));
    !desire
        && (!suggests || morau_carries_on(after))
        && content.last().is_some_and(|verb| {
            morau_reading(verb, is_noun_verb(content), morau, after).is_some()
        })
}

impl grammar::NextContext<'_> {
    pub fn main_clause(&self) -> grammar::MainClause {
        self.lazy.get_enum(EnumFact::MAIN_CLAUSE)
    }

    pub fn adjacent_main_clause(&self) -> grammar::AdjacentMainClause {
        self.lazy.get_enum(EnumFact::ADJACENT_MAIN_CLAUSE)
    }

    pub fn no_ka_next(&self) -> grammar::NoKaNext {
        self.lazy.get_enum(EnumFact::NO_KA_NEXT)
    }

    pub fn thought_follow(&self) -> Option<grammar::ThoughtFollow> {
        self.lazy.get_optional(OptFact::THOUGHT_FOLLOW)
    }

    pub fn comma_desu_follows(&self) -> Option<grammar::PoliteClose> {
        self.lazy
            .get_optional(OptFact::COMMA_DESU_FOLLOWS)
            .map(grammar::PoliteCloseCode::close)
    }
}

fn no_ka_next_at(env: &FactData, at: usize) -> grammar::NoKaNext {
    if env.segments[at].kind == BunsetsuKind::Symbol {
        no_ka_next_shape(env.tokens, env.segments, at, env.symbols)
    } else {
        grammar::NoKaNext::Other
    }
}

fn thought_follow(tokens: &[Token], next: &Bunsetsu) -> Option<grammar::ThoughtFollow> {
    (next.kind == BunsetsuKind::Predicate
        && matches!(
            next.content(tokens),
            [only] if only.is(pos::VERB) && only.lemma.as_ref() == "思う"
        ))
    .then(|| grammar::classify_thought_follow(next.function(tokens)))
}

fn no_ka_next_shape(
    tokens: &[Token],
    segments: &[Bunsetsu],
    next_index: usize,
    symbols: &[SymbolMask],
) -> grammar::NoKaNext {
    use grammar::NoKaNext;
    let shape = no_ka_next_plain(tokens, segments, next_index, symbols);
    if !matches!(shape, NoKaNext::Continues | NoKaNext::Inverted | NoKaNext::Interjection) {
        return shape;
    }
    let run_len = segments[next_index..]
        .iter()
        .take_while(|segment| segment.kind == BunsetsuKind::Symbol)
        .count();
    let run = &symbols[next_index..next_index + run_len];
    let dots_only = run.iter().all(|mask| mask.contains(SymbolMask::ONLY_DOTS));
    if !dots_only {
        return shape;
    }
    if shape == NoKaNext::Continues && no_ka_embedded_cue(tokens, segments, next_index, run_len) {
        NoKaNext::DotsEmbedded
    } else {
        NoKaNext::DotsPlain
    }
}

fn no_ka_embedded_cue(tokens: &[Token], segments: &[Bunsetsu], next_index: usize, run_len: usize) -> bool {
    let boundary = |token: &Token| {
        token.is(pos::SUPPLEMENTARY_SYMBOL)
            && token.surface.chars().any(|c| TERMINAL_MARK_CHARS.contains(c))
    };
    let ka_pair = |slice: &[Token], index: usize| {
        slice[index].surface.as_ref() == "か" && index > 0 && slice[index - 1].surface.as_ref() == "の"
    };
    let before = &tokens[..segments[next_index].span.start];
    for index in (0..before.len().saturating_sub(3)).rev() {
        if boundary(&before[index]) {
            break;
        }
        if ka_pair(before, index) {
            return true;
        }
    }
    let Some(first) = segments.get(next_index + run_len) else {
        return false;
    };
    if semantic_class::has_sym(
        tokens[first.span.start].surface.sym(),
        SemClass::Ctxu8AlternativeSurface,
    ) {
        return true;
    }
    let after = &tokens[first.span.start..];
    let mut length = 0usize;
    let mut scanning = true;
    for (index, token) in after.iter().enumerate() {
        if boundary(token) {
            break;
        }
        if ka_pair(after, index) {
            return true;
        }
        if length > 0 && token.is(pos::SUPPLEMENTARY_SYMBOL) {
            scanning = false;
        }
        if !scanning {
            continue;
        }
        length += token.surface.chars().count();
        let ki_ni = token.surface.as_ref() == "気"
            && after.get(index + 1).is_some_and(|next| next.surface.as_ref() == "に");
        let uncertain =
            ki_ni || semantic_class::has_exact_lemma(token, SemClass::Ctxu8UncertainLemma);
        if uncertain {
            return true;
        }
        if length > NO_KA_CUE_MAX_CHARS {
            scanning = false;
        }
    }
    false
}

fn no_ka_next_plain(
    tokens: &[Token],
    segments: &[Bunsetsu],
    next_index: usize,
    symbols: &[SymbolMask],
) -> grammar::NoKaNext {
    use grammar::NoKaNext;
    let chars_of = |segment: &Bunsetsu| {
        tokens[segment.span.start..segment.span.end].iter().flat_map(|view| view.surface.chars())
    };
    let run_len = segments[next_index..]
        .iter()
        .take_while(|segment| segment.kind == BunsetsuKind::Symbol)
        .count();
    if run_len == 0 {
        return NoKaNext::Other;
    }
    let run = &segments[next_index..next_index + run_len];
    let run_masks = &symbols[next_index..next_index + run_len];
    if run_masks.iter().any(|mask| mask.intersects(SymbolMask::HAS_QUESTION)) {
        return NoKaNext::Other;
    }
    let closes = run.iter().zip(run_masks).any(|(segment, mask)| {
        is_literal_newline_span(tokens, &segment.span) || mask.intersects(SymbolMask::HAS_CLOSER)
    });
    let rest = &segments[next_index + run_len..];
    let Some(first) = rest.first() else {
        return NoKaNext::End;
    };
    if closes {
        return NoKaNext::End;
    }
    let first_token = &tokens[first.span.start];
    if first_token.surface.as_ref() == "って" || first_token.is_surface(pos::CASE_PARTICLE, "と") {
        return NoKaNext::Other;
    }
    if semantic_class::has_sym(first_token.surface.sym(), SemClass::Ctxu8AlternativeSurface) {
        return NoKaNext::Continues;
    }
    if first_token.is(pos::INTERJECTION)
        || first_token.is(pos::CONJUNCTION)
        || semantic_class::has_sym(first_token.surface.sym(), SemClass::Ctxu8FillerSurface)
    {
        return NoKaNext::Interjection;
    }
    let (mut count, mut length, mut inverted) = (0usize, 0usize, true);
    for (offset, segment) in rest.iter().enumerate() {
        if segment.kind == BunsetsuKind::Symbol {
            let mask = symbols[next_index + run_len + offset];
            if mask.contains(SymbolMask::ONLY_MIDDLE_DOTS) {
                continue;
            }
            inverted = !mask.intersects(SymbolMask::HAS_PLAIN_COMMA);
            break;
        }
        let wh_head = count == 0
            && semantic_class::has_sym(
                tokens[segment.span.start].surface.sym(),
                SemClass::NoKaWhHead,
            );
        let has_ka = tokens[segment.span.start..segment.span.end]
            .iter()
            .any(|view| view.surface.as_ref() == "か");
        count += 1;
        length += chars_of(segment).count();
        if wh_head
            || has_ka
            || segment.kind == BunsetsuKind::Predicate
            || count > NO_KA_INVERTED_MAX_SEGMENTS
            || length > NO_KA_INVERTED_MAX_CHARS
        {
            inverted = false;
            break;
        }
    }
    if inverted && count >= 1 { NoKaNext::Inverted } else { NoKaNext::Continues }
}
