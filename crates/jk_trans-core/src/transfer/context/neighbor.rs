use crate::token::{HouSense, pos};
use crate::ja_form::JaForm;
use super::*;
use super::facts::LazyFacts;
use super::next::next_context;
use crate::dictionary::Dictionary;
use crate::transfer::boundary::{ContextSkip, TokenCue};
use crate::transfer::bunsetsu::is_noun_phrase_entry;
use crate::transfer::dependency::is_said_again;
use crate::transfer::grammar::predicate_chain::select_stem::adverbial_before;
use crate::transfer::grammar::site::ForceReason;
use crate::transfer::lexicon::{collocation_verb_index, object_collocation};
use crate::verb_government::korean_verb_needs_only_a_bare_object;

pub fn neighbor_context<'a>(
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    heads: &[Option<usize>],
    flags: &'a LineFlags,
    line_cues: &grammar::LineCues,
    index: usize,
    origins: Origins<'a>,
    dictionary: &'a Dictionary,
) -> NeighborContext<'a> {
    let env = flags.env(tokens, origins, segments);
    let (next_index, wave_skipped) = neighbor_next_index(tokens, segments, index, origins);
    let mut next = neighbor_next(&env, flags, line_cues, index, next_index);
    next.dictionary = Some(dictionary);
    next.object_idiom = object_idiom_follows(&env, dictionary, index, next_index);
    let previous = index.checked_sub(1).and_then(|previous| segments.get(previous));
    let previous_content_last_token = previous.and_then(|previous| {
        if previous.span.is_empty() {
            event_stand_in(origins, previous)
        } else {
            Some(&tokens[previous.span.end - 1])
        }
    });
    let previous_adverbial_token = previous_content_last_token
        .zip(segments.get(index))
        .and_then(|(last, current)| adverbial_before(tokens, current, last))
        .map(|adverbial| adverbial.token);
    let bracket_head = bracketed_adnominal_head(tokens, segments, index);
    next.bracket_opens_head = bracket_head.is_some();
    let ends_before_space =
        ends_before_space(tokens, &segments[index]) || is_said_again(tokens, &segments[index]);
    next.site.head_is_nominal = !ends_before_space
        && (next.next_is_nominal()
            || noun_phrase_follows(tokens, segments, index)
            || heads[index].is_some()
            || bracket_head.is_some()
            || next.follow.orphan_no_follows
            || only_one_follows(tokens, segments, index)
            || env.fact(BoolFact::NEXT_IS_NAME_SYMBOL, index));
    let shushi_adnominal =
        !ends_before_space && shushi_adnominal(tokens, segments, heads, index, wave_skipped);
    let adnominal_head_content_first_token = (!ends_before_space)
        .then(|| adnominal_head_content_first_token(tokens, segments, heads, index, bracket_head, &next))
        .flatten();
    let adnominal_head_hou_sense =
        adnominal_head_hou_sense(tokens, adnominal_head_content_first_token);
    NeighborContext {
        segments,
        gaman: grammar::GamanInputs::default(),
        pair: pair_roles(),
        next,
        previous_content_last_token,
        previous_adverbial_token,
        shushi_adnominal,
        adnominal_head_content_first_token,
        adnominal_head_hou_sense,
        suru_passive: None,
        adverb_alone_before: false,
        phrase_stem: false,
        phrase_absorbs_causative: false,
        collocation_voice: None,
        compete: false,
        chain_alt: false,
        retried_prefix: false,
        before: grammar::BeforeCues::none(),
        prev: previous_cues(&env, index, next_index, previous),
        scope: scope_cues(),
        kara: flags.kara_cues(tokens),
    }
}

fn neighbor_next_index(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    origins: Origins,
) -> (usize, bool) {
    let moved = origins.next_context_target(tokens, segments, index + 1, ContextSkip::MovedComma);
    let mut next_index = moved.index;
    let wave_skipped = is_wave_skipped(tokens, segments, index, origins, moved.skipped, next_index)
        || modifies_past_comma(tokens, &segments[index]);
    if wave_skipped || leads_change_past_comma(tokens, segments, index, next_index) {
        next_index += 1;
    }
    next_index = origins.next_context_target(tokens, segments, next_index, ContextSkip::VacantSlots).index;
    (next_index, wave_skipped)
}

pub(crate) fn modifies_past_comma(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Predicate
        && !segment.span.is_empty()
        && tokens[segment.span.end - 1].mark.modifies_past_comma
}

fn ends_before_space(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(segment.kind, BunsetsuKind::Predicate | BunsetsuKind::Nominal)
        && !segment.span.is_empty()
        && tokens[segment.span.end - 1].mark.ends_before_space
}

fn noun_phrase_follows(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    segments.get(index + 1).is_some_and(|following| is_noun_phrase_entry(tokens, following))
}

fn leads_change_past_comma(tokens: &[Token], segments: &[Bunsetsu], index: usize, next_index: usize) -> bool {
    let adverbial_adjective = segments[index].kind == BunsetsuKind::Predicate
        && !segments[index].span.is_empty()
        && {
            let last = &tokens[segments[index].span.end - 1];
            last.is(pos::ADJECTIVE) && last.form.is(JaForm::Continuative)
        };
    let comma_follows = segments.get(next_index).is_some_and(|segment| {
        segment.kind == BunsetsuKind::Symbol
            && segment.span.end - segment.span.start == 1
            && tokens[segment.span.start].is(pos::COMMA)
    });
    adverbial_adjective
        && comma_follows
        && segments
            .get(next_index + 1)
            .filter(|segment| segment.kind == BunsetsuKind::Predicate)
            .and_then(|segment| bunsetsu_content_first_token(tokens, segment))
            .is_some_and(|verb| matches!(verb.lemma.as_ref(), "為る" | "成る"))
}

fn only_one_follows(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let first_after = |offset: usize| {
        segments.get(index + offset).and_then(|segment| bunsetsu_content_first_token(tokens, segment))
    };
    first_after(1).is_some_and(|only| matches!(only.surface.as_ref(), "ただ" | "たった"))
        && first_after(2).is_some_and(|one| one.is(pos::NOUN_NUMERAL) || one.surface.starts_with(['一', '1', '１']))
}

fn is_wave_skipped(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    origins: Origins,
    moved_skipped: usize,
    next_index: usize,
) -> bool {
    segments[index].kind == BunsetsuKind::Predicate
        && moved_skipped == 0
        && !segments[index].span.is_empty()
        && {
            let last = &tokens[segments[index].span.end - 1];
            (last.is(pos::ADJECTIVE) || last.is(pos::VERB))
                && last.surface.chars().count() >= 2
                && (last.form.is(JaForm::Terminal)
                    || last.form.is(JaForm::Adnominal))
        }
        && segments.get(next_index).is_some_and(|segment| {
            segment.kind == BunsetsuKind::Symbol
                && !segment.span.is_empty()
                && !origins.gap_before(segment.span.start)
                && origins.segment_cue(tokens, segment, TokenCue::WaveMark)
        })
        && segments.get(next_index + 1).is_some_and(|segment| {
            segment.kind == BunsetsuKind::Nominal
                && !segment.content.is_empty()
                && !origins.gap_before(segment.span.start)
                && !tokens[segment.content.start].surface.chars().next().is_some_and(|c| c.is_ascii())
        })
}

fn object_idiom_follows(
    env: &FactEnv,
    dictionary: &Dictionary,
    index: usize,
    next_index: usize,
) -> bool {
    let (tokens, segments) = (env.tokens, env.segments);
    let marked_ni = segments[index]
        .function(tokens)
        .first()
        .is_some_and(|particle| particle.is_surface(pos::CASE_PARTICLE, "に"));
    if !marked_ni {
        return false;
    }
    let (Some(object), Some(predicate)) = (segments.get(next_index), segments.get(next_index + 1))
    else {
        return false;
    };
    let marked_wo = matches!(
        object.function(tokens),
        [particle] if particle.is_surface(pos::CASE_PARTICLE, "を")
    );
    let ni_marks_the_agent = predicate.function(tokens).iter().any(|aux| {
        aux.is_passive_aux() || aux.is_causative_aux() || aux.is_receive_benefactive_aux()
    });
    if !marked_wo || predicate.kind != BunsetsuKind::Predicate || ni_marks_the_agent {
        return false;
    }
    let Some(verb) = collocation_verb_index(tokens, predicate).map(|at| &tokens[at]) else {
        return false;
    };
    object_collocation(dictionary, object.content(tokens), verb)
        .is_some_and(|hit| korean_verb_needs_only_a_bare_object(hit.phrase))
}

fn neighbor_next<'a>(
    env: &FactEnv<'a>,
    flags: &'a LineFlags,
    line_cues: &grammar::LineCues,
    index: usize,
    next_index: usize,
) -> NextContext<'a> {
    let (tokens, segments, origins) = (env.tokens, env.segments, env.origins);
    let mut next = next_context(tokens, origins, segments, next_index, flags);
    next.lazy = LazyFacts::anchored(*env, index, next_index);
    next.follow.orphan_no_follows = env.fact(BoolFact::ORPHAN_NO_FOLLOWS, index);
    let nominal_head = next.follow.orphan_no_follows && segments[index].kind == BunsetsuKind::Predicate;
    if nominal_head {
        next.as_nominal_head();
    }
    if next.kind().is_some() && !next.is_terminal_punct() && env.fact(BoolFact::POLITE_TERMINAL_FORCED, index) {
        next.site.forced_terminal(ForceReason::Polite);
    }
    let clause_closes = || {
        env.fact(BoolFact::CONTEXTUAL_TERMINAL_FORCED, index) || ends_before_space(tokens, &segments[index])
    };
    if !next.is_terminal_punct() && clause_closes() {
        next.site.forced_terminal(ForceReason::Contextual);
    }
    if is_said_again(tokens, &segments[index]) {
        next.site.forced_final();
    }
    fill_quote_cues(&mut next, env, line_cues, index, nominal_head);
    next
}

fn fill_quote_cues(
    next: &mut NextContext,
    env: &FactEnv,
    line_cues: &grammar::LineCues,
    index: usize,
    nominal_head: bool,
) {
    let (tokens, segments) = (env.tokens, env.segments);
    next.sentence = line_cues.sentence_cues(tokens, segments[index].span.end);
    next.quote.nominal_head = nominal_head;
}

fn shushi_adnominal(
    tokens: &[Token],
    segments: &[Bunsetsu],
    heads: &[Option<usize>],
    index: usize,
    wave_skipped: bool,
) -> bool {
    segments[index].kind == BunsetsuKind::Predicate
        && (wave_skipped
            || only_one_follows(tokens, segments, index)
            || noun_phrase_follows(tokens, segments, index)
            || segments.get(index + 1).is_some_and(|following| {
            following.kind == BunsetsuKind::Nominal
                && !following.content.is_empty()
                && matches!(following.rule_id, SegRule::LatinRun | SegRule::DictCompound | SegRule::RenyouNoun)
        }) || heads[index].is_some_and(|head| {
            dependency::is_noun_suru_verb(tokens, &segments[head])
                || bunsetsu_content_first_token(tokens, &segments[head])
                    .is_some_and(|token| token.is(pos::ADNOMINAL))
        }))
}

fn adnominal_head_content_first_token<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    heads: &[Option<usize>],
    index: usize,
    bracket_head: Option<usize>,
    next: &NextContext<'a>,
) -> Option<&'a Token> {
    if next.next_is_nominal() {
        next.content_first_token
    } else if let Some(head_index) = heads[index] {
        bunsetsu_content_first_token(tokens, &segments[head_index])
    } else if let Some(head_index) = bracket_head {
        bunsetsu_content_first_token(tokens, &segments[head_index])
    } else {
        None
    }
}

fn adnominal_head_hou_sense(tokens: &[Token], head_first_token: Option<&Token>) -> Option<HouSense> {
    let hou = head_first_token.filter(|token| token.surface.as_ref() == "方")?;
    Some(match tokens.iter().position(|token| std::ptr::eq(token, hou)) {
        Some(index) => grammar::nominal_chain::role::hou_sense_at(tokens, index),
        None => hou.hou_sense(),
    })
}

fn previous_cues<'a>(
    env: &FactEnv<'a>,
    index: usize,
    next_index: usize,
    previous: Option<&'a Bunsetsu>,
) -> grammar::PreviousCues<'a> {
    let (tokens, segments) = (env.tokens, env.segments);
    grammar::PreviousCues {
        lazy: LazyFacts::anchored(*env, index, next_index),
        previous_nominal_ga_content_last_token:
            compute_previous_nominal_ga_content_last_token(tokens, segments, index),
        previous_explicit_ga_content_last_token:
            compute_previous_explicit_ga_content_last_token(tokens, segments, index),
        previous_explicit_ni_content_last_token:
            compute_previous_explicit_ni_content_last_token(tokens, segments, index),
        previous_verb_ha_mo: previous_verb_ha_mo(tokens, previous),
        previous_ha_mo_stative: false,
        previous_wonder: None,
        previous_de_mo: None,
        previous_de_mo_clause: previous_de_mo_clause(tokens, segments, index),
        previous_hou: false,
        previous_contrast_focus: false,
        previous_you_ni: previous_ends_you_ni(tokens, previous),
        quote_say: None,
    }
}







fn previous_ends_you_ni(tokens: &[Token], previous: Option<&Bunsetsu>) -> bool {
    let Some(previous) = previous else { return false };
    let span = &tokens[previous.span.start..previous.span.end];
    let body = match span.split_last() {
        Some((to, body)) if to.is_surface(pos::CASE_PARTICLE, "と") => body,
        _ => span,
    };
    matches!(body, [.., you, ni]
        if you.is_surface(pos::ADJECTIVAL_NOUN_AUX_STEM, "よう") && ni.surface.as_ref() == "に")
}

fn previous_verb_ha_mo<'a>(tokens: &'a [Token], previous: Option<&Bunsetsu>) -> Option<&'a Token> {
    previous.and_then(|previous| {
        if previous.kind != BunsetsuKind::Predicate {
            return None;
        }
        let verb = tokens[previous.content.start..previous.content.end].last()?;
        if !verb.is(pos::VERB) {
            return None;
        }
        let (ha, voices) = tokens[previous.function.start..previous.function.end].split_last()?;
        if !ha.is_ha_or_mo() {
            return None;
        }
        match voices.last() {
            None if verb.form.is_stem_continuative() => Some(verb),
            Some(aux)
                if voices.iter().all(|voice| voice.is(pos::AUX_VERB) && voice.has_voice_lemma())
                    && aux.form.is_plain(JaForm::Continuative) =>
            {
                Some(aux)
            }
            _ => None,
        }
    })
}






fn pair_roles<'a>() -> grammar::PairRoles<'a> {
    grammar::PairRoles {
        lazy: LazyFacts::default(),
        de_mo: None,
        lexical_de_mo_clause: false,
        tame_head: None,
        tame: None,
        koto_head: None,
        koto: None,
        sonna_koto: None,
        dou_ka_suru: None,
        toori: None,
        toori_head: false,
        kikareru: grammar::KikareruReading::Hear,
    }
}

fn scope_cues<'a>() -> grammar::ScopeCues<'a> {
    grammar::ScopeCues {
        object_before: false,
        agentive_adverbial_before: false,
        agent_ni_before: false,
        agent_particle_token: None,
        causee_ni_before: false,
        compound_agent_before: false,
        ni_beside_compound_agent: false,
        result_before: grammar::ResultComplement::Absent,
        agent_ni_honored: false,
        agent_active_node: None,
        agent_active_dative: false,
        agent_active_first_person: false,
        third_person_ni_person_before: false,
        second_person_ni_before: false,
        lazy: LazyFacts::default(),
    }
}
