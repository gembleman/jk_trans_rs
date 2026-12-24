use crate::ja_form::{FormVariant, JaForm};
use crate::token::PosClass;
use jk_trans_rules_ir::chain_ir::StageFn;
use super::*;
use crate::transfer::grammar::nominal_chain::head::is_dative_personal;

#[derive(Clone, Copy)]
struct FinalParticleProbe<'a, 'i> {
    state: &'a ChainState,
    input: &'a ChainInput<'i>,
}

#[derive(Clone, Copy)]
struct FinalMoodProbe<'a, 'i> {
    state: &'a ChainState,
    input: &'a ChainInput<'i>,
    consumed: usize,
}

const MANNER_DEMONSTRATIVE_POS: PosClass =
    pos::ADVERB.union(pos::ADNOMINAL).union(pos::ADJECTIVAL_NOUN_GENERAL);

const ADJECTIVAL_HEAD_POS: PosClass = pos::ADJECTIVE.union(pos::ADJECTIVAL_NOUN);

type VerbTerminalBlocker = fn(&FinalParticleProbe) -> bool;

type MoodAdjustment = fn(&FinalMoodProbe, FrameEnding) -> FrameEnding;

static VERB_TERMINAL_BLOCKERS: [(&str, VerbTerminalBlocker); 16] = [
    ("potential_na", is_potential_na),
    ("te_shimau_na", is_te_shimau_na),
    ("spontaneous_na", is_spontaneous_na),
    ("chigau_na", is_chigau_na),
    ("cognition_progressive", is_cognition_progressive),
    ("exclaim_na_head", is_exclaim_na_head),
    ("naru_exclaim", is_naru_exclaim),
    ("thing_subject_na", is_thing_subject_na),
    ("emotion_suru_na", is_emotion_suru_na),
    ("ki_ga_suru_na", is_ki_ga_suru_na),
    ("koto_ga_aru_na", is_koto_ga_aru_na),
    ("te_iru_na", is_te_iru_na),
    ("humble_receive_na", is_humble_receive_na),
    ("aru_na", is_aru_na),
    ("contracted_ri_na", is_contracted_ri_na),
    ("descriptive_stem", is_descriptive_stem),
];

static MOOD_ADJUSTMENTS: [(&str, MoodAdjustment); 6] = [
    ("volitional_propositive", adjust_volitional_propositive),
    ("give_promise", adjust_give_promise),
    ("humble_receive", adjust_humble_receive),
    ("haeche_zo", adjust_haeche_zo),
    ("kureru_statement", adjust_kureru_statement),
    ("confirm_state_na", adjust_confirm_state_na),
];

impl<'a, 'i> FinalParticleProbe<'a, 'i> {
    fn sole_na(&self) -> bool {
        matches!(&self.input.tokens[self.state.cursor..], [na]
            if na.is(pos::FINAL_PARTICLE) && na.lemma.as_ref() == "な" && !na.has_wave_dash())
    }

    fn tail_closed(&self) -> bool {
        !self.input.after_token.is_some_and(|token| token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
    }

    fn head_last(&self) -> Option<&'a Token> {
        self.input.content.last()
    }

    fn run_before(&self) -> Option<&'a Token> {
        mood_token_before(self.input.tokens, self.state.cursor).or(self.head_last())
    }

    fn previous_or_head(&self) -> Option<&'a Token> {
        last_token_before(self.input, self.state.cursor)
    }

    fn degree_before(&self) -> bool {
        self.input.prev_last().is_some_and(|previous| {
            previous.is(pos::ADVERB)
                && semantic_class::has_sym(previous.surface.sym(), SemClass::PcDegreeBefore)
        })
    }

    fn manner_demonstrative_before(&self) -> bool {
        self.input.prev_adverbial().is_some_and(|previous| {
            previous.is(MANNER_DEMONSTRATIVE_POS)
                && (previous.is_deictic_adnominal_surface()
                    || semantic_class::has_sym(previous.surface.sym(), SemClass::SooKooAaAdverb))
        })
    }

    fn head_is_adjectival(&self) -> bool {
        self.input.content.first().is_some_and(|head| head.is(ADJECTIVAL_HEAD_POS))
    }

    fn prohibitive_cue(&self) -> bool {
        self.manner_demonstrative_before() && !self.head_is_adjectival()
    }

    fn preceding_is_verb_terminal(&self) -> bool {
        let (state, input) = (self.state, self.input);
        if state.cursor == 0 {
            return input.head_is_verb_terminal();
        }
        let after_de_ha_aru = state.cursor >= 3
            && input.tokens[state.cursor - 1].is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
            && input.tokens[state.cursor - 2].is_lemma(pos::BINDING_PARTICLE, "は")
            && input.tokens[state.cursor - 3].is_da_aux();
        let previous = &input.tokens[state.cursor - 1];
        let te_ru_watch = previous.is(pos::AUX_VERB)
            && previous.lemma.as_ref() == "てる"
            && state.cursor >= 1
            && input.content.last().is_some_and(|head| head.is(pos::VERB) && head.lemma.as_ref() == "突き立つ");
        let shouted_passive = previous.is_passive_aux()
            && input.ctx.next.punct.is_exclaim_punct
            && !input.ctx.next.punct.punct_run_has_question;
        (previous.is(pos::VERB)
            || previous.is(pos::SUFFIX_VERBAL)
            || shouted_passive
            || te_ru_watch
            || (previous.is_causative_aux()))
            && previous.form.is_plain(JaForm::Terminal)
            && !after_de_ha_aru
    }

    fn blocks_verb_terminal(&self) -> bool {
        VERB_TERMINAL_BLOCKERS.iter().any(|(_, blocker)| blocker(self))
    }
}

fn try_sahen_will_ne(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, input } = *p;
    debug_assert!(state.cursor <= 1 && state.cursor + 1 == input.tokens.len());
    let polite = state.cursor == 1;
    let [.., first, last] = input.content else {
        return None;
    };
    let has_prefix = input.content.len() >= 3
        && input.content[input.content.len() - 3].is(pos::PREFIX);
    let last_ok = if polite {
        last.form.is_plain(JaForm::Continuative) && semantic_class::has_sym(last.surface.sym(), SemClass::PcTrySahenWillNe)
    } else {
        last.is(pos::VERB_NON_INDEPENDENT) && last.lemma.as_ref() == "為る" && last.form.is_plain(JaForm::Terminal)
    };
    let first_ok = first.is(pos::NOUN_COMMON_SURU_CAPABLE)
        || first.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
        || (has_prefix
            && (first.is(pos::NOUN)
                || (first.is(pos::VERB) && first.form.is_stem_continuative())));
    if !last_ok
        || !first_ok
        || input.ctx.before.third_person_topic()
        || crate::semantic_class::has_sym(first.lemma.sym(), crate::semantic_class::SemClass::SahenObservation)
    {
        return None;
    }
    Some(Proposal::done_note_to_end(
        state,
        input,
        FrameEnding::SOFT_ANNOUNCE,
        "chain.soft_announce",
        "SoftAnnounce",
    ))
}

fn try_shitsurei_ne(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, input } = *p;
    debug_assert!(state.cursor == 1 && state.cursor + 1 == input.tokens.len());
    let sahen_announced = matches!(input.content, [_, suru]
        if semantic_class::has_sym(suru.surface.sym(), SemClass::PcTrySahenWillNe));
    (sahen_announced && !input.ctx.before.third_person_topic())
        .then(|| {
            Proposal::done_note(
                state,
                FrameEnding::SOFT_ANNOUNCE,
                "chain.soft_announce",
                1,
                "SoftAnnounce",
            )
        })
}

fn is_sahen_nasaru_content(content: &[Token]) -> bool {
    matches!(content, [.., noun, nasaru]
        if nasaru.is_lemma(pos::VERB_NON_INDEPENDENT, "為さる") && is_suru_capable_noun(noun))
}

fn try_honorific_wonder(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, input } = *p;
    debug_assert!(state.cursor > 0 && state.cursor + 1 == input.tokens.len());
    let honorific_head = input.head_single_token.is_some_and(|head| head.lemma.as_ref() == "為さる")
        || is_sahen_nasaru_content(input.content);
    honorific_head.then(|| {
        Proposal::done_note_with_stem(
            Stem::layered_regular(&state.stem, Layer::gyeot(Join::Go, PredKind::Descriptive)),
            state,
            FrameEnding::QUESTION,
            "chain.honorific_wonder",
            state.cursor + 1,
            "HonorificWonder",
        )
    })
}

fn try_soft_command(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, input } = *p;
    debug_assert!(state.cursor > 0);
    Some(Proposal::done_note_to_end(
        state,
        input,
        FrameEnding::ASSERTIVE,
        "chain.final_particle",
        "FinalParticle",
    ))
}

fn try_neko_i(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, input } = *p;
    debug_assert!(state.cursor > 0);
    let after = &input.tokens[state.cursor + 1..];
    let mood = if after.is_empty() {
        Some((FrameEnding::DECLARATIVE, 0))
    } else {
        final_particle_mood(
            mood_token_before(input.tokens, state.cursor + 1),
            after,
            MoodSite::Predicate { after_verb_terminal: false },
        )
    };
    let (mood, consumed) = mood?;
    if state.cursor + 1 + consumed != input.tokens.len() {
        return None;
    }
    Some(Proposal::done_note(state, mood, "chain.final_particle", 1 + consumed, "FinalParticle"))
}

pub fn rhetorical_verb_end(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    let form_ok = |t: &Token| {
        t.form.function.ends_clause()
            && !(t.is(pos::AUX_VERB) && t.form.variant == FormVariant::Hatsuonbin)
    };
    FinalParticleProbe { state, input }.previous_or_head().is_some_and(|t| {
        form_ok(t)
            && (t.is(pos::VERB)
                || t.is(pos::SUFFIX_VERBAL)
                || (t.is(pos::AUX_VERB) && t.has_voice_lemma()))
    })
}

fn try_rhetorical_ka(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, input } = *p;
    let bare_ka = input.tokens.len() == state.cursor + 1;
    let next = &input.ctx.next;
    let previous = p.previous_or_head();
    let know = state.cursor == 0
        && input.content.last().is_some_and(|head| head.is(pos::VERB) && head.lemma.as_ref() == "知る");
    let exclaim_rhetorical = next.punct.is_exclaim_punct
        && !next.is_question_punct()
        && !next.punct.punct_run_has_question
        && previous.is_some_and(|t| {
            crate::semantic_class::has_sym(t.lemma.sym(), crate::semantic_class::SemClass::RhetoricalKaExclaim)
        });
    if bare_ka && !know && !exclaim_rhetorical {
        return None;
    }
    if know {
        if next.is_question_punct() {
            return None;
        }
        return Some(Proposal::done_note_to_end(
            state,
            input,
            FrameEnding::KNOW_KA,
            "chain.know_ka",
            "KnowKa",
        ));
    }
    Some(Proposal::done_note_to_end(
        state,
        input,
        FrameEnding::RHETORICAL_KA,
        "chain.rhetorical_ka",
        "RhetoricalKa",
    ))
}

fn try_jan_tte(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, .. } = *p;
    Some(Proposal::done_note(state, ir::REMINDER_QUOTE, "chain.jan_tte", 2, "JanTte"))
}

fn try_noun_clause_bare(p: &FinalParticleProbe) -> Option<Proposal> {
    let FinalParticleProbe { state, .. } = *p;
    Some(Proposal::done_note(
        state,
        ir::NOUN_CLAUSE_BARE,
        "chain.noun_clause_bare",
        1,
        "NounClauseBareBreak",
    ))
}

fn is_spontaneous_na(p: &FinalParticleProbe) -> bool {
    p.state.cursor == 0
        && matches!(p.input.tokens, [na] if na.is_surface(pos::FINAL_PARTICLE, "な"))
        && p.head_last().is_some_and(|head| {
            head.is(pos::VERB)
                && (p.degree_before()
                    || semantic_class::has_sym(head.lemma.sym(), SemClass::PcIsSpontaneousNa)
                    || (semantic_class::has_sym(head.lemma.sym(), SemClass::InvoluntaryChange)
                        && joined_verb_lead(p.input.content).is_none())
                    || head.has_potential_spelling_class(&[SemClass::PcIsSpontaneousNa]))
        })
}

fn is_chigau_na(p: &FinalParticleProbe) -> bool {
    p.state.cursor == 0
        && matches!(p.input.tokens, [na]
            if na.is(pos::FINAL_PARTICLE) && na.lemma.as_ref() == "な" && !na.has_wave_dash())
        && p.head_last().is_some_and(|head| head.is_lemma(pos::VERB, "違う"))
}

fn is_cognition_progressive(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    state.cursor > 0
        && input.tokens[state.cursor - 1].is(pos::VERB_NON_INDEPENDENT)
        && input.tokens[state.cursor - 1].lemma.as_ref() == "居る"
        && input.content.last().is_some_and(|head| {
            head.is(pos::VERB)
                && (semantic_class::has_sym(head.lemma.sym(), SemClass::PcIsCognitionProgressive)
                    || head.mark.retag == Some(crate::token::RetagMark::Cognition))
        })
}

fn exclaim_head_lemma_hit(p: &FinalParticleProbe, head: &Token) -> bool {
    let (state, input) = (p.state, p.input);
    let tail_closed = p.tail_closed();
    let untagged = head.lemma.untagged_sym();
    match head.lemma_untagged() {
        _ if semantic_class::has_sym(untagged, SemClass::FinalExclaimHeadLemma) => true,
        _ if semantic_class::has_sym(untagged, SemClass::FinalExclaimHeadStateLemma) => {
            state.cursor == 0 && tail_closed
        }
        "照れる" => {
            state.cursor == 0
                && tail_closed
                && input.prev_last().is_some_and(|previous| previous.lemma.as_ref() != "照れる" && !previous.is(pos::FINAL_PARTICLE))
        }
        "狂う" => {
            state.cursor == 0
                && tail_closed
                && input
                    .prev_last()
                    .into_iter()
                    .chain(input.ctx.prev.previous_nominal_ga_content_last_token)
                    .any(|noun| noun.lemma.as_ref() == "調子")
        }
        "上がる" => {
            state.cursor == 0
                && tail_closed
                && input.prev_last().is_some_and(|noun| noun.surface.as_ref() == "テンション")
        }
        _ if semantic_class::has_sym(untagged, SemClass::OmouIuIchidanHead)
            && head.conjugation_type.is(ctype::SHIMO_ICHIDAN) =>
        {
            state.cursor == 0 && tail_closed
        }
        "居る" => state.cursor == 0 && !input.ctx.prev.previous_ends_ni(),
        "為る" => {
            state.cursor == 0
                && input.ctx.prev.previous_nominal_ga_content_last_token.is_some_and(|noun| {
                    semantic_class::has_sym(noun.lemma.sym(), SemClass::PcExclaimHeadLemmaHit)
                })
        }
        "思う" => {
            state.cursor == 0
                && !input.ctx.prev.previous_to_after_action_verb()
                && !input.ctx.next.next_is_vocative()
                && input.prev_last().is_some_and(|previous| {
                    previous.is_surface(pos::CASE_PARTICLE, "と") || previous.is_surface(pos::ADVERB, "そう")
                })
        }
        _ => false,
    }
}

fn is_exclaim_na_head(p: &FinalParticleProbe) -> bool {
    p.sole_na()
        && p.input.ctx.next.is_final_or_symbol()
        && p.head_last().is_some_and(|head| head.is(pos::VERB) && exclaim_head_lemma_hit(p, head))
}

fn is_naru_exclaim(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    if !(p.sole_na() && input.ctx.next.is_final_or_symbol()) {
        return false;
    }
    if input.prev_last().is_some_and(|before| matches!(before.lemma.as_ref(), "そんな" | "そんなに" | "余り")) {
        return false;
    }
    let up_to_na = input.tokens_up_to(state.cursor);
    let up_to_naru = match up_to_na {
        [changing @ .., te, motion]
            if te.is_te_de_conjunctive_particle() && matches!(motion.lemma.as_ref(), "行く" | "来る") => changing,
        _ => up_to_na,
    };
    let [before_naru @ .., naru] = up_to_naru else { return false };
    if !(naru.is(pos::VERB) && naru.lemma.as_ref() == "成る") {
        return false;
    }
    match before_naru {
        [earlier @ .., noun, ni] if ni.is_ni_case_or_copula() => {
            becomes_exclaimed_noun(input, earlier, noun)
                && (state.cursor == 0
                    || !input.content.last().is_some_and(|head| head.is(pos::ADJECTIVE) || head.is(pos::AUX_VERB)))
        }
        [.., verb, negation] if negation.is(pos::AUX_VERB) && negation.is_nai() => verb.lemma.as_ref() != "居る",
        [.., adverbial] => {
            (adverbial.is(pos::ADJECTIVE)
                && !semantic_class::has_sym(adverbial.lemma.sym(), SemClass::PcIsNaruExclaim))
                || (adverbial.is(pos::ADVERB)
                    && semantic_class::has_sym(adverbial.surface.sym(), SemClass::FinalSoKoSurface))
        }
        [] => false,
    }
}

fn becomes_exclaimed_noun(input: &ChainInput<'_>, earlier: &[Token], noun: &Token) -> bool {
    if noun.lemma.as_ref() == "気" {
        let compounded = earlier.last().is_some_and(|before| before.is(pos::NOUN) || before.is(pos::PREFIX));
        return !compounded && !input.ctx.prev.previous_ni_modified();
    }
    semantic_class::has_exact_lemma(noun, SemClass::FinalNaruNounLemma)
}

fn ends_with_thing_subject(up_to_head: &[Token], head_len: usize) -> bool {
    let Some([.., noun, ga]) = up_to_head.len().checked_sub(head_len).map(|start| &up_to_head[..start]) else {
        return false;
    };
    ga.is_surface(pos::CASE_PARTICLE, "が")
        && (noun.is(pos::NOUN) || noun.is(pos::PRONOUN) || noun.is(pos::SUFFIX))
        && !is_dative_personal(noun)
}

fn is_thing_subject_na(p: &FinalParticleProbe) -> bool {
    p.sole_na()
        && p.input.ctx.next.is_final_or_symbol()
        && ends_with_thing_subject(p.input.tokens_up_to(0), p.input.content.len())
}

fn is_emotion_suru_na(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    let emotive = |token: &Token| {
        semantic_class::has_sym(token.lemma.sym(), SemClass::PcIsEmotionSuruNa)
    };
    let suru_na = |token: &Token| token.is(pos::VERB) && token.lemma.as_ref() == "為る" && token.form.is_plain(JaForm::Terminal);
    p.sole_na()
        && p.tail_closed()
        && input.ctx.next.is_final_or_symbol()
        && if state.cursor == 0 {
            input.content.last().is_some_and(suru_na)
                && (input.content.len().checked_sub(2).and_then(|at| input.content.get(at)).is_some_and(emotive)
                    || input.prev_last().is_some_and(emotive))
        } else {
            suru_na(&input.tokens[state.cursor - 1]) && input.content.last().is_some_and(emotive)
        }
}

fn is_ki_ga_suru_na(p: &FinalParticleProbe) -> bool {
    p.sole_na()
        && p.input
            .ki_ga_suru_before(p.state.cursor)
            .is_some_and(|suru| suru.form.is_plain(JaForm::Terminal))
}

fn is_koto_ga_aru_na(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    p.sole_na()
        && p.tail_closed()
        && input.ctx.next.is_final_or_symbol()
        && state.cursor >= 2
        && input.tokens[state.cursor - 1].is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && input.tokens[state.cursor - 1].form.is_plain(JaForm::Terminal)
        && input.tokens[state.cursor - 2].is_surface(pos::CASE_PARTICLE, "が")
}

fn is_te_iru_na(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    p.sole_na()
        && input.ctx.next.is_final_or_symbol()
        && state.cursor > 0
        && input.tokens[state.cursor - 1].is(pos::VERB_NON_INDEPENDENT)
        && input.tokens[state.cursor - 1].lemma.as_ref() == "居る"
        && input.content.last().is_some_and(|head| {
            head.is(pos::VERB)
                && (speaker_or_outsider_acts(p)
                    || !semantic_class::has_sym(head.lemma.sym(), SemClass::PcIsTeIruNa))
        })
}

fn is_humble_receive_na(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    p.sole_na()
        && input.ctx.next.is_final_or_symbol()
        && is_humble_self_clause(&state.stem, state.tense.source(), state.polarity)
        && speaker_or_outsider_acts(p)
}

fn speaker_or_outsider_acts(p: &FinalParticleProbe) -> bool {
    let before = &p.input.ctx.before;
    before.first_person_subject() || before.third_person_topic()
}

fn is_aru_na(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    p.sole_na()
        && input.ctx.next.is_final_or_symbol()
        && state.cursor > 0
        && input.tokens[state.cursor - 1].is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
}

fn is_potential_na(p: &FinalParticleProbe) -> bool {
    p.state.stem.outer_is_potential()
}

fn is_te_shimau_na(p: &FinalParticleProbe) -> bool {
    let (state, input) = (p.state, p.input);
    p.sole_na()
        && !input.ctx.next.punct.is_exclaim_punct
        && state.cursor > 0
        && input.tokens[state.cursor - 1].is_lemma(pos::VERB_NON_INDEPENDENT, "仕舞う")
}

fn is_descriptive_stem(p: &FinalParticleProbe) -> bool {
    p.state.stem.kind == PredKind::Descriptive && !p.prohibitive_cue()
}

fn is_contracted_ri_na(p: &FinalParticleProbe) -> bool {
    p.input.tokens[p.state.cursor].is_lemma(pos::FINAL_PARTICLE, "な")
        && p.previous_or_head().is_some_and(|verb| verb.form.variant == FormVariant::Hatsuonbin)
}

fn kureru_statement_mood(state: &ChainState, input: &ChainInput<'_>, consumed: usize) -> Option<FrameEnding> {
    if state.cursor == 0
        || consumed != 1
        || state.polite
        || state.tense.source() != Tense::NonPast
        || state.polarity != Polarity::Affirmative
        || !state.stem.outer_is_benefactive()
        || input.ctx.next.is_question_punct()
    {
        return None;
    }
    let kureru = &input.tokens[state.cursor - 1];
    let plain = kureru.form.is_plain(JaForm::Terminal) || kureru.form.is_plain(JaForm::Adnominal);
    if !(kureru.is(pos::VERB_NON_INDEPENDENT) && kureru.lemma.as_ref() == "呉れる" && plain) {
        return None;
    }
    let particle = &input.tokens[state.cursor];
    match particle.lemma.as_ref() {
        _ if semantic_class::has_exact_lemma(particle, SemClass::FinalGuessWillLemma) => {
            Some(FrameEnding::GUESS_WILL_FINAL)
        }
        "ぜ" => Some(FrameEnding::EXCLAMATIVE),
        _ => None,
    }
}

fn is_rough_question_tail(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let [ka, yo] = &input.tokens[state.cursor..] else {
        return false;
    };
    let previous = last_token_before(input, state.cursor);
    let nominalized = previous
        .is_some_and(|t| semantic_class::has_exact_lemma(t, SemClass::FinalNominalizerLemma));
    let quotative_iu = previous
        .is_some_and(|t| t.lemma.as_ref() == "言う" && t.conjugation_type.is(ctype::GODAN));
    !state.polite
        && !nominalized
        && !quotative_iu
        && ka.is_lemma(pos::FINAL_PARTICLE, "か")
        && yo.is_lemma(pos::FINAL_PARTICLE, "よ")
        && ![ka, yo].iter().any(|t| t.has_wave_dash())
}

fn is_te_miseru(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT) && token.lemma.as_ref() == "見せる"
}

fn is_benefactive_aux_verb(token: &Token) -> bool {
    token.is_give_benefactive_aux() || token.is_lemma(pos::VERB_NON_INDEPENDENT, "呉れる")
}

fn adjust_volitional_propositive(m: &FinalMoodProbe, mood: FrameEnding) -> FrameEnding {
    let (state, input) = (m.state, m.input);
    let volitional_head = if state.cursor == 0 {
        input.head_is_verb() && input.head_cform().is_some_and(|form| form.is(JaForm::Volitional))
    } else {
        let previous = &input.tokens[state.cursor - 1];
        previous.form.is(JaForm::Volitional)
            && (previous.is(pos::VERB) && !is_te_miseru(previous)
                || previous.is(pos::AUX_VERB)
                    && !semantic_class::has_exact_lemma(previous, SemClass::FinalCopulaPoliteLemma))
    };
    let guesses = input.tokens[..state.cursor].last().or(input.content.last()).is_some_and(|verb| {
        verb.lemma_base() == "有る"
            || input.tokens[state.cursor].lemma.as_ref() == "な"
                && verb.lemma_base() != "成る"
                && semantic_class::has(verb.lemma_base(), SemClass::Nonvolitional)
    });
    let zo_after_benefactive = state.cursor > 0
        && input.tokens[state.cursor].lemma.as_ref() == "ぞ"
        && is_benefactive_aux_verb(&input.tokens[state.cursor - 1]);
    let hit = volitional_head
        && !zo_after_benefactive
        && !guesses
        && m.consumed == 1
        && !input.ctx.next.is_question_punct()
        && semantic_class::has_exact_lemma(
            &input.tokens[state.cursor],
            SemClass::FinalVolitionalParticleLemma,
        );
    if hit { FrameEnding::PROPOSITIVE } else { mood }
}

fn gives_promise_particle(m: &FinalMoodProbe) -> bool {
    let (state, input) = (m.state, m.input);
    let lemma = input.tokens[state.cursor].lemma.as_ref();
    (semantic_class::has(lemma, SemClass::FinalPromiseWaYoDeLemma)
        || ((semantic_class::has(lemma, SemClass::FinalPromiseZeSaNeNoLemma)
            || input.tokens[state.cursor].surface.as_ref() == "にゃ")
            && !input.ctx.next.is_question_punct()))
        && (m.consumed == 1
            || (m.consumed == 2
                && lemma == "わ"
                && (input.tokens[state.cursor + 1].is_lemma(pos::FINAL_PARTICLE, "よ")
                    || (input.tokens[state.cursor + 1].is_lemma(pos::FINAL_PARTICLE, "ね")
                        && !input.ctx.next.is_question_punct()))))
}

fn gives_promise_after_give_verb(m: &FinalMoodProbe) -> bool {
    let (state, input) = (m.state, m.input);
    let lemma = input.tokens[state.cursor].lemma.as_ref();
    let give_verb_before = |at: usize| {
        input.tokens[at].is_give_benefactive_aux()
    };
    if state.polite {
        state.cursor > 1
            && input.tokens[state.cursor - 1].is_masu()
            && input.tokens[state.cursor - 1].form.is_plain(JaForm::Terminal)
            && give_verb_before(state.cursor - 2)
            && semantic_class::has(lemma, SemClass::FinalPolitePromiseNeYoWaLemma)
            && !input.ctx.next.is_question_punct()
    } else {
        state.cursor > 0
            && give_verb_before(state.cursor - 1)
            && input.tokens[state.cursor - 1].form.function.ends_clause()
            && (lemma != "の" || input.tokens[state.cursor - 1].form.variant == FormVariant::General)
    }
}

fn adjust_give_promise(m: &FinalMoodProbe, mood: FrameEnding) -> FrameEnding {
    let hit = m.state.cursor > 0
        && gives_promise_particle(m)
        && gives_promise_after_give_verb(m)
        && !m.input.ctx.before.third_person_topic()
        && m.state.stem.outer_is_benefactive()
        && m.state.tense.source() == Tense::NonPast
        && m.state.polarity == Polarity::Affirmative;
    if hit { mood.with_final_shade(FinalShade::GivePromise) } else { mood }
}

fn is_humble_receive_tail(particle: &Token) -> bool {
    semantic_class::has_exact_lemma(particle, SemClass::FinalWaNeYoZoZeSaLemma)
        || semantic_class::has_exact_lemma(particle, SemClass::FinalNeNaSaLemma)
}

fn adjust_humble_receive(m: &FinalMoodProbe, mood: FrameEnding) -> FrameEnding {
    let (state, input) = (m.state, m.input);
    let particles = &input.tokens[state.cursor..state.cursor + m.consumed];
    let closes_clause = state.cursor > 0 && {
        let form = &input.tokens[state.cursor - 1].form;
        form.function.ends_clause() || form.is(JaForm::Volitional)
    };
    let hit = closes_clause
        && is_humble_self_clause(&state.stem, state.tense.source(), state.polarity)
        && !input.ctx.next.is_question_punct()
        && !input.ctx.before.third_person_topic()
        && particles.iter().all(is_humble_receive_tail);
    if hit { FrameEnding::DECLARATIVE.with_final_shade(FinalShade::HumbleVolitional) } else { mood }
}

fn adjust_haeche_zo(m: &FinalMoodProbe, mood: FrameEnding) -> FrameEnding {
    let (state, input) = (m.state, m.input);
    if state.cursor > 0 && m.consumed == 1 && input.tokens[state.cursor].lemma.as_ref() == "ぞ" {
        haeche_zo_copula(mood, None, &input.tokens[state.cursor - 1])
    } else {
        mood
    }
}

fn adjust_kureru_statement(m: &FinalMoodProbe, mood: FrameEnding) -> FrameEnding {
    kureru_statement_mood(m.state, m.input, m.consumed).unwrap_or(mood)
}

fn asks_back_rather_than_forbids(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "てる")
        || ((token.is(pos::VERB) || token.is(pos::VERB_NON_INDEPENDENT))
            && semantic_class::has_sym(token.lemma.sym(), SemClass::PcNaQuestionConfirms))
}

fn ends_in_confirmed_predicate(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input.tokens[..state.cursor]
        .iter()
        .rev()
        .find(|token| {
            !(token.is_ta_aux() || token.is_zu_n() || token.is_lemma(pos::AUX_VERB, "ない"))
        })
        .or(input.content.last())
        .is_some_and(asks_back_rather_than_forbids)
}

fn adjust_confirm_state_na(m: &FinalMoodProbe, mood: FrameEnding) -> FrameEnding {
    let (state, input) = (m.state, m.input);
    let asks_about_state = m.consumed == 1
        && input.tokens[state.cursor].is_surface(pos::FINAL_PARTICLE, "な")
        && !input.tokens[state.cursor].mark.elongated
        && input.ctx.next.is_question_punct()
        && !input.ctx.next.sentence.admiring_before
        && !(FinalParticleProbe { state, input }).degree_before()
        && (state.stem.outer_is_potential() || ends_in_confirmed_predicate(state, input));
    if asks_about_state { FrameEnding::CONFIRM } else { mood }
}

fn particle_proposal(p: &FinalParticleProbe) -> Proposal {
    let FinalParticleProbe { state, input } = *p;
    let preceding_is_verb_terminal = p.preceding_is_verb_terminal();
    let particle_mood = if is_rough_question_tail(state, input) {
        Some((FrameEnding::ASK_NYA, 2))
    } else {
        let after_verb_terminal = preceding_is_verb_terminal && !p.blocks_verb_terminal();
        final_particle_mood(
            p.run_before(),
            &input.tokens[state.cursor..],
            MoodSite::Predicate { after_verb_terminal },
        )
    };
    let Some((mood, consumed)) = particle_mood else {
        return Proposal::NoMatch;
    };
    if state.cursor + consumed != input.tokens.len() {
        return Proposal::fail();
    }
    let probe = FinalMoodProbe { state, input, consumed };
    let mood = MOOD_ADJUSTMENTS.iter().fold(mood, |mood, (_, adjust)| adjust(&probe, mood));
    Proposal::done_note(state, mood, "chain.final_particle", consumed, "FinalParticle")
}

pub fn final_particle_stage_proposal(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    let probe = FinalParticleProbe { state, input };
    match function {
        StageFn::FinalParticleSahenWillNe => try_sahen_will_ne(&probe),
        StageFn::FinalParticleShitsureiNe => try_shitsurei_ne(&probe),
        StageFn::FinalParticleHonorificWonder => try_honorific_wonder(&probe),
        StageFn::FinalParticleSoftCommand => try_soft_command(&probe),
        StageFn::FinalParticleNekoI => try_neko_i(&probe),
        StageFn::FinalParticleRhetoricalKa => try_rhetorical_ka(&probe),
        StageFn::FinalParticleJanTte => try_jan_tte(&probe),
        StageFn::FinalParticleNounClauseBare => try_noun_clause_bare(&probe),
        StageFn::FinalParticleMood => Some(particle_proposal(&probe)),
        _ => None,
    }
}
