use crate::token::{chai_nai_iru_at, pos};
use crate::transfer::conjecture::{self, conjecture_layer};
use crate::transfer::inflection::Polarity;
use super::super::site::SiteCtx;
use crate::transfer::bunsetsu::construction::is_bare_light_verb;
use super::*;

const RULE_CONJECTURE_AFTER: &str = "chain.conjecture_after";
const RULE_COMPOUND_PARTICLE_TAIL: &str = "chain.compound_particle_tail";
const CONJECTURE_AFTER_SPAN: usize = 3;

struct ConstructionProbe<'a, 'i> {
    input: &'a ChainInput<'i>,
    tokens: &'a [Token],
    stem: &'a Stem,
    move_verb_stem: Option<&'a Stem>,
    head_lemma: &'a str,
}

pub fn construction_plain_stage(
    function: StageFn,
    input: &ChainInput<'_>,
    tokens: &[Token],
    cursor: usize,
    stem: &Stem,
    move_verb_stem: Option<&Stem>,
    head_lemma: &str,
) -> Option<AuxMatch> {
    debug_assert_eq!(cursor, 0, "construction is called only right after the stem");
    let probe = ConstructionProbe { input, tokens, stem, move_verb_stem, head_lemma };
    match function {
        StageFn::ConstructionYamuWoEru => try_yamu_wo_eru(&probe),
        StageFn::ConstructionKotoExistence => try_koto_existence(&probe),
        StageFn::ConstructionNiIkuKuru => try_ni_iku_kuru(&probe),
        StageFn::ConstructionShikaNai => try_shika_nai(&probe),
        StageFn::ConstructionAdjectiveKuHaNai => try_adjective_ku_ha_nai(&probe),
        StageFn::ConstructionPermission => try_permission(&probe),
        StageFn::ConstructionChaiNaiIru => try_chai_nai_iru(&probe),
        StageFn::ConstructionChaiNaiChau => try_chai_nai_chau(&probe),
        StageFn::ConstructionAppearanceNiNaru => try_appearance_ni_naru(&probe),
        StageFn::ConstructionAppearance => try_appearance(&probe),
        _ => None,
    }
}

impl ConstructionProbe<'_, '_> {
    fn chai_nai_stem(&self) -> Stem {
        let ongoing_lemma = self.input.content.last()
            .filter(|head| head.chosen_sense().is_some())
            .map_or(self.head_lemma, Token::lemma_before_choice);
        chai_nai_stem(self.stem, self.head_lemma, ongoing_lemma)
    }

    fn stem_after_te_aux(&self) -> Stem {
        Stem::layered(self.stem, Layer::te_aux(TeAuxKind::Completive))
    }

    fn not_so_much_stem(&self) -> Stem {
        Stem::layered_regular(self.stem, Layer::phrase(Join::Go, "지는 않", PredKind::Descriptive))
    }

    fn starts_with_chau(&self) -> bool {
        self.tokens.first().is_some_and(|token| {
            token.is(pos::AUX_VERB) && semantic_class::has_exact_lemma(token, SemClass::ChauJauLemma)
        })
    }
}

fn try_yamu_wo_eru(p: &ConstructionProbe) -> Option<AuxMatch> {
    let tokens = p.tokens;
    let len = YAMU_WO_ERU_LEN;
    let eru = &tokens[len - 1];
    let next = tokens.get(len);
    if eru.form == CForm::ADNOMINAL_HATSUONBIN {
        return Some(AuxMatch::new(Stem::regular("어쩔 수 없", PredKind::Existence), len, "YamuWoEnai"));
    }
    if next.is_some_and(|token| token.is_lemma(pos::AUX_VERB, "まい")) {
        return Some(AuxMatch::new(
            Stem::regular("어쩔 수 없겠", PredKind::Descriptive),
            len + 1,
            "YamuWoEnaiMai",
        ));
    }
    if next.is_some_and(|token| {
        is_negation_morpheme(token)
            || token.is_masu()
                && tokens.get(len + 1).is_some_and(|zu| zu.is_lemma(pos::AUX_VERB, "ず"))
    }) {
        let new_stem = Stem::regular("어쩔 수 있", PredKind::Existence)
            .marked(PredOp::Potential { sahen: false });
        return Some(AuxMatch::new(new_stem, len, "YamuWoEnai"));
    }
    None
}

fn is_ki_ni_naru(p: &ConstructionProbe) -> bool {
    let Some((env, index)) = p.input.ctx.prev.lazy.env_and_index() else {
        return false;
    };
    let verb_end = env.segments[index].span.start + p.input.content.len();
    matches!(&env.tokens[..verb_end], [.., ki, ni, naru]
        if naru.lemma.as_ref() == "成る"
            && ni.is_surface(pos::CASE_PARTICLE, "に")
            && ki.surface.as_ref() == "気")
}

fn follows_indefinite_thing(p: &ConstructionProbe) -> bool {
    let Some((env, index)) = p.input.ctx.prev.lazy.env_and_index() else {
        return false;
    };
    let previous = index.checked_sub(1).and_then(|previous| env.segments.get(previous));
    previous.is_some_and(|segment| {
        matches!(&env.tokens[segment.span.start..segment.span.end], [nani, ka]
            if nani.lemma.as_ref() == "何" && ka.surface.as_ref() == "か")
    })
}

fn try_koto_existence(p: &ConstructionProbe) -> Option<AuxMatch> {
    let object = p.input.ctx.prev.koto_object_before();
    let thing_gap = !object
        && !p.input.ctx.prev.koto_filled_before()
        && is_bare_light_verb(p.input.content);
    let cues = KotoCues {
        frequent: p.input.ctx.prev.koto_frequency_before(),
        habitual: p.input.ctx.prev.koto_habitual_before(),
        advice: koto_advice_verb(p.input.content, p.stem),
        neg_adverb: p.input.ctx.prev.koto_neg_adverb_before(),
        question: p.input.ctx.next.is_question_punct() || p.input.ctx.next.punct.punct_run_has_question,
        object,
        thing_gap,
        matter: is_ki_ni_naru(p)
            || (follows_indefinite_thing(p) && koto_involuntary(p.input.content, p.stem)),
        sometimes: false,
        host_negated: false,
        involuntary: koto_involuntary(p.input.content, p.stem),
    };
    let Some(len) = match_ni_iku_kuru(p.tokens) else {
        return koto_existence_from(p.tokens, p.stem, cues);
    };
    let go_to_do = go_to_do_stem(p.stem, p.move_verb_stem?);
    let koto = koto_existence_from(&p.tokens[len..], &go_to_do, cues)?;
    Some(AuxMatch::new(koto.stem, len + koto.consumed, koto.op))
}

fn try_ni_iku_kuru(p: &ConstructionProbe) -> Option<AuxMatch> {
    let len = match_ni_iku_kuru(p.tokens)?;
    let move_stem = p.move_verb_stem?;
    if let Some(round_trip_len) = match_itte_kuru_after_ni(p.tokens, len) {
        let round_trip = Stem::new("다녀오", PredKind::Action);
        return Some(AuxMatch::new(
            go_to_do_stem(p.stem, &round_trip),
            round_trip_len,
            "GoToDoReturn",
        ));
    }
    Some(AuxMatch::new(go_to_do_stem(p.stem, move_stem), len, "GoToDo"))
}

fn try_shika_nai(p: &ConstructionProbe) -> Option<AuxMatch> {
    shika_nai_from(p.tokens, p.stem)
}

fn try_adjective_ku_ha_nai(p: &ConstructionProbe) -> Option<AuxMatch> {
    let (len, has_appearance) = match_adjective_ku_ha_nai(p.tokens)?;
    let negated = p.not_so_much_stem();
    if has_appearance {
        let new_stem = Stem::layered_regular(&negated, seems_layer(Join::Eu)).inherit_source(&negated);
        return Some(AuxMatch::new(new_stem, len, "AdjectiveKuHaNaiAppearance"));
    }
    Some(AuxMatch::new(negated, len, "AdjectiveKuHaNai"))
}

fn try_permission(p: &ConstructionProbe) -> Option<AuxMatch> {
    let tokens = p.tokens;
    let len = seq_prefix(tokens, PERMISSION)?;
    if tokens[len - 1].form.fuses_ba() || is_third_token_kamau_plain_irrealis(tokens) {
        return None;
    }
    let new_stem = Stem::layered(p.stem, Layer::permission());
    let kamaimasen_polite = len == 3
        && tokens[2].lemma.as_ref() == "構う"
        && tokens.get(3).is_some_and(|t| t.is_masu() && t.form.is(JaForm::Irrealis))
        && tokens
            .get(4)
            .is_some_and(|t| {
                t.is_lemma(pos::AUX_VERB, "ず") && semantic_class::has_sym(t.surface.sym(), SemClass::NuNAuxSurface)
            });
    if kamaimasen_polite {
        return Some(AuxMatch::new(new_stem, 5, "PermissionPolite"));
    }
    Some(AuxMatch::new(new_stem, len, "Permission"))
}

fn try_chai_nai_iru(p: &ConstructionProbe) -> Option<AuxMatch> {
    chai_nai_iru_at(p.tokens, 0).then(|| AuxMatch::new(p.chai_nai_stem(), 3, "ChaiNai"))
}

fn try_chai_nai_chau(p: &ConstructionProbe) -> Option<AuxMatch> {
    if let [chai, nai, ..] = p.tokens
        && chai.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(chai, SemClass::ChauJauLemma)
        && chai.form.is_plain(JaForm::Continuative)
        && nai.is_nai_adjective()
        && nai.form.is_plain(JaForm::Terminal)
        && nai.has_nai_spelling()
    {
        return Some(AuxMatch::new(p.chai_nai_stem(), 2, "ChaiNai"));
    }
    None
}

fn try_appearance_ni_naru(p: &ConstructionProbe) -> Option<AuxMatch> {
    if let Some((new_stem, consumed)) = appearance_ni_naru(p.tokens, p.stem) {
        return Some(AuxMatch::new(new_stem, consumed, "AppearanceNiNaru"));
    }
    if p.starts_with_chau()
        && let Some((new_stem, consumed)) = appearance_ni_naru(&p.tokens[1..], &p.stem_after_te_aux())
    {
        return Some(AuxMatch::new(new_stem, consumed + 1, "AppearanceNiNaru"));
    }
    None
}

fn try_appearance(p: &ConstructionProbe) -> Option<AuxMatch> {
    let after_te_aux;
    let (prefix_len, base) = if p.starts_with_chau() {
        after_te_aux = p.stem_after_te_aux();
        (1, &after_te_aux)
    } else {
        (0, p.stem)
    };
    let len = seq_prefix(&p.tokens[prefix_len..], APPEARANCE)?;
    let new_stem =
        Stem::layered_regular(base, appearance_sou_layer(base, Join::Eu)).inherit_source(base);
    Some(AuxMatch::new(new_stem, prefix_len + len, "Appearance"))
}

pub(in super::super) fn conjecture_after(ctx: SiteCtx<'_, '_>) -> Proposal {
    let state = ctx.state;
    let base = state.baked_tensed_stem();
    let unsure = Stem::layered(&base, conjecture_layer(conjecture::named::UNSURE_KAMO))
        .lexical_negated(KNOW_LEMMA);
    let edits = vec![
        Edit::Polarity(Polarity::Affirmative),
        Edit::Tense(Tense::NonPast),
        Edit::Stem(unsure),
        Edit::Other(RULE_CONJECTURE_AFTER),
        Edit::HeadIsPotentialLike(false),
    ];
    Proposal::apply(state, ctx.input, CONJECTURE_AFTER_SPAN, edits, "ConjectureAfter")
}

pub(in super::super) fn compound_particle_tail(ctx: SiteCtx<'_, '_>) -> Proposal {
    let Some(ConstructionMatch { op: ConstructionOp::CompoundTail(ending), tail, .. }) = ctx.input.construction
    else {
        return Proposal::NoMatch;
    };
    let state = ctx.state;
    let end = tail.end.checked_sub(tail.start).and_then(|consumed| state.cursor.checked_add(consumed));
    match end {
        Some(end) if end == ctx.input.tokens.len() => Proposal::Done(
            state.stem.clone(),
            state.inflection(*ending, RULE_COMPOUND_PARTICLE_TAIL),
            vec![Note::new(state.cursor, end, "CompoundParticleTail")],
        ),
        _ => Proposal::fail(),
    }
}
