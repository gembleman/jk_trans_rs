use super::*;
use crate::conjugate::{LexVia, PredKind, PredOp, Stem};
use crate::semantic_class::{self, SemClass};
use crate::symbol_map::CESSATION_REDUCED_ADVERB;
use crate::token::PosClass;
use crate::transfer::context::is_person_object;
use grammar::nominal_chain::{NominalTail, ParticleKind, is_dative_personal};
use inflection::{InflectionRole, Polarity, Tense};
use ir::{FinalMood, Frame, FrameEnding, Rel};

const SUPPORT_VERB_STEM: &str = "하";
const CESSATION_STEM: &str = "그만하";
const PROHIBIT_RULE: &str = "chain.cessation_prohibit";
const STOP_RULE: &str = "chain.cessation_stop";
const REDUCED_ADVERB_RULE: &str = "chain.cessation_adverb_reduced";
const LEAD_SUPPORT_POS: PosClass = pos::ADVERB.union(pos::CONJUNCTION).union(pos::INTERJECTION);

#[derive(Clone, Copy, Eq, PartialEq)]
enum Cessation {
    Prohibit,
    Stop,
}

impl Cessation {
    fn of(timing_marked: bool) -> Self {
        if timing_marked { Self::Stop } else { Self::Prohibit }
    }

    fn rule_id(self) -> &'static str {
        match self {
            Self::Prohibit => PROHIBIT_RULE,
            Self::Stop => STOP_RULE,
        }
    }

    fn stem(self) -> Stem {
        match self {
            Self::Prohibit => Stem::regular(SUPPORT_VERB_STEM, PredKind::Action),
            Self::Stop => Stem::regular(CESSATION_STEM, PredKind::Action),
        }
    }

    fn ending(self, command: FrameEnding) -> FrameEnding {
        match self {
            Self::Prohibit => FrameEnding::PROHIBITIVE,
            Self::Stop => command,
        }
    }

    fn names_cessation(self) -> bool {
        matches!(self, Self::Stop)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LeadAdverb {
    Timing,
    SpeechAct,
    Event,
}

const LEAD_ADVERB_CLASSES: [(SemClass, LeadAdverb); 3] = [
    (SemClass::CessationTimingAdverb, LeadAdverb::Timing),
    (SemClass::CessationSpeechActAdverb, LeadAdverb::SpeechAct),
    (SemClass::CessationEventAdverb, LeadAdverb::Event),
];

enum Lead {
    Blank,
    Comma,
    Free { timing: bool },
    Event,
    Adjunct,
    Boundary,
    ClauseEnd { sentence: bool },
    Complement,
}

impl TransferPlanner<'_> {
    pub(in super::super) fn prohibit_cessation_request(
        &mut self,
        call: &PredicateCall<'_>,
        emit: &mut ChainEmit,
    ) {
        let head_names_cessation = names_cessation_sense(call.segment.content(call.tokens), &emit.chain.stem);
        let request = self.objectless_cessation_request(call, emit);
        let stop_decided = request.as_ref().is_some_and(|request| request.cessation.names_cessation());
        if let Some(request) = request {
            emit.chain.stem = request.cessation.stem();
            emit.chain.inflection.replace_ending(request.cessation.ending(request.command));
            emit.rule_id = request.cessation.rule_id();
        }
        if head_names_cessation || stop_decided {
            self.reduce_adverbs_restating_cessation(call);
        }
    }

    fn reduce_adverbs_restating_cessation(&mut self, call: &PredicateCall<'_>) {
        for span in call.ctx.prev.lazy.dependent_spans() {
            let Some(reduced) = call.tokens.get(span.start..span.end).and_then(reduced_cessation_adverb) else {
                continue;
            };
            let Some(adverb) = self.state.nodes.iter().rposition(|node| {
                matches!(&node.origin, PlanOrigin::Tokens(origin) if *origin == span)
            }) else {
                continue;
            };
            self.state.nodes[adverb].rewrite(PlanNodeKind::word(reduced), REDUCED_ADVERB_RULE, NodeTag::Other);
        }
    }

    fn objectless_cessation_request(
        &self,
        call: &PredicateCall<'_>,
        emit: &ChainEmit,
    ) -> Option<CessationRequest> {
        let site = cessation_site(call.segment.content(call.tokens))?;
        let command = command_ending(&emit.chain, site.verb)?;
        let eligible = !emit.collocation_hit
            && resolves_to_default_sense(&emit.chain.stem, &site)
            && carries_only_benefactive(&emit.chain.stem)
            && is_bare_request_function(call.segment.function(call.tokens))
            && closes_without_complement(call.tokens, call.segment.span.end);
        if !eligible {
            return None;
        }
        let cessation = self.clause_cessation(call.tokens)?;
        Some(CessationRequest { command, cessation })
    }

    fn clause_cessation(&self, tokens: &[Token]) -> Option<Cessation> {
        let mut comma_follows = false;
        let mut punctuated = false;
        let mut crossed_adjunct = false;
        let mut timing_marked = false;
        for node in self.state.nodes.iter().rev() {
            match lead_of(tokens, node, comma_follows) {
                Lead::Boundary => break,
                Lead::ClauseEnd { sentence } if sentence && !punctuated => return None,
                Lead::ClauseEnd { .. } => break,
                Lead::Complement | Lead::Event => return None,
                Lead::Comma => {
                    comma_follows = true;
                    punctuated = true;
                }
                Lead::Blank => {}
                Lead::Adjunct => crossed_adjunct = true,
                Lead::Free { timing } => {
                    comma_follows = false;
                    timing_marked |= timing && !crossed_adjunct;
                }
            }
        }
        Some(Cessation::of(timing_marked))
    }
}

fn reduced_cessation_adverb(run: &[Token]) -> Option<&'static str> {
    run.iter().find_map(|token| CESSATION_REDUCED_ADVERB.get_sym(token.lemma.text().sym()))
}

struct CessationRequest {
    command: FrameEnding,
    cessation: Cessation,
}

fn is_tail_token(token: &Token) -> bool {
    token.is(pos::PARTICLE) || token.is_ni_case_or_copula() || token.is_de_copula_or_case()
}

fn split_adverbial_tail(covered: &[Token]) -> (&[Token], &[Token]) {
    let content_end = covered.iter().rposition(|token| !is_tail_token(token)).map_or(0, |last| last + 1);
    covered.split_at(content_end)
}

fn is_adverbial_tail(tail: &[Token]) -> bool {
    matches!(tail, [] | [_]) && tail.iter().all(|token| token.is_ni_case_or_copula() || token.is_de_copula_or_case())
}

fn names_class(content: &[Token], class: SemClass) -> bool {
    let in_class = |word: &str| semantic_class::has(word, class);
    let is_split_word = content.len() > 1 && in_class(&joined_surface(content));
    !content.is_empty() && (is_split_word || content.iter().all(|token| in_class(token.lemma_base())))
}

fn lead_adverb(content: &[Token]) -> Option<LeadAdverb> {
    LEAD_ADVERB_CLASSES.into_iter().find(|(class, _)| names_class(content, *class)).map(|(_, role)| role)
}

struct CessationSite<'a> {
    verb: &'a Token,
    aux: Option<&'a Token>,
}

fn verb_site(content: &[Token]) -> Option<CessationSite<'_>> {
    let (verb, rest) = content.split_first()?;
    let aux = match rest {
        [] => None,
        [honorific] if semantic_class::has_base(&honorific.lemma, SemClass::HonorificSuruVerb) => Some(honorific),
        _ => return None,
    };
    verb.is(pos::VERB).then_some(CessationSite { verb, aux })
}

fn cessation_site(content: &[Token]) -> Option<CessationSite<'_>> {
    verb_site(content).filter(|site| semantic_class::has(&site.verb.orth_base, SemClass::CessationWrittenBase))
}

fn command_ending(chain: &PredicateChain, verb: &Token) -> Option<FrameEnding> {
    let inflection = &chain.inflection;
    let independent = inflection.polarity == Polarity::Affirmative
        && inflection.tense == Tense::NonPast
        && matches!(inflection.role, InflectionRole::Plain | InflectionRole::BareCommand);
    let frames = inflection.frames();
    let [Frame::Final(mood)] = frames.as_slice() else {
        return None;
    };
    if !independent {
        return None;
    }
    match mood {
        FinalMood::Request | FinalMood::Imperative => Some(inflection.ending),
        FinalMood::Assertive if verb.form.is(JaForm::Imperative) => Some(FrameEnding::IMPERATIVE),
        _ => None,
    }
}

fn root_stem(stem: &Stem) -> &Stem {
    stem.layer_data().map_or(stem, |data| &*data.root)
}

fn names_cessation_sense(content: &[Token], stem: &Stem) -> bool {
    let Some(source) = root_stem(stem).source.as_ref().filter(|source| source.via == LexVia::Dictionary) else {
        return false;
    };
    let honorific_host = verb_site(content)
        .filter(|site| site.aux.is_some_and(|aux| aux.lemma.as_str() == &*source.lemma));
    let sense_lemma = honorific_host.map_or(&*source.lemma, |site| site.verb.lemma.as_str());
    semantic_class::has(sense_lemma, SemClass::CessationSenseLemma)
}

fn resolves_to_default_sense(stem: &Stem, site: &CessationSite<'_>) -> bool {
    let root = root_stem(stem);
    let sourced_by_verb = |lemma: &str| {
        lemma == site.verb.lemma.as_str() || site.aux.is_some_and(|aux| lemma == aux.lemma.as_str())
    };
    site.verb.lemma.untagged() == site.verb.lemma.as_str()
        && site.verb.mark.lexical_choice().is_none()
        && root.source.as_ref().is_some_and(|source| source.via == LexVia::Dictionary && sourced_by_verb(&source.lemma))
}

fn is_bare_request_function(function: &[Token]) -> bool {
    function.iter().all(|token| {
        token.is(pos::PARTICLE) || semantic_class::has_base(&token.lemma, SemClass::KudasaruGivingVerb)
    })
}

fn closes_without_complement(tokens: &[Token], end: usize) -> bool {
    let Some(after_comma) = tokens.get(end).filter(|token| token.is(pos::COMMA)).map(|_| &tokens[end + 1..]) else {
        return true;
    };
    let length = after_comma
        .iter()
        .take_while(|token| !token.is_sentence_break_mark() && !is_closing_quote_surface(token.surface.as_ref()))
        .count();
    let rest = &after_comma[..length];
    rest.is_empty() || is_support_only(rest) || names_addressee(rest)
}

fn carries_only_benefactive(stem: &Stem) -> bool {
    matches!(stem.layer_ops().as_slice(), [] | [PredOp::Benefactive])
}

fn lead_of(tokens: &[Token], node: &PlanNode, comma_follows: bool) -> Lead {
    let span = match &node.origin {
        PlanOrigin::Tokens(span) => span,
        PlanOrigin::Residual(_) => return Lead::Complement,
    };
    let covered = &tokens[span.start..span.end];
    match node.kind() {
        PlanNodeKind::Layout(_) => Lead::Blank,
        PlanNodeKind::Punctuation { .. } if covered.iter().all(|token| token.is(pos::COMMA)) => Lead::Comma,
        PlanNodeKind::Punctuation { .. } if covered.iter().any(closes_sentence_or_quote) => Lead::Boundary,
        PlanNodeKind::Punctuation { .. } => Lead::Blank,
        PlanNodeKind::StutterStart { .. } | PlanNodeKind::StutterFiller => Lead::Free { timing: false },
        PlanNodeKind::Word { .. } => nominal_lead(covered, None, comma_follows),
        PlanNodeKind::Predicate(chain) => predicate_lead(&chain.inflection),
        PlanNodeKind::Nominal(chain) if chain.tail != NominalTail::None => {
            chain.tail.inflection().map_or(Lead::Complement, predicate_lead)
        }
        PlanNodeKind::Nominal(chain) => nominal_lead(covered, chain.particles.last(), comma_follows),
        _ => Lead::Complement,
    }
}

fn closes_sentence_or_quote(token: &Token) -> bool {
    token.is_sentence_end_mark()
        || is_closing_quote_surface(token.surface.as_ref())
        || semantic_class::has_sym(token.surface.sym(), SemClass::OpeningBracketMark)
}

fn is_support_only(covered: &[Token]) -> bool {
    covered.iter().all(|token| token.is(LEAD_SUPPORT_POS) || token.is(pos::SYMBOL))
}

fn clause_end(inflection: &inflection::Inflection) -> Lead {
    Lead::ClauseEnd { sentence: inflection.final_mood().is_some() }
}

fn predicate_lead(inflection: &inflection::Inflection) -> Lead {
    let frames = inflection.frames();
    match frames.as_slice() {
        [Frame::Final(_)] => clause_end(inflection),
        [Frame::Relation(Rel::Condition | Rel::CondDeclarative | Rel::Counterfactual)] => Lead::Complement,
        [Frame::Relation(_)] => Lead::Adjunct,
        _ => Lead::Complement,
    }
}

fn nominal_lead(covered: &[Token], particle: Option<&ParticleKind>, comma_follows: bool) -> Lead {
    let (content, tail) = split_adverbial_tail(covered);
    let role = lead_adverb(content);
    let timing = role == Some(LeadAdverb::Timing);
    let adverbial = is_support_only(covered)
        || particle == Some(&ParticleKind::Adverbial)
        || (role.is_some() && is_adverbial_tail(tail));
    if adverbial {
        return if role == Some(LeadAdverb::Event) { Lead::Event } else { Lead::Free { timing } };
    }
    let addressed = names_addressee(covered);
    let marked_as_addressee = match particle {
        None => comma_follows,
        Some(ParticleKind::Additive | ParticleKind::AlsoInPerson) => true,
        Some(_) => false,
    };
    if addressed && marked_as_addressee { Lead::Free { timing } } else { Lead::Complement }
}

const ADDRESSEE_TITLE_CLASSES: [SemClass; 3] =
    [SemClass::HonoredFamiliarTitle, SemClass::DattePerson, SemClass::VocativeTitleNoun];

fn is_title_of_addressee(token: &Token) -> bool {
    ADDRESSEE_TITLE_CLASSES.into_iter().any(|class| {
        semantic_class::has_sym(token.surface.sym(), class) || semantic_class::has_base(&token.lemma, class)
    })
}

fn names_addressee(covered: &[Token]) -> bool {
    let content: Vec<&Token> = covered.iter().filter(|token| !token.is(pos::PARTICLE)).collect();
    content.iter().any(|token| is_dative_personal(token) || is_title_of_addressee(token))
        || content.iter().any(|token| {
            token.is(pos::PRONOUN) && !semantic_class::has_sym(token.lemma.sym(), SemClass::NonPersonPronoun)
        })
        || is_person_object(covered)
}
