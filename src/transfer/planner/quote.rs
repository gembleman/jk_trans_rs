use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::ja_form::JaForm;
use super::*;
use crate::conjugate::{PassiveForm, PredKind, PredOp, Stem};
use grammar::nominal_chain::{CaseRole, ParticleKind};
use crate::transfer::sentence_idiom::touch_range;

pub(super) struct PendingSay {
    say_start: usize,
    cover_end: usize,
}

const YORI_RULE: &str = "idiom.quote_iu_yori";
const CONTRACTED_YORI: &str = "기보다";

fn is_yori(token: &Token) -> bool {
    token.surface.as_ref() == "より"
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
enum YoriFocus {
    #[strum(serialize = "는")]
    Topic,
    #[strum(serialize = "도")]
    Also,
}

impl YoriFocus {
    fn of(token: &Token) -> Option<Self> {
        if token.is_lemma(pos::BINDING_PARTICLE, "は") {
            Some(Self::Topic)
        } else if token.is_lemma(pos::BINDING_PARTICLE, "も") {
            Some(Self::Also)
        } else {
            None
        }
    }

    fn particle(self) -> ir::Particle {
        match self {
            Self::Topic => ir::Particle::Topic,
            Self::Also => ir::Particle::Also,
        }
    }
}

#[derive(Clone, Copy)]
struct YoriSite {
    previous: usize,
    last: usize,
    cover_end: usize,
    focus: Option<YoriFocus>,
}

fn yori_site(tokens: &[Token], nodes: &[PlanNode], index: usize) -> Option<YoriSite> {
    let (start, _) = touch_range(nodes.get(index)?)?;
    let previous = index.checked_sub(1)?;
    quote_say_of(tokens, &nodes[previous], start)?;
    let yori_at = start + 1;
    if !tokens[start].is_say_verb() || !tokens.get(yori_at).is_some_and(is_yori) {
        return None;
    }
    let focus = tokens.get(yori_at + 1).and_then(YoriFocus::of);
    let cover_end = yori_at + 1 + usize::from(focus.is_some());
    let mut last = index;
    loop {
        let (_, end) = touch_range(nodes.get(last)?)?;
        if end >= cover_end {
            return (end == cover_end).then_some(YoriSite { previous, last, cover_end, focus });
        }
        last += 1;
    }
}

fn contracted_yori_ending(focus: Option<YoriFocus>) -> ir::FrameEnding {
    let mut frames = vec![
        ir::Frame::Quote(ir::QuoteMood::Declarative),
        ir::Frame::Fixed { text: CONTRACTED_YORI, mode: ir::FixedMode::Attach },
    ];
    frames.extend(focus.map(|focus| ir::Frame::Focus(focus.particle())));
    ir::frames_ending(&frames)
}

fn fold_nominal_yori(chain: &mut NominalChainMatch, described: bool, focus: Option<YoriFocus>) -> bool {
    if chain.tail != NominalTail::None
        || !matches!(
            chain.particles.as_slice(),
            [ParticleKind::Comitative]
                | [ParticleKind::QuoteTopic]
                | [ParticleKind::NanteQuote]
                | [ParticleKind::QuoteAdjective]
        )
    {
        return false;
    }
    let Some(word_last) = chain.words.last_mut() else {
        return false;
    };
    let suffix = if described && word_last.korean.ends_with('다') {
        "기보다"
    } else {
        hangul::josa(&word_last.korean, "이라기보다", "라기보다")
    };
    word_last.push_text(suffix);
    if let Some(focus) = focus {
        word_last.push_text(<&str>::from(focus));
    }
    chain.particles.clear();
    true
}

fn quoted_inflection(kind: &mut PlanNodeKind) -> Option<&mut inflection::Inflection> {
    match kind {
        PlanNodeKind::Predicate(chain) => Some(&mut chain.inflection),
        PlanNodeKind::Nominal(chain) => chain.tail.inflection_mut(),
        _ => None,
    }
}

fn fold_inflection_yori(inflection: &mut inflection::Inflection, focus: Option<YoriFocus>) -> bool {
    if !matches!(
        inflection.frames().as_slice(),
        [ir::Frame::Quote(ir::QuoteMood::Declarative)]
    ) {
        return false;
    }
    inflection.replace_ending(contracted_yori_ending(focus));
    true
}

fn is_hearsay_stem(text: &str) -> bool {
    matches!(text, "하" | "듣" | "듣고 싶" | "불리")
}

fn followed_by_question(tokens: &[Token], end: usize) -> bool {
    tokens.get(end).is_some_and(|next| next.is_question_mark())
}

fn ends_in_quote_frame(inflection: &inflection::Inflection) -> bool {
    matches!(inflection.ending.frames.last(), Some(ir::Frame::Quote(_)))
}

fn ends_in_quote_marker(inflection: &inflection::Inflection) -> bool {
    ends_in_quote_frame(inflection)
        || matches!(inflection.ending.frames.last(), Some(ir::Frame::Relation(ir::Rel::And)))
}

fn ends_in_plain_quotative(inflection: &inflection::Inflection) -> bool {
    ends_in_quote_frame(inflection)
        && !inflection
            .ending
            .frames
            .iter()
            .any(|frame| matches!(frame, ir::Frame::Modal(_) | ir::Frame::Relation(_)))
}

fn realizes_quote(kind: &PlanNodeKind) -> bool {
    match kind {
        PlanNodeKind::Predicate(chain) => ends_in_quote_marker(&chain.inflection),
        PlanNodeKind::Nominal(chain) => match &chain.tail {
            NominalTail::None => true,
            NominalTail::Copula(inflection) | NominalTail::Predicate(_, inflection) => {
                ends_in_quote_marker(inflection)
            }
        },
        _ => true,
    }
}

fn nominal_quote_role(chain: &NominalChainMatch) -> Option<CaseRole> {
    match &chain.tail {
        NominalTail::None => match chain.particles.as_slice() {
            [ParticleKind::NanteQuote] => Some(CaseRole::Quote),
            [ParticleKind::QuoteAdjective] => Some(CaseRole::QuoteAdjective),
            _ => None,
        },
        NominalTail::Copula(inflection) | NominalTail::Predicate(_, inflection) => {
            ends_in_plain_quotative(inflection).then_some(CaseRole::Quote)
        }
    }
}

fn quote_role_of(kind: &PlanNodeKind) -> Option<CaseRole> {
    match kind {
        PlanNodeKind::Nominal(chain) => nominal_quote_role(chain),
        PlanNodeKind::Predicate(chain) => {
            ends_in_plain_quotative(&chain.inflection).then_some(CaseRole::Quote)
        }
        PlanNodeKind::QuotedJosa { .. } => Some(CaseRole::Quote),
        _ => None,
    }
}

fn is_manner_to_before(tokens: &[Token], to_at: usize) -> bool {
    to_at
        .checked_sub(1)
        .and_then(|before| tokens.get(before))
        .is_some_and(bunsetsu::is_manner_to_host)
}

fn say_verb_modifies_noun(tokens: &[Token], start: usize) -> bool {
    let auxiliaries = tokens[start + 1..].iter().take_while(|token| token.is(pos::AUX_VERB)).count();
    tokens[start + auxiliaries].form.is_plain(JaForm::Adnominal)
}

fn is_kana_spelled(token: &Token) -> bool {
    token.surface.chars().all(crate::kana::is_kana_char)
}

fn is_kana_adnominal_iu(tokens: &[Token], start: usize) -> bool {
    say_verb_modifies_noun(tokens, start) && is_kana_spelled(&tokens[start])
}

fn quote_host_of(tokens: &[Token], to_at: usize, start: usize) -> grammar::QuoteHost {
    if is_manner_to_before(tokens, to_at) && !is_kana_adnominal_iu(tokens, start) {
        grammar::QuoteHost::MannerAdverb
    } else {
        grammar::QuoteHost::Quoted
    }
}

fn carries_you_ni_quote(tokens: &[Token], previous: &PlanNode) -> bool {
    matches!(previous.kind(), PlanNodeKind::Predicate(chain) if ends_in_quote_frame(&chain.inflection))
        && matches!(tokens, [.., you, ni] if ni.is_da_aux() && you.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様"))
}

pub(super) fn quote_say_of(tokens: &[Token], previous: &PlanNode, start: usize) -> Option<grammar::QuoteSay> {
    if !realizes_quote(previous.kind()) {
        return None;
    }
    say_after_particle(tokens, previous, start)
}

fn say_after_particle(tokens: &[Token], previous: &PlanNode, start: usize) -> Option<grammar::QuoteSay> {
    let (_, end) = touch_range(previous)?;
    if end != start {
        return None;
    }
    let last = &tokens[end - 1];
    let quotes = last.is(pos::PARTICLE) && semantic_class::has_sym(last.surface.sym(), SemClass::ToTteSurface);
    let host = if quotes {
        quote_host_of(tokens, end - 1, start)
    } else if carries_you_ni_quote(&tokens[..end], previous) {
        grammar::QuoteHost::Quoted
    } else {
        return None;
    };
    let kana_spelled = is_kana_spelled(&tokens[start]);
    Some(grammar::QuoteSay { role: quote_role_of(previous.kind()), host, kana_spelled })
}

fn requote_nominal(chain: &mut NominalChainMatch) -> bool {
    if chain.tail != NominalTail::None
        || !matches!(chain.particles.as_slice(), [ParticleKind::Comitative] | [ParticleKind::QuoteTopic])
    {
        return false;
    }
    let Some(last) = chain.words.last_mut() else {
        return false;
    };
    if crate::gloss_shape::is_predicate(&last.korean) {
        last.push_text("고");
        chain.particles.clear();
    } else {
        chain.particles = vec![ParticleKind::NanteQuote];
    }
    true
}

fn merge(nodes: &mut Vec<PlanNode>, from: usize, to: usize, kind: PlanNodeKind, rule_id: &'static str) {
    let (Some((start, _)), Some((_, end))) =
        (touch_range(&nodes[from]), touch_range(&nodes[to - 1]))
    else {
        return;
    };
    let span = NormalizedSpan::new(start, end);
    let merged = PlanNode::plain_over_tokens(span, kind, rule_id, NodeTag::Other);
    nodes.splice(from..to, [merged]);
}

fn idiom_cover_end(tokens: &[Token], start: usize, end: usize) -> Option<usize> {
    if tokens.get(start + 1).is_some_and(is_yori) {
        let focus = tokens.get(start + 2).and_then(YoriFocus::of);
        return Some(start + 2 + usize::from(focus.is_some()));
    }
    if end - start != 1 {
        return None;
    }
    let next = tokens.get(end)?;
    (tokens[start].form.is(JaForm::Adnominal) && semantic_class::has_sym(next.surface.sym(), SemClass::MonoFormalNounSurface))
        .then_some(end + 1)
}

impl TransferPlanner<'_> {
    pub(super) fn settle_quote(
        &mut self,
        tokens: &[Token],
        from: usize,
        planned_to: usize,
        pending: &mut Vec<PendingSay>,
    ) {
        for index in from..self.state.nodes.len() {
            let Some((start, end)) = touch_range(&self.state.nodes[index]) else {
                continue;
            };
            if !tokens[start].is_say_verb() {
                continue;
            }
            if let Some(cover_end) = idiom_cover_end(tokens, start, end) {
                pending.push(PendingSay { say_start: start, cover_end });
            } else {
                self.say_idiom(tokens, index);
            }
        }
        let mut waiting = Vec::new();
        for say in std::mem::take(pending) {
            if say.cover_end > planned_to {
                waiting.push(say);
            } else if let Some(index) = self
                .state
                .nodes
                .iter()
                .rposition(|node| {
                    touch_range(node).is_some_and(|(start, _)| start == say.say_start)
                })
                && !self.te_kara_to_iu_mono(tokens, index)
                && !self.yori(tokens, index)
            {
                self.say_idiom(tokens, index);
            }
        }
        *pending = waiting;
    }

    fn wondered_noun_clause(&mut self, tokens: &[Token], index: usize, (start, end): (usize, usize)) -> bool {
        if end - start != 1 || !tokens[start].is_surface(pos::VERB, "いう") {
            return false;
        }
        let trails_off = tokens.get(end).is_none_or(|next| next.is(pos::PERIOD))
            && tokens[start - 1].is_surface(pos::ADVERBIAL_PARTICLE, "って");
        let before_noun = matches!(
            self.state.nodes[index].kind(),
            PlanNodeKind::Predicate(chain) if chain.inflection.is_plain_adnominal()
        );
        if !trails_off && !before_noun {
            return false;
        }
        let Some(inflection) = quoted_inflection(self.state.nodes[index - 1].kind_mut()) else {
            return false;
        };
        let [wondered @ .., ir::Frame::Quote(ir::QuoteMood::Declarative)] = inflection.ending.frames else {
            return false;
        };
        if !matches!(wondered.last(), Some(ir::Frame::Modal(ir::ModalKind::Wonder))) {
            return false;
        }
        let thought = ir::frames_ending(wondered).keep_marks(inflection.ending);
        inflection.replace_ending(thought);
        self.state.nodes[index].rewrite(PlanNodeKind::word("하는"), "idiom.wonder_iu", NodeTag::Other);
        self.state.nodes[index].effect = NodeEffect::Plain;
        true
    }

    fn said_cause_noun_clause(&mut self, tokens: &[Token], index: usize, (start, end): (usize, usize)) -> bool {
        let names_noun = end - start == 1
            && tokens[start].form.is(JaForm::Adnominal)
            && tokens
                .get(end)
                .is_some_and(|next| next.is(pos::NOUN) || next.is(pos::NOMINALIZING_PARTICLE));
        if !names_noun || start < 2 || !tokens[start - 2].is_surface(pos::CONJUNCTIVE_PARTICLE, "から") {
            return false;
        }
        let Some(inflection) = quoted_inflection(self.state.nodes[index - 1].kind_mut()) else {
            return false;
        };
        if !inflection.ending.is_same_wording(ir::CAUSE_QUOTE) {
            return false;
        }
        inflection.replace_ending(ir::CAUSE_QUOTE_ADNOMINAL.keep_marks(inflection.ending));
        self.state.nodes[index].rewrite(PlanNodeKind::word(""), "idiom.cause_iu", NodeTag::Other);
        self.state.nodes[index].effect = NodeEffect::CoverageOnly;
        true
    }

    fn say_idiom(&mut self, tokens: &[Token], index: usize) {
        let Some((start, end)) = touch_range(&self.state.nodes[index]) else {
            return;
        };
        let Some(previous) = index.checked_sub(1).and_then(|previous| self.state.nodes.get(previous)) else {
            return;
        };
        if say_after_particle(tokens, previous, start).is_none() {
            return;
        }
        if self.said_cause_noun_clause(tokens, index, (start, end)) {
            return;
        }
        if self.wondered_noun_clause(tokens, index, (start, end)) {
            return;
        }
        if end - start >= 2
            && tokens[start + 1].is(pos::PARTICLE)
            && tokens[start + 1].surface.as_ref() == "か"
            && semantic_class::has_sym(tokens[start].surface.sym(), SemClass::QuoteIuSurface)
            && is_iu_ka_tail(&tokens[start + 2..end])
        {
            self.requote_previous(index);
            let kind = PlanNodeKind::word("할까");
            self.state.nodes[index].rewrite(kind, "idiom.quote_iu_ka", NodeTag::Other);
            self.state.nodes[index].effect = NodeEffect::Plain;
            return;
        }
        if end - start == 3
            && !followed_by_question(tokens, end)
            && tokens[start + 1].is_masu()
            && tokens[start + 2].is(pos::PARTICLE)
            && tokens[start + 2].surface.as_ref() == "か"
            && tokens[start + 1].surface.as_ref() == "ます"
        {
            self.requote_previous(index);
            let kind = PlanNodeKind::word("할까요");
            self.state.nodes[index].rewrite(kind, "idiom.quote_iu_ka", NodeTag::Other);
            self.state.nodes[index].effect = NodeEffect::Plain;
            return;
        }
        if matches!(self.state.nodes[index].kind(), PlanNodeKind::Predicate(chain) if is_hearsay_stem(chain.stem.text.as_str()))
        {
            self.requote_previous(index);
        }
        let say = quote_say_of(tokens, &self.state.nodes[index - 1], start);
        if let Some(say) = say
            && let PlanNodeKind::Predicate(chain) = self.state.nodes[index].kind_mut()
        {
            let past = chain.inflection.tense == inflection::Tense::Past;
            if let Some(stem) = say.role_stem(&chain.stem, past) {
                chain.stem = stem;
                self.state.nodes[index].set_rule("idiom.quote_iu_ha", NodeTag::Other);
                return;
            }
        }
        let ends_sentence = tokens.get(end).is_none_or(|next| next.is(pos::PERIOD))
            && start.checked_sub(1).is_some_and(|at| tokens[at].is_surface(pos::CASE_PARTICLE, "と"))
            && semantic_class::has_sym(tokens[start].surface.sym(), SemClass::IuIwaSurface);
        let passive_iu = end - start == 2 && tokens[start + 1].is_lemma(pos::AUX_VERB, "れる");
        if ends_sentence
            && say.is_some()
            && (end - start == 1 || passive_iu)
            && let PlanNodeKind::Predicate(chain) = self.state.nodes[index].kind_mut()
            && (chain.stem.has_source_lemma(&["言う"]) || passive_iu)
            && chain.inflection.tense == inflection::Tense::NonPast
            && chain.inflection.polarity == inflection::Polarity::Affirmative
            && chain.inflection.is_bare_final()
        {
            let said = Stem::new("하", PredKind::Action);
            chain.stem = if passive_iu {
                said.marked(PredOp::Passive { form: PassiveForm::Eojida, lexical: true })
            } else {
                said
            };
            self.state.nodes[index].set_rule("idiom.quote_iu_hearsay", NodeTag::Other);
            return;
        }
        if let PlanNodeKind::Predicate(chain) = self.state.nodes[index].kind_mut()
            && chain.inflection.tense == inflection::Tense::Past
            && let Some(shape) = say.and_then(|say| say.past_say_shape(&chain.stem))
        {
            let progressive = shape == grammar::SayStemShape::Progressive;
            if progressive
                && chain.inflection.polarity == inflection::Polarity::Affirmative
                && chain.inflection.is_bare_final()
            {
                chain.stem = Stem::regular("했었", PredKind::Existence);
                chain.inflection.tense = inflection::Tense::NonPast;
            } else if progressive && chain.inflection.is_plain_adnominal() {
                chain.stem = Stem::new("하", PredKind::Existence);
            } else {
                chain.stem = Stem::new("하", PredKind::Action);
            }
            self.state.nodes[index].set_rule("idiom.quote_iu_past", NodeTag::Other);
            self.state.nodes[index].effect = NodeEffect::Plain;
        }
    }

    fn requote_previous(&mut self, index: usize) {
        if let Some(PlanNodeKind::Nominal(chain)) = index
            .checked_sub(1)
            .and_then(|previous| self.state.nodes.get_mut(previous))
            .map(PlanNode::kind_mut)
        {
            requote_nominal(chain);
        }
    }

    fn te_kara_to_iu_mono(&mut self, tokens: &[Token], index: usize) -> bool {
        let nodes = &mut self.state.nodes;
        let Some((start, end)) = touch_range(&nodes[index]) else {
            return false;
        };
        if end - start != 1
            || !tokens[start].is_say_verb()
            || !tokens[start].form.is(JaForm::Adnominal)
            || index < 2
            || index + 1 >= nodes.len()
        {
            return false;
        }
        let (Some((to_start, to_end)), Some((_, kara_end)), Some((mono_start, mono_end))) =
            (
                touch_range(&nodes[index - 1]),
                touch_range(&nodes[index - 2]),
                touch_range(&nodes[index + 1]),
            )
        else {
            return false;
        };
        if to_end - to_start != 1
            || to_end != start
            || kara_end != to_start
            || mono_start != end
            || mono_end - mono_start != 1
            || !tokens[to_start].is_surface(pos::CASE_PARTICLE, "と")
            || !semantic_class::has_sym(tokens[mono_start].surface.sym(), SemClass::MonoFormalNounSurface)
            || to_start < 2
            || tokens[to_start - 1].surface.as_ref() != "から"
            || !semantic_class::has_sym(tokens[to_start - 2].surface.sym(), SemClass::TeDeSurface)
        {
            return false;
        }
        let PlanNodeKind::Nominal(mono) = nodes[index + 1].kind() else {
            return false;
        };
        if mono.tail != NominalTail::None || !mono.particles.is_empty() {
            return false;
        }
        merge(nodes, index - 1, index + 2, PlanNodeKind::word("부터는"), "idiom.te_kara_to_iu_mono");
        nodes[index - 1].effect = NodeEffect::AttachToPrevious;
        true
    }

    fn yori(&mut self, tokens: &[Token], index: usize) -> bool {
        let Some(YoriSite { previous, last, cover_end, focus }) =
            yori_site(tokens, &self.state.nodes, index)
        else {
            return false;
        };
        let nodes = &mut self.state.nodes;
        if let Some(inflection) = quoted_inflection(nodes[previous].kind_mut()) {
            if !fold_inflection_yori(inflection, focus) {
                return false;
            }
            let Some((start, _)) = touch_range(&nodes[previous]) else {
                return false;
            };
            let tag = nodes[previous].tag();
            nodes[previous].origin = PlanOrigin::Tokens(NormalizedSpan::new(start, cover_end));
            nodes[previous].set_rule(YORI_RULE, tag);
            nodes.splice(index..=last, []);
            return true;
        }
        let described = touch_range(&nodes[previous])
            .is_some_and(|(start, end)| tokens[start..end].iter().any(|token| token.is(pos::ADJECTIVAL_NOUN)));
        let PlanNodeKind::Nominal(chain) = nodes[previous].kind_mut() else {
            return false;
        };
        if !fold_nominal_yori(chain, described, focus) {
            return false;
        }
        let vacated = PlanNodeKind::Layout(String::new());
        let folded = std::mem::replace(nodes[previous].kind_mut(), vacated);
        merge(nodes, previous, last + 1, folded, YORI_RULE);
        true
    }
}
