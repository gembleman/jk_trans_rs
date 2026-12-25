use super::*;

pub enum EndStep {
    Pass,
    Close(FrameEnding, &'static str),
    Reject,
}

type EndStage = fn(&mut ChainState, &ChainInput<'_>) -> EndStep;

const END_STAGES: &[EndStage] = &[
    absence_manner,
    retried_relation,
    gorann_imperative,
    passive_causative_renyou,
    ori_progressive,
    zu_renyou,
    easy_hard_renyou,
    te_aux_because_before_comma,
    te_aux_renyou,
    renyou_before_comma,
    voice_volitional,
    fallback_closed,
    fallback_naru,
    fallback_naku,
    fallback_adnominal,
    fallback_symbol,
    fallback_runon,
    negative_renyou_stop,
    appearance_bare,
];

pub fn close_at_end(
    mut state: ChainState,
    input: &ChainInput<'_>,
) -> Option<(Stem, Inflection)> {
    for stage in END_STAGES {
        match stage(&mut state, input) {
            EndStep::Pass => {}
            EndStep::Close(ending, rule_id) => {
                let inflection = state.inflection(ending, rule_id);
                return Some((state.stem, inflection));
            }
            EndStep::Reject => return None,
        }
    }
    note_fail(FailureType::UnsupportedGrammar, || FailReason::Unfinished {
        cursor: state.cursor,
        last: input.token_before_or_none(state.cursor).map_or_else(String::new, token_label),
    });
    note_partial_state(&state, input);
    None
}

fn is_nominalizing_n_end(input: &ChainInput<'_>, last: &Token, site: role::EndSite) -> bool {
    let before_last = input.tokens.len().checked_sub(2).and_then(|i| input.tokens.get(i)).or(input.content.last());
    let is_ichidan = |prev: &Token| {
        prev.conjugation_type.is(ctype::MODERN_ICHIDAN)
    };
    last.form == CForm::ADNOMINAL_HATSUONBIN
        && last.surface.as_ref() == "ん"
        && site == role::EndSite::NominalHead
        && before_last.is_some_and(|prev| {
            prev.form.is(JaForm::Irrealis) || (is_ichidan(prev) && prev.form.is(JaForm::Continuative))
        })
}

fn is_single_katakana(surface: &str) -> bool {
    surface.chars().count() == 1 && surface.chars().all(|c| ('\u{30A0}'..='\u{30FF}').contains(&c))
}

fn is_all_hiragana(surface: &str) -> bool {
    surface.chars().all(|c| ('\u{3040}'..='\u{309F}').contains(&c))
}

fn retried_relation(_state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    match input.ctx.next.relation_ending() {
        Some(ending) => EndStep::Close(ending, "chain.retried_relation"),
        None => EndStep::Pass,
    }
}

fn gorann_imperative(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if let Some(last) = input.token_before_or_none(state.cursor)
        && last.is_lemma(pos::VERB_NON_INDEPENDENT, "見る")
        && last.form.is(JaForm::Imperative)
        && last.surface.as_ref() == "ごらん"
    {
        return EndStep::Close(FrameEnding::IMPERATIVE, "chain.attempt_imperative");
    }
    EndStep::Pass
}

fn passive_causative_renyou(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if let Some(last) = input.token_before_or_none(state.cursor)
        && last.is(pos::AUX_VERB)
        && last.has_voice_lemma()
        && last.form.is_plain(JaForm::Continuative)
        && !input.next_first().is_some_and(|token| token.lemma.as_ref() == "得る")
    {
        return EndStep::Close(stem_relation(last), "chain.passive_causative_renyou");
    }
    EndStep::Pass
}

fn completes_after_comma(input: &ChainInput<'_>) -> bool {
    input.ctx.next.next_next_content_first_token.is_some_and(|token| {
        matches!(token.lemma.as_ref(), "成る" | "無い" | "ない")
    })
}

fn renyou_before_comma(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if input.ctx.next.is_comma()
        && !completes_after_comma(input)
        && let Some(last) = input.token_before_or_none(state.cursor)
        && last.form.is_stem_continuative()
        && !last.is_lemma(pos::AUX_VERB, "ず")
        && !last.is_lemma(pos::AUX_VERB, "たい")
    {
        return EndStep::Close(stem_relation(last), "chain.renyou_before_comma");
    }
    EndStep::Pass
}

fn ori_progressive(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if !input.ctx.next.is_final()
        && let Some(last) = input.token_before_or_none(state.cursor)
    {
        let is_ori_progressive = state.last == ChainTag::Progressive
            && last.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
            && last.form.is_plain(JaForm::Continuative)
            && last.surface.as_ref() == "おり";
        let is_oraz_negative = state.last == ChainTag::Negative
            && last.is_lemma(pos::AUX_VERB, "ず")
            && state
                .cursor
                .checked_sub(2)
                .and_then(|before| input.tokens.get(before))
                .is_some_and(|before| {
                    before.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
                        && before.form.is_plain(JaForm::Irrealis)
                        && before.surface.as_ref() == "おら"
                });
        if is_ori_progressive || is_oraz_negative {
            return EndStep::Close(ir::AND_FORMAL, "chain.progressive_ori_and");
        }
    }
    EndStep::Pass
}

fn zu_renyou(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if let Some(last) = input.token_before_or_none(state.cursor)
        && last.is_lemma(pos::AUX_VERB, "ず")
        && last.form.is_plain(JaForm::Continuative)
        && (input.ctx.next.is_comma()
            || role::at_site(input, role::EndSite::LineEnd)
            || (!input.ctx.next.is_final()
                && matches!(
                    input.ctx.next.kind(),
                    Some(
                        BunsetsuKind::Nominal
                            | BunsetsuKind::Adverbial
                            | BunsetsuKind::Independent
                    )
                ))
            || (input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
                && !input.next_first().is_some_and(|token| {
                    input.content.last().is_some_and(|own| own.lemma == token.lemma)
                })))
    {
        if input.content.len() == 1
            && state.cursor == 1
            && input.content[0].has_kakawaru_lemma()
        {
            state.polarity = Polarity::Affirmative;
            if input.ctx.prev.previous_nominal_ni_mo() {
                state.stem = Stem::regular("불구하".to_owned(), PredKind::Action);
                return EndStep::Close(ir::relation(Rel::And), "chain.kakawarazu_nimo");
            }
            state.stem = Stem::regular("관계없".to_owned(), PredKind::Descriptive);
            return EndStep::Close(FrameEnding::ADVERBIAL, "chain.kakawarazu");
        }
        if input.content.len() == 1
            && state.cursor == 1
            && input.content[0].lemma.as_ref() == "言う"
            && input.ctx.prev.previous_nominal_to()
            && input.ctx.next.next_is_nominal()
        {
            state.stem = Stem::regular("말".to_owned(), PredKind::Action);
            state.polarity = Polarity::Affirmative;
            return EndStep::Close(ir::relation(Rel::And), "chain.to_iwazu");
        }
        return EndStep::Close(ir::relation(Rel::And), "chain.zu_renyou");
    }
    EndStep::Pass
}

fn easy_hard_renyou(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if matches!(state.last, ChainTag::EasyHard | ChainTag::Ppoi)
        && let Some(last) = input.token_before_or_none(state.cursor)
        && (is_easy_hard_suffix(last)
            || last.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "良い")
            || last.is_lemma(pos::SUFFIX_ADJECTIVAL, "ぽい"))
        && last.form.is_plain(JaForm::Continuative)
    {
        let ppoi_naru = state.last == ChainTag::Ppoi
            && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
            && input.next_first().is_some_and(|token| token.lemma.as_ref() == "成る");
        let ending = if last.surface.as_ref() == "に" || ppoi_naru {
            Some((FrameEnding::ADVERBIAL, "chain.easy_hard_adverbial"))
        } else if input.ctx.next.is_comma() || input.ctx.next.kind() == Some(BunsetsuKind::Predicate) {
            Some((ir::relation(Rel::And), "chain.easy_hard_renyou"))
        } else if matches!(
            input.ctx.next.kind(),
            Some(BunsetsuKind::Nominal) | Some(BunsetsuKind::Adverbial)
        ) {
            Some((FrameEnding::ADVERBIAL, "chain.easy_hard_adverbial"))
        } else {
            None
        };
        if let Some((ending, rule_id)) = ending {
            return EndStep::Close(ending, rule_id);
        }
    }
    EndStep::Pass
}

fn te_aux_because_before_comma(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if role::at_site(input, role::EndSite::Comma)
        && !role::at_site(input, role::EndSite::SentenceEnd)
        && !input.ctx.next.next_next_content_first_token.is_some_and(|t| t.is(pos::AUX_VERB))
        && state.cursor >= 2
        && let Some(last) = input.token_before_or_none(state.cursor)
        && input.tokens[state.cursor - 2].is_te_de()
        && last.form.is_plain(JaForm::Continuative)
        && matches!(
            (last.lemma.sense_free(), last.surface.as_ref()),
            ("頂く" | "戴く", "いただき") | ("下さる", "くださり") | ("仕舞う", "しまい")
        )
    {
        return EndStep::Close(ir::relation(Rel::Sequence), "chain.te_aux_renyou_because");
    }
    EndStep::Pass
}

fn te_aux_renyou(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if state.cursor >= 2
        && !input.ctx.next.is_final()
        && !input.ctx.next.is_comma()
        && matches!(
            input.ctx.next.kind(),
            Some(
                BunsetsuKind::Predicate
                    | BunsetsuKind::Nominal
                    | BunsetsuKind::Adverbial
                    | BunsetsuKind::Independent
            )
        )
        && input.next_first().is_some_and(|t| {
            let katakana_noise = is_single_katakana(t.surface.as_ref());
            !t.is(pos::PARTICLE) && !t.is(pos::AUX_VERB) && !t.is(pos::SUPPLEMENTARY_SYMBOL) && !t.is(pos::VERB_NON_INDEPENDENT) && !katakana_noise
        })
        && !input.after_token.is_some_and(|t| t.is(pos::PARTICLE) || t.is(pos::AUX_VERB))
        && let Some(last) = input.token_before_or_none(state.cursor)
        && input.tokens[state.cursor - 2].is_te_de()
        && last.is(pos::VERB_NON_INDEPENDENT)
        && (last.form.is(JaForm::Imperative)
            || is_all_hiragana(last.surface.as_ref()))
        && (last.form.is_stem_continuative() || last.form.is(JaForm::Imperative))
        && state.cursor == input.tokens.len()
    {
        let renyou = match (last.lemma.sense_free(), last.surface.as_ref()) {
            _ if last.form.is(JaForm::Imperative) => (crate::transfer::rewrite_table::CommonList::TeAuxImperativeVerbs.contains_exact(last.lemma.text())
                || (last.lemma.as_ref() == "居る" && last.surface.as_ref() == "いろ"))
                .then_some((FrameEnding::DECLARATIVE, "chain.te_aux_imperative")),
            ("呉れる", "くれ") if !state.polite => Some((FrameEnding::REQUEST, "chain.te_aux_renyou_request")),
            ("仕舞う", "しまい") | ("頂く" | "戴く", "いただき") | ("下さる", "くださり") => {
                Some((ir::relation(Rel::Sequence), "chain.te_aux_renyou_because"))
            }
            ("呉れる" | "居る" | "いる", _) => None,
            _ => Some((ir::relation(Rel::And), "chain.te_aux_renyou")),
        };
        if let Some((ending, rule_id)) = renyou {
            return EndStep::Close(ending, rule_id);
        }
    }
    EndStep::Pass
}

fn absence_manner(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if absence_manner_closes(state.stem.kind, input) {
        return EndStep::Close(FrameEnding::ADVERBIAL, "chain.absence_manner");
    }
    EndStep::Pass
}

fn voice_volitional(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    let closes_flat = role::bare_end_site(input, role::FALLBACK_CLOSED_SITES)
        .and_then(|label| role::plain_ending(label.role))
        .is_some_and(|ending| ending == FrameEnding::DECLARATIVE);
    let Some(voice) = input.token_before_or_none(state.cursor) else {
        return EndStep::Pass;
    };
    if !closes_flat
        || !voice.is(pos::AUX_VERB)
        || !voice.has_voice_lemma()
        || !voice.form.is(JaForm::Volitional)
    {
        return EndStep::Pass;
    }
    if !voice.is_causative_aux() {
        return EndStep::Close(FrameEnding::GUESS_FINAL, "chain.voice_volitional_guess");
    }
    if quote::bare_ending::is_first_person_resolve(input) {
        return EndStep::Close(FrameEnding::SOFT_ANNOUNCE, "chain.first_person_volitional");
    }
    EndStep::Close(FrameEnding::PROPOSITIVE, "chain.propositive")
}

fn fallback_closed(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if let Some(label) = role::bare_end_site(input, role::FALLBACK_CLOSED_SITES)
        && let Some(ending) = role::plain_ending(label.role)
    {
        return EndStep::Close(ending, state.rule_id);
    }
    EndStep::Pass
}

fn fallback_naru(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    let naru_site = role::bare_end_site(input, role::FALLBACK_NARU_SITES);
    let next_is_naru = input.next_first().is_some_and(|token| token.lemma.as_ref() == "成る");
    let naku_suru = naru_site.is_some()
        && input.next_first().is_some_and(|token| token.lemma.as_ref() == "為る")
        && (state.polarity == Polarity::Negative || state.last == ChainTag::LexicalNegation)
        && input
            .token_before_or_none(state.cursor)
            .is_some_and(|last| last.is_lemma(pos::AUX_VERB, "ない") && last.surface.as_ref() == "なく");
    if let Some(label) = naru_site
        && let Some(ending) = role::plain_ending(label.role)
        && (naku_suru
            || (next_is_naru
                && (state.polarity == Polarity::Negative
                    || state.last == ChainTag::LexicalNegation
                    || state.allow_bare_copula
                    || state.stem.outer_is_desire())))
    {
        return EndStep::Close(ending, label.rule_id);
    }
    EndStep::Pass
}

fn fallback_naku(_state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if let Some(label) = role::bare_end_site(input, role::FALLBACK_NAKU_SITES)
        && let Some(ending) = role::plain_ending(label.role)
        && input.ctx.phrase_stem
        && input.tokens.last().is_some_and(|last| {
            last.surface.as_ref() == "なく"
                && last.form.is_plain(JaForm::Continuative)
                && (last.is_nai())
        })
    {
        return EndStep::Close(ending, label.rule_id);
    }
    EndStep::Pass
}

fn fallback_adnominal(_state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if let Some(label) = role::bare_end_site(input, role::FALLBACK_ADNOMINAL_SITES)
        && let Some(last) = input.tokens.last()
        && (last.form.is_dictionary_form()
            || is_nominalizing_n_end(input, last, label.site)
            || (last.is_appearance_sou()
                && input.ctx.next.orphan_no_is_chain()))
    {
        let (ending, _) = adnominal_kind_before_wake(
            input,
            input.next_first(),
            input.content.last().is_some_and(|head| head.is(pos::VERB)),
        );
        return EndStep::Close(ending, label.rule_id);
    }
    EndStep::Pass
}

fn appearance_bare(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if input.tokens.last().is_some_and(Token::is_appearance_sou)
        && let Some((ending, rule_id)) = bare_stem_ending(state.stem.kind, input)
    {
        return EndStep::Close(ending, rule_id);
    }
    EndStep::Pass
}

fn fallback_symbol(_state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if let Some(label) = role::bare_end_site(input, role::FALLBACK_SYMBOL_SITES)
        && let Some(ending) = role::plain_ending(label.role)
        && let Some(last) = input.tokens.last()
        && (last.form.is_plain(JaForm::Adnominal)
            || last.form.is_plain(JaForm::Terminal)
            || last.is_appearance_sou())
    {
        if label.site == role::EndSite::BracketBeforeNominal {
            let (ending, rule_id) = role::bracketed_modifier_ending(input);
            return EndStep::Close(ending, rule_id);
        }
        return EndStep::Close(ending, label.rule_id);
    }
    EndStep::Pass
}

fn fallback_runon(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if state.cursor > 0
        && let Some(label) = role::bare_end_site(input, role::FALLBACK_RUNON_SITES)
        && let Some(last) = input.tokens.last()
        && te_aux::is_negation_morpheme(last)
        && last.form.is_plain(JaForm::Terminal)
        && !input
            .next_first()
            .is_some_and(|token| semantic_class::has_sym(token.surface.sym(), SemClass::ToTteSurface))
        && !input
            .next_function_first()
            .is_some_and(|token| semantic_class::has_sym(token.surface.sym(), SemClass::ToTteSurface))
    {
        return match role::plain_ending(label.role) {
            Some(ending) => EndStep::Close(ending, label.rule_id),
            None => EndStep::Reject,
        };
    }
    EndStep::Pass
}

fn negative_renyou_stop(state: &mut ChainState, input: &ChainInput<'_>) -> EndStep {
    if state.cursor > 0
        && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && !input.ctx.next.head_is_nominal
        && input.next_first().is_some_and(|token| {
            (token.is(pos::VERB) || token.is(pos::ADJECTIVE)) && !token.has_naru_suru_lemma()
        })
        && !input.after_token.is_some_and(|t| t.is(pos::PARTICLE) || t.is(pos::AUX_VERB))
        && let Some(last) = input.tokens.last()
        && last.is_lemma(pos::AUX_VERB, "ない")
        && last.surface.as_ref() == "なく"
        && last.form.is_plain(JaForm::Continuative)
        && state.cursor == input.tokens.len()
    {
        return EndStep::Close(ir::relation(Rel::And), "chain.negative_renyou_stop");
    }
    EndStep::Pass
}
