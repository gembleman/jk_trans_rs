use crate::transfer::layers::StemLayers;
use crate::token::pos;
use crate::ja_form::JaForm;
use super::host::{dictionary_stem, realize_dictionary};
use super::*;
use crate::transfer::inflection::{Inflection, Polarity, Register};
use crate::transfer::sentence_idiom::occupied_span;

const MAX_SURFACE_RUN: usize = 8;

pub(super) struct SurfaceRun {
    text: String,
    spelled: String,
    prefixes: [(usize, usize, usize); MAX_SURFACE_RUN],
    len: usize,
}

impl SurfaceRun {
    pub(super) fn iter(&self) -> impl DoubleEndedIterator<Item = (usize, &str)> + '_ {
        self.prefixes[..self.len].iter().map(move |&(end, bytes, _)| (end, &self.text[..bytes]))
    }

    pub(super) fn iter_spelled(&self) -> impl DoubleEndedIterator<Item = (usize, &str)> + '_ {
        self.prefixes[..self.len].iter().flat_map(move |&(end, bytes, spelled_bytes)| {
            let spelled = (spelled_bytes != bytes).then(|| (end, &self.spelled[..spelled_bytes]));
            std::iter::once((end, &self.text[..bytes])).chain(spelled)
        })
    }
}

fn is_dot_run(token: &Token) -> bool {
    token.surface.chars().all(|c| matches!(c, '…' | '‥' | '⋯' | '.'))
}

fn closes_before_explanation(token: &Token) -> bool {
    token.is_sentence_end_mark() || token.is(pos::BRACKET_CLOSE) || is_dot_run(token)
}

fn separates_explanation(boundary: &[Token]) -> bool {
    let one_comma = matches!(boundary, [comma] if comma.is(pos::COMMA));
    let ellipsis = boundary.iter().all(is_dot_run) && (boundary.len() >= 2
        || boundary
            .iter()
            .any(|token| token.surface.chars().any(|c| c != '.')));
    one_comma || ellipsis
}

fn ends_plain_predicate(last: &Token) -> bool {
    (last.is(pos::VERB) || last.is(pos::ADJECTIVE) || last.is(pos::AUX_VERB))
        && (last.form.is(JaForm::Terminal) || last.form.is(JaForm::Adnominal))
        && !(last.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(last, SemClass::PoliteCopulaLemma))
}

struct HostBeforeMarks {
    node: usize,
    end: usize,
}

impl TransferPlanner<'_> {
    fn host_before_marks(&self, tokens: &[Token], tail_start: usize) -> Option<HostBeforeMarks> {
        let mut host_end = tail_start;
        let mut at = self.state.nodes.len();
        while at > 0 {
            let node = &self.state.nodes[at - 1];
            let PlanOrigin::Tokens(span) = &node.origin else {
                return None;
            };
            if span.end != host_end {
                return None;
            }
            if !matches!(node.kind(), PlanNodeKind::Punctuation { .. }) {
                break;
            }
            let comma_or_dots = |at: usize| tokens[at].is(pos::COMMA) || is_dot_run(&tokens[at]);
            if !(span.start..span.end).all(comma_or_dots) {
                return None;
            }
            host_end = span.start;
            at -= 1;
        }
        if at == 0 || at == self.state.nodes.len() {
            return None;
        }
        Some(HostBeforeMarks { node: at - 1, end: host_end })
    }

    fn detached_predicate_node(&self, tokens: &[Token], segment: &Bunsetsu) -> Option<usize> {
        let host = self.host_before_marks(tokens, segment.span.start)?;
        if !separates_explanation(&tokens[host.end..segment.span.start])
            || (host.end..segment.span.end).any(|position| self.line.gap_before(position))
        {
            return None;
        }
        let last = &tokens[host.end.checked_sub(1)?];
        ends_plain_predicate(last).then_some(host.node)
    }

    fn turn_declarative_adnominal(&mut self, node: usize) -> bool {
        let PlanNodeKind::Predicate(chain) = self.state.nodes[node].kind_mut() else {
            return false;
        };
        if !chain.unknown.is_empty()
            || chain.inflection.polite
            || chain.stem.outer_is_gyeot()
            || !chain.inflection.ending.same_shape(crate::transfer::ir::FrameEnding::DECLARATIVE)
        {
            return false;
        }
        chain
            .inflection
            .replace_ending(crate::transfer::ir::FrameEnding::ADNOMINAL);
        true
    }

    pub(super) fn plan_detached_explanation(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        index: &mut usize,
    ) -> bool {
        let Some(inflection) =
            detached_explanation_tail(&tokens[segment.span.start..segment.span.end])
        else {
            return false;
        };
        let end = segment.span.end;
        if end < tokens.len() && !closes_before_explanation(&tokens[end]) {
            return false;
        }
        let Some(host) = self.detached_predicate_node(tokens, segment) else {
            return false;
        };
        if !self.turn_declarative_adnominal(host) {
            return false;
        }
        let mut explanation = NominalChainMatch::fixed("거", "chain.detached_explanation");
        explanation.tail = NominalTail::Copula(inflection);
        self.emit_segment_tagged(
            segment,
            index,
            PlanNodeKind::Nominal(explanation),
            "lex.detached_explanation",
            NodeTag::OrphanComma,
        );
        true
    }
    pub(super) fn surface_run(&self, tokens: &[Token], index: usize) -> SurfaceRun {
        let mut run =
            SurfaceRun { text: String::new(), spelled: String::new(), prefixes: [(0, 0, 0); MAX_SURFACE_RUN], len: 0 };
        let mut spelled_apart = false;
        let run_end = self.line.joined_until(index, tokens.len().min(index + MAX_SURFACE_RUN));
        for (offset, token) in tokens[index..run_end].iter().enumerate() {
            let position = index + offset;
            if offset > 0
                && (self.line.origins().barrier_before(position)
                    || (is_punctuation(token) && !is_small_kana_tail(token)))
            {
                break;
            }
            let spelled = self.line.origins().spelled_surface(tokens, position);
            if !spelled_apart && spelled != token.surface.as_str() {
                spelled_apart = true;
                run.spelled.push_str(&run.text);
            }
            run.text.push_str(&token.surface);
            if spelled_apart {
                run.spelled.push_str(spelled);
            }
            let spelled_bytes = if spelled_apart { run.spelled.len() } else { run.text.len() };
            run.prefixes[run.len] = (position + 1, run.text.len(), spelled_bytes);
            run.len += 1;
        }
        run
    }

    pub(super) fn boundary_at(&self, tokens: &[Token], next: usize) -> bool {
        let Some(token) = tokens.get(next) else {
            return true;
        };
        self.line.gap_before(next)
            || self.line.origins().barrier_before(next)
            || (is_mark_punctuation(token) && !is_small_kana_tail(token))
    }

    pub(super) fn plan_orphan_no(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let host = self.no_host(index)?;
        let stages: [NoStageFn<'_>; 4] = [
            Self::try_no_polite_tail,
            Self::try_no_not_that,
            Self::try_no_dano,
            Self::try_no_noun_adnominal,
        ];
        for stage in stages {
            if let NoStage::Done(done) = stage(self, &host, tokens, index) {
                return done;
            }
        }
        self.absorb_no_particle(&host, tokens, index)
    }

    fn no_host(&self, index: usize) -> Option<NoHost> {
        let at = self.state.nodes.len() - 1;
        let previous = at.checked_sub(1)?;
        if !self.state.nodes[at].is_unknown_word() {
            return None;
        }
        let (_, previous_end) = occupied_span(&self.state.nodes[previous])?;
        if previous_end != index
            || matches!(self.state.nodes[previous].kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_))
            || self.state.nodes[previous].is_unknown_word()
        {
            return None;
        }
        Some(NoHost { at, previous, previous_end })
    }

    fn commit_no(&mut self, host: &NoHost, index: usize, end: usize, rule_id: &'static str) -> usize {
        self.cover(host.at, index, end, rule_id);
        end - index
    }

    fn try_no_polite_tail(&mut self, host: &NoHost, tokens: &[Token], index: usize) -> NoStage {
        let last = host.last(tokens);
        let ends_tte = last.surface.as_ref() == "って" && last.is(pos::AUX_VERB);
        if !ends_polite_no_host(tokens, host) && !ends_tte {
            return NoStage::Pass;
        }
        let tails: &[&[&str]] = if ends_tte { &[&[]] } else { &[&["よ", "ね"], &["ね"], &["よ"], &["わ"], &[]] };
        for tail in tails {
            let end = index + 1 + tail.len();
            let fits = tail.iter().enumerate().all(|(offset, surface)| {
                tokens.get(index + 1 + offset).is_some_and(|t| t.surface.as_ref() == *surface)
            }) && self.line.run_is_joined(index..end);
            if fits && self.boundary_at(tokens, end) {
                return NoStage::Done(Some(self.commit_no(host, index, end, "idiom.no_absorb")));
            }
        }
        NoStage::Done(None)
    }

    fn try_no_not_that(&mut self, host: &NoHost, tokens: &[Token], index: usize) -> NoStage {
        let last = host.last(tokens);
        for (end, surface) in self.surface_run(tokens, index).iter().rev() {
            if semantic_class::has(surface, SemClass::OtailNotThatSurface)
                && self.boundary_at(tokens, end)
            {
                if !self.set_not_that(last, host.previous, surface == "のではありませんか") {
                    return NoStage::Done(None);
                }
                return NoStage::Done(Some(self.commit_no(host, index, end, "idiom.no_dewa_nai")));
            }
        }
        NoStage::Pass
    }

    fn try_no_dano(&mut self, host: &NoHost, tokens: &[Token], index: usize) -> NoStage {
        let last = host.last(tokens);
        if last.is(pos::AUX_VERB) && last.surface.as_ref() == "だ" && last.lemma_base() == "だ" && self.set_dano(host.previous) {
            return NoStage::Done(Some(self.commit_no(host, index, index + 1, "idiom.dano")));
        }
        NoStage::Pass
    }

    fn try_no_noun_adnominal(&mut self, host: &NoHost, tokens: &[Token], index: usize) -> NoStage {
        let last = host.last(tokens);
        if !(last.is(pos::ADNOMINAL) && tokens[index].is(pos::NOMINALIZING_PARTICLE) && matches!(self.state.nodes[host.previous].kind(), PlanNodeKind::Word { .. })) {
            return NoStage::Pass;
        }
        let Some((text, width)) = self.adnominal_no_reading(tokens, index) else {
            return NoStage::Pass;
        };
        self.cover_as(
            host.at,
            index,
            index + width,
            PlanNodeKind::word(text),
            "idiom.noun_no_adnominal",
        );
        NoStage::Done(Some(width))
    }

    fn adnominal_no_reading(&self, tokens: &[Token], index: usize) -> Option<(&'static str, usize)> {
        let particle = tokens
            .get(index + 1)
            .filter(|_| !self.line.gap_before(index + 1))
            .map(|token| token.surface.as_ref());
        match particle {
            Some("は") => Some(("것은", 2)),
            Some("が") => Some(("것이", 2)),
            Some("を") => Some(("것을", 2)),
            Some("も") => Some(("것도", 2)),
            Some("と") => Some(("것과", 2)),
            Some("に") if tokens.get(index + 2).is_some_and(|verb| verb.is(pos::VERB) && verb.lemma_base() == "為る") => {
                Some(("것으로", 2))
            }
            _ if self.boundary_at(tokens, index + 1) => Some(("것", 1)),
            _ => None,
        }
    }

    fn absorb_no_particle(&mut self, host: &NoHost, tokens: &[Token], index: usize) -> Option<usize> {
        let next = tokens.get(index + 1)?;
        if self.line.gap_before(index + 1) || !self.fallback_unknown(next) {
            return None;
        }
        let particle = particle_after_no(tokens, index, next)?;
        let no_ok = tokens[index].is(pos::NOMINALIZING_PARTICLE) || (next.surface.as_ref() == "って" && tokens[index].is(pos::FINAL_PARTICLE));
        if !no_ok || !self.set_noun_clause(host.last(tokens), host.previous, particle) {
            return None;
        }
        Some(self.commit_no(host, index, index + 2, "idiom.noun_no"))
    }

    pub(super) fn cover(&mut self, at: usize, from: usize, to: usize, rule_id: &'static str) {
        self.cover_as(at, from, to, PlanNodeKind::Layout(String::new()), rule_id);
    }

    pub(super) fn cover_as(&mut self, at: usize, from: usize, to: usize, kind: PlanNodeKind, rule_id: &'static str) {
        let node = &mut self.state.nodes[at];
        node.origin = PlanOrigin::Tokens(NormalizedSpan::new(from, to));
        node.rewrite(kind, rule_id, NodeTag::Other);
        node.effect = NodeEffect::Plain;
        self.state.resolve_unknown_at(from);
    }

    fn set_not_that(&mut self, last: &Token, previous: usize, polite: bool) -> bool {
        use crate::transfer::inflection::Tense;
        let ending = crate::transfer::ir::not_that(true, crate::transfer::ir::NotThatEnd::ISNT, false);
        match self.state.nodes[previous].kind_mut() {
            PlanNodeKind::Word { text, .. } => {
                let Some(stem) = dictionary_stem(text, last) else {
                    return false;
                };
                let tail = if polite { "아닌가요" } else { "아닌가" };
                *text = format!("{} 것이 {tail}", crate::transfer::inflection::realize_adnominal(&stem, Tense::NonPast));
                true
            }
            PlanNodeKind::Predicate(chain) => {
                chain.inflection.replace_ending(ending);
                true
            }
            PlanNodeKind::Nominal(chain) if chain.particles.is_empty() => {
                match chain.tail.inflection_mut() {
                    Some(inflection) => {
                        inflection.replace_ending(ending);
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn set_dano(&mut self, previous: usize) -> bool {
        use crate::layer::{Join, Layer};
        use crate::transfer::inflection::{Tense, negate_stem_layered};
        let PlanNodeKind::Predicate(chain) = self.state.nodes[previous].kind_mut() else {
            return false;
        };
        if chain.inflection.rule_id != "chain.bare_copula_tail" {
            return false;
        }
        let stem = if chain.inflection.polarity == Polarity::Negative { negate_stem_layered(&chain.stem) } else { chain.stem.clone() };
        let layer = Layer::phrase(Join::Quote { past: chain.inflection.tense == Tense::Past }, "느니", stem.kind);
        chain.stem = crate::conjugate::Stem::layered(&stem, layer).with_closed();
        chain.inflection.replace_ending(crate::transfer::ir::FrameEnding::ADVERBIAL);
        chain.inflection.polarity = Polarity::Affirmative;
        chain.inflection.tense = Tense::NonPast;
        true
    }

    fn set_noun_clause(&mut self, last: &Token, previous: usize, particle: crate::transfer::ir::Particle) -> bool {
        use crate::transfer::ir;
        match self.state.nodes[previous].kind_mut() {
            PlanNodeKind::Predicate(chain) => {
                if ir::is_not_that(chain.inflection.ending) {
                    return false;
                }
                chain.inflection.replace_ending(ir::noun_clause(particle));
                true
            }
            PlanNodeKind::Nominal(chain) if chain.particles.is_empty() => match &mut chain.tail {
                NominalTail::Copula(inflection) if inflection.polarity == Polarity::Negative => false,
                NominalTail::Copula(inflection) | NominalTail::Predicate(_, inflection) => {
                    inflection.replace_ending(ir::noun_clause(particle));
                    true
                }
                NominalTail::None => false,
            },
            PlanNodeKind::Word { text, .. } => {
                let clause = Inflection::plain(ir::noun_clause(particle), "idiom.noun_no");
                let Some(realized) = realize_dictionary(text, last, &clause, Register::Plain) else {
                    return false;
                };
                *text = realized;
                true
            }
            _ => false,
        }
    }

    pub(super) fn plan_you_ni_tail(&mut self, tokens: &[Token], index: usize) -> bool {
        let tail = match tokens[index].surface.as_ref() {
            "ね" | "な" | "よ" => "해",
            "と" => "하라고",
            _ => return false,
        };
        let at = self.state.nodes.len() - 1;
        if at < 2 || !self.state.nodes[at].is_unknown_word() || !self.boundary_at(tokens, index + 1) {
            return false;
        }
        for node in self.state.nodes[..at].iter().rev() {
            if matches!(node.kind(), PlanNodeKind::Punctuation { text, .. } if text.chars().any(Token::is_sentence_end_char)) {
                break;
            }
            if occupied_span(node).is_some_and(|(s, e)| {
                tokens[s..e]
                    .iter()
                    .any(|t| semantic_class::has_sym(t.surface.sym(), SemClass::OtailSimileSurface))
            }) {
                return false;
            }
        }
        let (you_ni, predicate) = (at - 1, at - 2);
        let Some((you_start, you_end)) = occupied_span(&self.state.nodes[you_ni]) else {
            return false;
        };
        if you_end - you_start != 2
            || tokens[you_start].surface.as_ref() != "よう"
            || !tokens[you_start + 1].is_da_aux()
            || you_end != index
            || !matches!(self.state.nodes[you_ni].kind(), PlanNodeKind::Nominal(_))
        {
            return false;
        }
        let PlanNodeKind::Predicate(chain) = self.state.nodes[predicate].kind() else {
            return false;
        };
        if !chain.inflection.is_plain_adnominal()
            || chain.inflection.tense != crate::transfer::inflection::Tense::NonPast
            || occupied_span(&self.state.nodes[predicate]).map(|(_, e)| e) != Some(you_start)
        {
            return false;
        }
        let mut chain = chain.clone();
        let stem = if chain.inflection.polarity == Polarity::Negative {
            crate::transfer::inflection::negate_stem_layered(&chain.stem)
        } else {
            chain.stem.clone()
        };
        let layer = crate::layer::Layer::phrase(crate::layer::Join::Go, "도록", stem.kind);
        chain.stem = crate::conjugate::Stem::layered(&stem, layer).with_closed();
        chain.inflection.replace_ending(crate::transfer::ir::FrameEnding::ADVERBIAL);
        chain.inflection.polarity = Polarity::Affirmative;
        self.state.nodes[predicate].set_kind(PlanNodeKind::Predicate(chain));
        let vacated = PlanNodeKind::Layout(String::new());
        self.state.nodes[you_ni].rewrite(vacated, "idiom.you_ni", NodeTag::Other);
        let node = &mut self.state.nodes[at];
        node.rewrite(PlanNodeKind::word(tail), "idiom.you_ni_tail", NodeTag::Other);
        node.effect = NodeEffect::Plain;
        self.state.resolve_unknown_at(index);
        true
    }
}

struct NoHost {
    at: usize,
    previous: usize,
    previous_end: usize,
}

impl NoHost {
    fn last<'t>(&self, tokens: &'t [Token]) -> &'t Token {
        &tokens[self.previous_end - 1]
    }
}

enum NoStage {
    Pass,
    Done(Option<usize>),
}

type NoStageFn<'p> = fn(&mut TransferPlanner<'p>, &NoHost, &[Token], usize) -> NoStage;

fn ends_polite_no_host(tokens: &[Token], host: &NoHost) -> bool {
    let last = host.last(tokens);
    let previous_end = host.previous_end;
    let ends_masen = last.surface.as_ref() == "ん"
        && last.lemma_base() == "ず"
        && previous_end >= 2
        && tokens[previous_end - 2].is(pos::AUX_VERB)
        && tokens[previous_end - 2].lemma_base() == "ます";
    let desu_masu = semantic_class::has_base(&last.lemma, SemClass::DesuMasuLemma);
    last.is(pos::AUX_VERB) && (desu_masu || ends_masen)
}

fn particle_after_no(tokens: &[Token], index: usize, next: &Token) -> Option<crate::transfer::ir::Particle> {
    use crate::transfer::ir::Particle;
    Some(match next.surface.as_ref() {
        "は" => Particle::Topic,
        "が" => Particle::Subject,
        "を" => Particle::Object,
        "も" => Particle::Also,
        "と" => Particle::With,
        "って"
            if next.is(pos::PARTICLE)
                && !tokens.get(index + 2).is_some_and(|after| {
                    after.is(pos::VERB)
                        && semantic_class::has(
                            after.lemma_base(),
                            SemClass::OtailQuoteVerbLemma,
                        )
                }) =>
        {
            Particle::Topic
        }
        _ => return None,
    })
}
