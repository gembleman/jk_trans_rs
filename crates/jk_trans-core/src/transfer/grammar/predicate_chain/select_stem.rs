use super::stem::sahen_active_site::PredicateClause;
use jk_trans_lexicon::adverb_verb::{LightVerbStems, light_verb_stems};
use crate::token::{CopulaForm, pos};
use crate::transfer::grammar::nominal_chain::{is_tari_suru_host, tari_suru_adjective_stem};
use super::te_aux::BECOME_GE_DOE;
use crate::transfer::context::facts_native_u11::subject_first_person;
use super::*;

const SURU_LEMMA: &str = "為る";
const NARU_LEMMA: &str = "成る";

#[derive(Clone, Copy)]
pub struct PredicateHead<'t> {
    pub tokens: &'t [Token],
    pub bunsetsu: &'t Bunsetsu,
    pub dictionary: &'t Dictionary,
    pub ctx: &'t crate::transfer::grammar::NeighborContext<'t>,
    pub content_tokens: &'t [Token],
    pub adj_stem: Option<&'t Stem>,
    pub phrase_stem: Option<&'t Stem>,
}

impl<'t> PredicateHead<'t> {
    fn function(&self) -> &'t [Token] {
        self.bunsetsu.function(self.tokens)
    }

    fn content_span(&self) -> (usize, usize) {
        (self.bunsetsu.content.start, self.bunsetsu.content.end)
    }

    pub fn lexical_index(&self) -> Option<usize> {
        let content = self.bunsetsu.content(self.tokens);
        let offset = content.iter().position(|token| !token.is(pos::PREFIX))?;
        Some(self.bunsetsu.content.start + offset)
    }
}

pub struct PredicateStem<'t> {
    pub stem: Stem,
    pub short_causative_passive: Option<ShortCausativePassive>,
    pub long_causative: Option<Stem>,
    pub ki_idiom: Option<KiIdiom>,
    pub has_godan_potential_base: bool,
    pub head_is_potential_like: bool,
    pub head_single_token: Option<&'t Token>,
    pub de_mo_role: Option<DeMoRole>,
}

pub fn select_predicate_stem<'t>(
    head: PredicateHead<'t>,
    unknown: &mut Vec<String>,
) -> Option<PredicateStem<'t>> {
    let PredicateHead { ctx, content_tokens, adj_stem, phrase_stem, .. } = head;
    let short_causative_passive = if phrase_stem.is_some() {
        None
    } else {
        short_causative_passive_stem(head.dictionary, content_tokens, head.function(), ctx)
    };
    let long_causative = match phrase_stem {
        Some(phrase) => ctx.phrase_absorbs_causative.then(|| phrase.clone()),
        None => long_causative_stem(head.dictionary, content_tokens, head.function()),
    };
    let short_stem = short_causative_passive.as_ref().map(|short| &short.stem);
    let stem = lexical_stem(&head, short_stem, unknown)?;
    let stem = kakeru_past_stem(head.dictionary, content_tokens, head.function()).unwrap_or(stem);
    let stem = humble_stem(&stem, content_tokens, head.function()).unwrap_or(stem);
    let adj_become = adj_stem.map(adjective_become_stem);
    let adj_potential =
        adj_become.is_some() && content_tokens.last().is_some_and(is_godan_potential);
    let stem = match &adj_become {
        Some(naru) if adj_potential => potential_stem(naru),
        Some(naru) => become_stem_under_excess_tail(&stem, content_tokens, naru),
        None => stem,
    };
    let de_mo_role = ctx
        .prev
        .previous_de_mo
        .or_else(|| ctx.prev.previous_de_mo_clause.map(|clause| clause.negation_role()));
    let stem = de_mo_stem(content_tokens, de_mo_role, stem);
    let stem = ha_mo_suru_stem(content_tokens, &ctx.prev, stem);
    let stem = tari_suru_stem(&head, stem);
    let stem = adverb_verb_stem(&head, stem);
    let ki_idiom = ki_idiom_of_predicate(head.tokens, head.bunsetsu);
    let stem = ki_idiom_stem(&head, ki_idiom, stem);
    let stem = omoidasu_stem(&head, stem);
    let stem = thing_sensed_stem(&head, stem);
    let stem = hiraku_open_stem(&head, stem);
    let has_godan_potential_base =
        head_has_godan_potential_base(&head, adj_become.is_some(), adj_potential);
    let head_is_potential_like = has_godan_potential_base
        || content_tokens.last().is_some_and(|token| {
            token.surface.as_ref() == "でき" && token.lemma_untagged() == "出来る"
        });
    let head_single_token = match content_tokens {
        [only] => Some(only),
        _ => None,
    };
    let stem = dekiru_potential_stem(head_single_token, stem);
    let stem = copula_stay_stem(&ctx.prev, stem);
    Some(PredicateStem {
        stem,
        short_causative_passive,
        long_causative,
        ki_idiom,
        has_godan_potential_base,
        head_is_potential_like,
        head_single_token,
        de_mo_role,
    })
}

fn lexical_stem(
    head: &PredicateHead<'_>,
    short_causative_passive: Option<&Stem>,
    unknown: &mut Vec<String>,
) -> Option<Stem> {
    let PredicateHead { dictionary, content_tokens, phrase_stem, bunsetsu, ctx, .. } = *head;
    let function = head.function();
    let stem = match (short_causative_passive, phrase_stem) {
        (_, Some(phrase)) => {
            if phrase_takes_potential(phrase, content_tokens) {
                potential_stem(phrase)
            } else {
                phrase.clone()
            }
        }
        (Some(stem), None) => stem.clone(),
        (None, None) => match honorific_dekiru_te_emotion(content_tokens, function, ctx) {
            Some(plain_content) => predicate_stem(dictionary, &plain_content, unknown)?,
            None => match sumimasen_stem(content_tokens, function) {
                Some(stem) => stem,
                None => match sumi_finish_tokens(content_tokens, function) {
                    Some(finish) => predicate_stem(dictionary, &finish, unknown)?,
                    None => match predicate_stem_with_sugi_extension(
                        dictionary,
                        content_tokens,
                        function,
                        unknown,
                        matches!(bunsetsu.own_op(), Some(ConstructionOp::SugiNominal { .. }))
                            && function.first().is_some_and(|token| {
                                token.is_copula(CopulaForm::Polite)
                                    && token.form.is(JaForm::Terminal)
                            }),
                        VoiceTail::of(function),
                        StemRole::Predicate(PredicateClause { ctx, function }),
                    ) {
                        Some(stem) => stem,
                        None => noun_row_compound_stem(dictionary, content_tokens, function)?,
                    },
                },
            },
        },
    };
    Some(stem)
}

pub fn adjective_become_stem(adjective: &Stem) -> Stem {
    let layer = if adjective.korean_kind() == PredKind::Action {
        Layer::new(LayerOp::Become, Join::Text, BECOME_GE_DOE, PredKind::Action)
    } else if adjective.text.ends_with('지') {
        Layer::new(LayerOp::Become, Join::Text, "", PredKind::Action)
    } else {
        Layer::new(LayerOp::Become, Join::A, "지", PredKind::Action)
    };
    Stem::layered_regular(adjective, layer)
}

fn become_stem_under_excess_tail(lexical: &Stem, content_tokens: &[Token], naru: &Stem) -> Stem {
    match content_tokens {
        [_, sugi] if sugi.is_sugi_aux_verb() => stack_layers_onto(lexical, naru.clone()),
        _ => naru.clone(),
    }
}

fn ji_negation_stem(kind: PredKind) -> Stem {
    Stem::new("않", kind).marked(PredOp::Negate(NegKind::Ji))
}

pub fn de_mo_negation_stem(role: DeMoRole) -> Option<Stem> {
    match role {
        DeMoRole::Negative => {
            Some(Stem::new("아니", PredKind::Descriptive).marked(PredOp::Negate(NegKind::Copula)))
        }
        DeMoRole::NegativeDescriptive => Some(ji_negation_stem(PredKind::Descriptive)),
        DeMoRole::NegativeAction => Some(ji_negation_stem(PredKind::Action)),
        DeMoRole::Also | DeMoRole::Existential | DeMoRole::Choice => None,
    }
}

fn de_mo_stem(content_tokens: &[Token], de_mo_role: Option<DeMoRole>, stem: Stem) -> Stem {
    match (content_tokens, de_mo_role) {
        ([only], Some(role)) if only.is_lemma_untagged(pos::ADJECTIVE, "無い") => {
            de_mo_negation_stem(role).unwrap_or(stem)
        }
        ([only], Some(DeMoRole::Also))
            if only.is(pos::VERB) && only.lemma.as_ref() == "有る" =>
        {
            Stem::new("하", PredKind::Descriptive)
        }
        _ => stem,
    }
}

fn ha_mo_suru_stem(
    content_tokens: &[Token],
    prev: &crate::transfer::grammar::PreviousCues<'_>,
    stem: Stem,
) -> Stem {
    match (content_tokens, prev.ha_mo_suru_kind()) {
        ([only], Some(PredKind::Descriptive))
            if only.is_lemma(pos::VERB_NON_INDEPENDENT, SURU_LEMMA) =>
        {
            Stem::new("하", PredKind::Descriptive)
        }
        _ => stem,
    }
}

fn copula_stay_stem(prev: &crate::transfer::grammar::PreviousCues<'_>, stem: Stem) -> Stem {
    if prev.previous_copula_de_stay() { stem.in_copula_stay() } else { stem }
}

fn tari_suru_stem(head: &PredicateHead<'_>, stem: Stem) -> Stem {
    if let [suru, ..] = head.content_tokens
        && suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        && is_tari_suru_host(&head.tokens[head.bunsetsu.content.start..])
        && let Some(tari) = head.ctx.prev.previous_tari_to_head()
        && let Some(adjective) = tari_suru_adjective_stem(head.dictionary, tari)
    {
        stack_layers_without_baked_past(&stem, adjective)
    } else {
        stem
    }
}

fn stack_layers_without_baked_past(stem: &Stem, root: Stem) -> Stem {
    stem.layer_slice()
        .iter()
        .filter(|layer| !(layer.op == LayerOp::Past && layer.korean_only))
        .fold(root, |inner, layer| Stem::layered(&inner, layer.clone()))
}

fn stack_layers_onto(stem: &Stem, root: Stem) -> Stem {
    stem.layer_slice().iter().fold(root, |inner, layer| Stem::layered(&inner, layer.clone()))
}

enum LightVerb {
    Do,
    Become,
}

impl LightVerb {
    fn of(token: &Token) -> Option<Self> {
        if token.is_lemma(pos::VERB, SURU_LEMMA) {
            Some(Self::Do)
        } else if token.is_lemma(pos::VERB, NARU_LEMMA) {
            Some(Self::Become)
        } else {
            None
        }
    }

    fn stem_over(self, stems: LightVerbStems, adverb: &Token) -> Stem {
        match (self, stems.become_stem) {
            (Self::Do, _) => Stem::new(stems.do_stem, PredKind::Action),
            (Self::Become, Some(become_stem)) => Stem::new(become_stem, PredKind::Action)
                .with_source(adverb.lemma_untagged(), LexVia::AdverbBecome),
            (Self::Become, None) => {
                let root = Stem::new(stems.do_stem, PredKind::Action);
                let layer =
                    Layer::new(LayerOp::Become, Join::Text, te_aux::BECOME_GE_DOE, PredKind::Action);
                Stem::layered_regular(&root, layer)
            }
        }
    }
}

pub struct AdverbialBefore<'t> {
    pub index: usize,
    pub token: &'t Token,
}

pub fn adverbial_before<'t>(
    tokens: &'t [Token],
    bunsetsu: &Bunsetsu,
    previous_last: &'t Token,
) -> Option<AdverbialBefore<'t>> {
    let start = bunsetsu.span.start;
    if !(previous_last.is(pos::PARTICLE) || previous_last.is_ni_case_or_copula()) {
        return Some(AdverbialBefore { index: start.saturating_sub(1), token: previous_last });
    }
    let index = start.checked_sub(2)?;
    tokens.get(index).map(|token| AdverbialBefore { index, token })
}

fn adverb_verb_stem(head: &PredicateHead<'_>, stem: Stem) -> Stem {
    let [token] = head.content_tokens else { return stem };
    if head.phrase_stem.is_some() || head.adj_stem.is_some() {
        return stem;
    }
    let Some(light) = LightVerb::of(token) else { return stem };
    let Some(adverb) = head
        .ctx
        .previous_content_last_token
        .and_then(|last| adverbial_before(head.tokens, head.bunsetsu, last))
    else {
        return stem;
    };
    let Some(stems) = light_verb_stems(adverb.token.lemma_untagged()) else { return stem };
    let stems = LightVerbStems {
        become_stem: stems.become_stem.filter(|_| head.ctx.adverb_alone_before),
        ..stems
    };
    stack_layers_onto(&stem, light.stem_over(stems, adverb.token))
}

fn ki_idiom_stem(head: &PredicateHead<'_>, ki_idiom: Option<KiIdiom>, stem: Stem) -> Stem {
    let ki_stem = ki_idiom.and_then(|idiom| {
        let kind = if idiom == KiIdiom::Seem { PredKind::Descriptive } else { PredKind::Action };
        let stem = Stem::from_rule_form(idiom.predicate_dictionary_form(), kind)?;
        let verb = head.content_tokens.first()?;
        Some(if verb.is_lemma(pos::VERB, "出来る") {
            sahen_potential_stem(&stem)
        } else if idiom == KiIdiom::Notice && verb.is_lemma(pos::VERB, "付ける") {
            potential_stem(&stem)
        } else {
            stem
        })
    });
    let stem = match (ki_stem, head.content_tokens) {
        (Some(ki_stem), [_, _nai, _sugiru]) => negate_stem_layered(&ki_stem).with_prefix("너무 "),
        (Some(ki_stem), _) => ki_stem,
        (None, _) => stem,
    };
    ki_tsuku_stem(head.content_tokens, ki_idiom, stem, head.content_span())
}

const SENSE_KOREAN_STEM: &str = "느끼";

fn thing_sensed_stem(head: &PredicateHead<'_>, stem: Stem) -> Stem {
    let voiced = head
        .function()
        .first()
        .is_some_and(|aux| aux.is_passive_aux() || aux.is_causative_aux());
    if stem.text != SENSE_KOREAN_STEM || voiced || !quality_of_thing_is_sensed(head) {
        return stem;
    }
    passive_stem(&stem, false, None, None)
}

fn quality_of_thing_is_sensed(head: &PredicateHead<'_>) -> bool {
    head.ctx.prev.lazy.env_and_index().is_some_and(|(env, predicate)| {
        let Some(quality) = predicate.checked_sub(1) else {
            return false;
        };
        let is_quality = |bunsetsu: &Bunsetsu| {
            bunsetsu.function(env.tokens).is_empty()
                && bunsetsu.content(env.tokens).last().is_some_and(|token| {
                    token.is(pos::ADJECTIVE) && token.has_continuative_surface()
                })
        };
        if !is_quality(&env.segments[quality]) {
            return false;
        }
        for bunsetsu in env.segments[..quality].iter().rev() {
            if bunsetsu.kind == BunsetsuKind::Predicate && !is_quality(bunsetsu) {
                return false;
            }
            let Some(particle) = bunsetsu.function(env.tokens).last() else {
                continue;
            };
            if particle.is_surface(pos::CASE_PARTICLE, "を") {
                return false;
            }
            if particle.is_ga_case_particle() {
                return bunsetsu
                    .content(env.tokens)
                    .last()
                    .is_some_and(|noun| !subject_first_person(noun));
            }
        }
        false
    })
}

fn omoidasu_stem(head: &PredicateHead<'_>, stem: Stem) -> Stem {
    if omoidasu_transitive(head.content_tokens, head.function(), head.ctx.scope.object_before) {
        let recalled = Stem::new("떠올리", PredKind::Action);
        if head.content_tokens.last().is_some_and(is_godan_potential) {
            potential_stem(&recalled)
        } else {
            recalled
        }
    } else {
        stem
    }
}

fn hiraku_open_stem(head: &PredicateHead<'_>, stem: Stem) -> Stem {
    hiraku_stem(head.content_tokens, head.content_span()).unwrap_or(stem)
}

fn head_has_godan_potential_base(
    head: &PredicateHead<'_>,
    adj_become: bool,
    adj_potential: bool,
) -> bool {
    if adj_become {
        return adj_potential;
    }
    match head.phrase_stem {
        Some(phrase) => phrase_takes_potential(phrase, head.content_tokens),
        None => dictionary_head_has_potential_base(head),
    }
}

fn dictionary_head_has_potential_base(head: &PredicateHead<'_>) -> bool {
    let content_tokens = head.content_tokens;
    dasu_potential_compound_stem(head.dictionary, content_tokens).is_some()
        || content_tokens.split_last().is_some_and(|(last, before)| {
            let light_verb_of_noun =
                before.iter().any(|token| token.is(pos::NOUN) || token.is(pos::PREFIX));
            !light_verb_of_noun && has_godan_potential_base(head.dictionary, last)
        })
}

fn dekiru_potential_stem(head_single_token: Option<&Token>, stem: Stem) -> Stem {
    let is_dekiru = head_single_token.is_some_and(|token| token.is_lemma(pos::VERB, "出来る"));
    if is_dekiru && stem.outer_is_potential() {
        stem.marked(PredOp::Potential { sahen: true })
    } else {
        stem
    }
}
