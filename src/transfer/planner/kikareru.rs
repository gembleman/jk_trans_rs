use crate::token::{joined_surface, pos};
use super::*;
use crate::semantic_class::{self, SemClass};
use grammar::KikareruReading as Reading;
use grammar::nominal_chain::ParticleKind;

struct KikareruSite<'a> {
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    verb: &'a Token,
    tail: String,
    before: &'a [Token],
    agent: Option<AgentFound>,
}

#[derive(Default)]
struct AgentView {
    ask: bool,
    start: Option<usize>,
}

fn quote_precedes(before: &[Token], end: usize) -> bool {
    let mut at = end;
    while at > 0
        && (before[at - 1].is(pos::ADVERB)
            || matches!(before[at - 1].surface.as_ref(), "、" | "~" | "〜")
            || semantic_class::has_sym(
                before[at - 1].surface.sym(),
                SemClass::PlanQuoteTailSurface,
            ))
    {
        at -= 1;
    }
    let comma = at < end && before[end - 1].surface.as_ref() == "、";
    at > 0 && {
        let near = &before[at - 1];
        near.is(pos::PARTICLE)
            && (semantic_class::has_sym(near.surface.sym(), SemClass::PlanQuoteParticleSurface)
                || (near.surface.as_ref() == "って" && !comma)
                || (near.surface.as_ref() == "か" && !(at >= 2 && before[at - 2].is(pos::PRONOUN))))
    }
}

fn manner_precedes(before: &[Token], end: usize) -> bool {
    let mut at = end;
    if at > 0
        && before[at - 1].is(pos::PARTICLE)
        && semantic_class::has_sym(
            before[at - 1].surface.sym(),
            SemClass::PlanMannerParticleSurface,
        )
    {
        at -= 1;
    }
    at > 0
        && (semantic_class::has_sym(before[at - 1].surface.sym(), SemClass::PlanMannerAdverbSurface)
            || (before[at - 1].surface.as_ref() == "風" && at >= 2 && before[at - 2].surface.ends_with("な"))
            || (before[at - 1].surface.as_ref() == "の"
                && at >= 2
                && semantic_class::has_sym(
                    before[at - 2].surface.sym(),
                    SemClass::SonnaFamilyAdnominal,
                )))
}

fn info_noun_precedes(before: &[Token]) -> bool {
    let nebori = |token: &Token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::PlanNeboriHoriSurface)
    };
    let mut at = before.len();
    if at > 0 && (before[at - 1].surface.as_ref() == "、" || nebori(&before[at - 1])) {
        at -= 1;
    }
    while at > 0 && nebori(&before[at - 1]) {
        at -= 1;
    }
    for _ in 0..4 {
        let skip = at > 0
            && before[at - 1].is(pos::PARTICLE)
            && semantic_class::has_sym(
                before[at - 1].surface.sym(),
                SemClass::PlanSkipParticleSurface,
            );
        if skip {
            at -= 1;
        }
    }
    if at >= 3 && before[at - 1].surface.as_ref() == "て" && before[at - 2].surface.as_ref() == "つい" {
        at -= 3;
    } else if at >= 1 && before[at - 1].surface.as_ref() == "について" {
        at -= 1;
    }
    let extent = at > 0
        && before[at - 1].surface.as_ref() == "どこ"
        && before.get(at).is_some_and(|particle| {
            particle.is(pos::PARTICLE)
                && semantic_class::has_sym(
                    particle.surface.sym(),
                    SemClass::PlanExtentParticleSurface,
                )
        });
    at > 0
        && semantic_class::has_sym(before[at - 1].surface.sym(), SemClass::PlanInfoNounSurface)
        && !extent
}

fn is_heard_noun(noun: &Token) -> bool {
    noun.surface.ends_with('声')
        || noun.surface.ends_with('音')
        || semantic_class::has_sym(noun.surface.sym(), SemClass::PlanHeardNounSurface)
}

type KikareruStage<Planner> = fn(&Planner, &KikareruSite<'_>, &mut AgentView) -> Option<Reading>;

impl TransferPlanner<'_> {
    const KIKARERU_STAGES: [KikareruStage<Self>; 6] = [
        Self::kikareru_by_agent,
        Self::kikareru_quoted,
        Self::kikareru_manner,
        Self::kikareru_information_noun,
        Self::kikareru_answer_follows,
        Self::kikareru_object_heard,
    ];

    pub(super) fn kikareru_reading(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        agent: Option<AgentFound>,
    ) -> Reading {
        let Some(site) = Self::kikareru_site(tokens, segment, agent) else {
            return Reading::Hear;
        };
        let mut view = AgentView::default();
        for stage in &Self::KIKARERU_STAGES {
            if let Some(reading) = stage(self, &site, &mut view) {
                return reading;
            }
        }
        Reading::Hear
    }

    fn kikareru_site<'a>(
        tokens: &'a [Token],
        segment: &'a Bunsetsu,
        agent: Option<AgentFound>,
    ) -> Option<KikareruSite<'a>> {
        let (content, function) = (segment.content(tokens), segment.function(tokens));
        let [verb] = content else {
            return None;
        };
        if verb.lemma_untagged() != "聞く"
            || !function.first().is_some_and(|aux| aux.is_passive_aux())
        {
            return None;
        }
        let tail = joined_surface(&function[1..]).into_owned();
        let before = &tokens[..segment.span.start];
        Some(KikareruSite { tokens, segment, verb, tail, before, agent })
    }

    fn kikareru_by_agent(&self, site: &KikareruSite<'_>, view: &mut AgentView) -> Option<Reading> {
        let found = site.agent?;
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(chain))) =
            self.state.nodes.get(found.index).map(|node| (&node.origin, node.kind()))
        else {
            return None;
        };
        let tokens = site.tokens;
        let dative = matches!(chain.particles.last(), Some(ParticleKind::Dative { .. }));
        let first = &tokens[span.start];
        view.start = Some(span.start);
        let first_person = first.is(pos::PRONOUN) && first.is_first_person_pronoun();
        let title = tokens[span.start..span.end]
            .iter()
            .rfind(|token| !token.is(pos::PARTICLE))
            .is_some_and(semantic_class::is_honored_title);
        if first_person
            && dative
            && semantic_class::starts_with_class(&site.tail, SemClass::PlanConcessiveTailPrefix)
        {
            return Some(Reading::ActiveAsk);
        }
        if title && dative && site.tail.starts_with("てみ") {
            return Some(Reading::Honorific);
        }
        view.ask = first_person || !dative;
        None
    }

    fn kikareru_quoted(&self, site: &KikareruSite<'_>, view: &mut AgentView) -> Option<Reading> {
        let before = site.before;
        let quoted = quote_precedes(before, before.len()) || view.start.is_some_and(|end| quote_precedes(before, end));
        (site.verb.surface.starts_with('訊') || quoted || self.question_quote_precedes(site.tokens, site.segment))
            .then_some(Reading::Ask)
    }

    fn kikareru_manner(&self, site: &KikareruSite<'_>, _view: &mut AgentView) -> Option<Reading> {
        manner_precedes(site.before, site.before.len()).then_some(Reading::Ask)
    }

    fn kikareru_information_noun(&self, site: &KikareruSite<'_>, _view: &mut AgentView) -> Option<Reading> {
        info_noun_precedes(site.before).then_some(Reading::Ask)
    }

    fn kikareru_answer_follows(&self, site: &KikareruSite<'_>, view: &mut AgentView) -> Option<Reading> {
        let concessive =
            semantic_class::starts_with_class(&site.tail, SemClass::PlanConcessiveTailPrefix);
        let answers = site.tokens[site.segment.span.end..]
            .iter()
            .take(ANSWER_LOOKAHEAD_TOKENS)
            .take_while(|token| !token.is(pos::PERIOD))
            .any(|token| {
                let has_answer_class = |class| {
                    if token.chosen_sense().is_some() {
                        semantic_class::has(token.lemma_before_choice(), class)
                    } else {
                        semantic_class::has_exact_lemma(token, class)
                    }
                };
                has_answer_class(SemClass::PlanAnswerLemma)
                    || (concessive && has_answer_class(SemClass::PlanAnswerConcessiveLemma))
            });
        (answers || view.ask).then_some(Reading::Ask)
    }

    fn kikareru_object_heard(&self, site: &KikareruSite<'_>, _view: &mut AgentView) -> Option<Reading> {
        let tokens = site.tokens;
        let clause = clause_tokens_before(tokens, site.segment.span.start);
        let mut heard_object = false;
        let mut other_object = false;
        for (index, token) in clause.iter().enumerate() {
            if token.is_surface(pos::CASE_PARTICLE, "を") {
                let noun = match index.checked_sub(1).map(|before| &clause[before]) {
                    Some(close) if matches!(close.surface.as_ref(), "≫" | "」" | "』" | "》" | ")") => {
                        index.checked_sub(2).map(|before| &clause[before])
                    }
                    other => other,
                };
                if noun.is_some_and(is_heard_noun) {
                    heard_object = true;
                } else {
                    other_object = true;
                }
            }
        }
        if heard_object {
            return Some(Reading::Overheard);
        }
        (other_object && !tokens.iter().any(is_heard_noun)).then_some(Reading::Ask)
    }
}
