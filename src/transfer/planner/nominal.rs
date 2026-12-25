use crate::token::{CType, pos};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::conjugate::{PredKind, Stem};
use crate::transfer::construction::ConstructionOp;
use crate::transfer::context::punct::{DASH_MARKS, ELLIPSIS_MARKS, SENTENCE_END_MARKS_NO_ELLIPSIS};
use crate::transfer::grammar::site::ForceReason;

const COMMUNITY_POSSESSOR: &str = "우리";
const CITY_NOUN: &str = "도시";
const GAMAN_OBLIGATION: &str = "참아야 하다";

pub(super) struct NominalCall<'a> {
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    ctx: &'a NeighborContext<'a>,
    index: &'a mut usize,
    quote_next: grammar::nominal_chain::QuoteNextContext<'a>,
    gaman_follow: Option<grammar::GamanFollow>,
    carry: SegmentCarry,
}

impl TransferPlanner<'_> {
    pub(super) fn dispatch_nominal(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Dispatched {
        let gaman_follow = ctx.gaman.follow;
        if segment.kind != BunsetsuKind::Nominal {
            return Dispatched::declined(SegmentCarry::NONE);
        }
        let spent = ctx.spent_by(segment.kind);
        let ctx = &*spent;
        let mut quote_next = ctx.next.quote_next();
        quote_next.head_attached = segment
            .span
            .end
            .checked_sub(1)
            .is_some_and(|last| self.line.source_touches(last, segment.span.end));
        quote_next.host = ctx.host_before(segment);
        self.record_attempt(CENSUS_NOMINAL, segment, false);
        let mut call = NominalCall {
            tokens,
            segment,
            ctx,
            index,
            quote_next,
            gaman_follow,
            carry: SegmentCarry::NONE,
        };
        if let Some(dispatched) = self.nominal_fixed_stage(&mut call) {
            return dispatched;
        }
        self.clear_fail_reason();
        if let Some(chain) = self.interpret_nominal_head(&call) {
            return self.finish_nominal_chain(call, chain);
        }
        self.note_fail_reason(segment);
        self.fall_back_after_failed_chain(call)
    }

    pub(super) fn try_gaman_follow(&mut self, call: &mut NominalCall<'_>) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        let follow = call.gaman_follow?;
        let particle = segment.function(tokens).first().map_or("", |token| token.surface.as_ref());
        let josa = match particle {
            "なんて" | "なんか" => "",
            "は" => "는",
            "も" => "도",
            "が" => "가",
            _ => "",
        };
        let text = match follow {
            grammar::GamanFollow::Dekiru => format!("참을 수{josa}"),
            grammar::GamanFollow::Verbless => "참아".to_owned(),
        };
        let pending = Some(follow == grammar::GamanFollow::Dekiru);
        self.record_attempt(CENSUS_NOMINAL, segment, true);
        let chain = grammar::nominal_chain::NominalChainMatch::fixed(text, "lex.gaman_p65");
        self.emit_nominal(segment, index, chain);
        Some(Dispatched::done(SegmentCarry::gaman_pending(pending)))
    }

    pub(super) fn try_gaman_noun_copula(&mut self, call: &mut NominalCall<'_>) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if let [gaman] = segment.content(tokens)
            && gaman.surface.as_ref() == "我慢"
            && gaman.is(pos::NOUN)
            && let [copula, rest @ ..] = segment.function(tokens)
            && copula.is_da_or_desu_aux()
            && rest.iter().all(|fin| {
                fin.is(pos::FINAL_PARTICLE)
                    && semantic_class::has_sym(fin.surface.sym(), SemClass::NeYoSurface)
            })
            && ctx.next.is_final_or_symbol()
            && (segment.span.start == 0 || {
                let prev = &tokens[segment.span.start - 1];
                prev.is(pos::SUPPLEMENTARY_SYMBOL) || prev.is(pos::ADVERB) || prev.is(pos::INTERJECTION) || prev.surface.as_ref() == "と"
            })
            && let Some(stem) = Stem::from_rule_form(GAMAN_OBLIGATION, PredKind::Action)
            && let Some(inflection) = grammar::nominal_chain::copula::parse_copula_chain(
                tokens,
                segment.content.end,
                segment,
                call.quote_next,
                false,
                true,
            )
        {
            self.record_attempt(CENSUS_NOMINAL, segment, true);
            let chain = NominalChainMatch::predicate(stem, inflection, "lex.gaman_p65");
            self.emit_nominal(segment, index, chain);
            return Some(Dispatched::DONE);
        }
        None
    }

    pub(super) fn try_sonna_koto(&mut self, call: &mut NominalCall<'_>) -> Option<Dispatched> {
        let segment = call.segment;
        let index = &mut *call.index;
        let role = call.ctx.pair.sonna_koto?;
        self.record_attempt(CENSUS_NOMINAL, segment, true);
        let word = grammar::nominal_chain::sonna_koto_word(role)?;
        let chain = grammar::nominal_chain::NominalChainMatch::fixed(word.text, word.rule);
        self.emit_nominal(segment, index, chain);
        Some(Dispatched::DONE)
    }

    pub(super) fn try_de_mo_nee_fixed(&mut self, call: &mut NominalCall<'_>) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        let chain = grammar::nominal_chain::de_mo_nee_fixed(tokens, segment)?;
        self.record_attempt(CENSUS_NOMINAL, segment, true);
        self.emit_nominal(segment, index, chain);
        Some(Dispatched::DONE)
    }

    fn interpret_nominal_head(&self, call: &NominalCall<'_>) -> Option<NominalChainMatch> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let quote_next = call.quote_next;
        grammar::nominal_chain::interpret_compound_tail_nominal(tokens, segment, self.dictionary, ctx)
            .or_else(|| {
                grammar::nominal_chain::interpret_garu_nominal(tokens, segment, self.dictionary, ctx)
            })
            .or_else(|| {
                grammar::nominal_chain::interpret_buru_nominal(tokens, segment, self.dictionary, ctx)
            })
            .or_else(|| {
                let origins = self.line.origins();
                interpret_nominal_chain(
                    origins,
                    tokens,
                    segment,
                    self.dictionary,
                    quote_next,
                    self.line.register(),
                )
            })
            .or_else(|| {
                grammar::nominal_chain::interpret_possessive_de_yoi(
                    tokens,
                    segment,
                    self.dictionary,
                    ctx,
                )
            })
            .or_else(|| {
                grammar::nominal_chain::interpret_suffix_adjective_nominal(
                    tokens,
                    segment,
                    self.dictionary,
                    ctx,
                )
            })
            .or_else(|| {
                grammar::nominal_chain::interpret_ja_nai_delegate(tokens, segment, self.dictionary, ctx)
            })
    }

    fn finish_nominal_chain(
        &mut self,
        mut call: NominalCall<'_>,
        mut chain: NominalChainMatch,
    ) -> Dispatched {
        if let Some(dispatched) = self.nominal_chain_stage(&mut call, &mut chain) {
            return dispatched;
        }
        let span = call.segment.span.clone();
        self.finish_chain_over(&mut call, &mut chain, span)
    }

    fn finish_chain_over(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
        span: NormalizedSpan,
    ) -> Dispatched {
        self.record_attempt(CENSUS_NOMINAL, call.segment, true);
        self.note_unknown_words(chain, call.segment.span.start);
        self.emit_chain_span(call.index, span, chain);
        Dispatched::done(call.carry)
    }

    fn emit_chain_span(
        &mut self,
        index: &mut usize,
        span: NormalizedSpan,
        chain: &mut NominalChainMatch,
    ) {
        let kind = PlanNodeKind::Nominal(std::mem::take(chain));
        self.emit_span(index, span, kind, ("chain.nominal", NodeTag::ChainNominal));
    }

    pub(super) fn apply_head_roles(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let quote_next = call.quote_next;
        if let Some(role) = ctx.pair.de_mo {
            let applied =
                grammar::nominal_chain::apply_de_mo_role(tokens, segment, chain, role);
            call.carry = call.carry.then(SegmentCarry::de_mo(applied));
        }
        grammar::nominal_chain::apply_everyone_subject(tokens, segment, chain);
        if let Some(role) = ctx.pair.tame_head {
            grammar::nominal_chain::apply_tame_head(
                tokens,
                segment,
                chain,
                role,
                self.dictionary,
                &ctx.next,
            );
        }
        grammar::nominal_chain::apply_tame_clause_host(chain, &ctx.next);
        grammar::nominal_chain::apply_guess_before_noun(tokens, segment, chain, &ctx.next);
        if let Some(idiom) = grammar::nominal_chain::ki_idiom_of_nominal(tokens, segment) {
            grammar::nominal_chain::apply_ki_idiom(chain, idiom);
        }
        grammar::nominal_chain::apply_shikata_ga_nai(tokens, segment, chain);
        grammar::nominal_chain::apply_derived_tail(tokens, segment, chain, quote_next);
        None
    }

    pub(super) fn drop_keizoku_after_zutto(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        if matches!(segment.own_op(), Some(ConstructionOp::Derived(_)))
            && tokens[segment.span.start.saturating_sub(3)..segment.span.start].iter().any(|before| {
                before.is(pos::ADVERB)
                    && (before.lemma.as_ref() == "ずっと"
                        || (before.surface.starts_with('ず') && before.surface.ends_with("っと")))
            })
            && let Some(word) = chain.words.last_mut()
        {
            word.drop_keizoku();
        }
        None
    }

    pub(super) fn try_merge_progressive_into_adverb(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        if matches!(segment.own_op(), Some(ConstructionOp::Derived(_)))
            && matches!(segment.content(tokens), [suru, _] if suru.is(pos::VERB) && suru.lemma.as_ref() == "為る")
            && chain.words.last().is_some_and(|word| word.is_suru_bare_progressive())
            && let Some(node) = self.state.nodes.last()
            && let (
                PlanOrigin::Tokens(previous_span),
                PlanNodeKind::Nominal(previous),
                NodeTag::ChainAdverbial,
            ) = (&node.origin, node.kind(), node.tag())
            && self.line.adjoins(previous_span, &segment.span)
            && tokens[previous_span.end - 1].is(pos::ADVERB)
            && previous.tail == grammar::nominal_chain::NominalTail::None
            && previous.particles.is_empty()
            && let [adverb] = previous.words.as_slice()
            && !adverb.unknown
            && adverb.korean != "계속"
        {
            let merged_start = previous_span.start;
            let adverb_text = adverb.korean.clone();
            if let Some(word) = chain.words.last_mut() {
                let prefix = if word.ppanashi().is_some_and(|(_, keizoku)| keizoku) { "계속 " } else { "" };
                word.set_text(format!("{prefix}{adverb_text}하는 중"));
            }
            self.state.nodes.pop();
            let span = NormalizedSpan::new(merged_start, segment.span.end);
            return Some(self.finish_chain_over(call, chain, span));
        }
        None
    }

    pub(super) fn tokoro_to_degree(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        if let [tokoro] = segment.content(tokens)
            && tokoro.lemma.as_ref() == "所"
            && segment.span.start >= 3
            && tokens[segment.span.start - 1].is_ta_aux()
            && tokens[segment.span.start - 2].is_say_verb()
            && tokens[segment.span.start - 3].is_surface(pos::CASE_PARTICLE, "と")
            && let Some(word) = chain.words.first_mut()
        {
            word.set_text("정도");
        }
        None
    }

    pub(super) fn replace_muda_stem(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        if let [muda] = segment.content(tokens)
            && muda.lemma.as_ref() == "無駄"
            && segment.span.start >= 2
            && tokens[segment.span.start - 1].is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
            && {
                let before = &tokens[segment.span.start - 2];
                before.is(pos::VERB) || before.is(pos::AUX_VERB) || before.is(pos::ADJECTIVE)
            }
            && let grammar::nominal_chain::NominalTail::Predicate(stem, _) = &mut chain.tail
            && stem.has_source_lemma(&["無駄"])
        {
            stem.text = stem.text.replacen("쓸데없", "소용없", 1);
        }
        None
    }

    pub(super) fn complement_before_koshita(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        if matches!(segment.function(tokens), [ni] if ni.is_ni_case_or_copula())
            && chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles.len() == 1
            && ctx.next.kind() == Some(BunsetsuKind::Predicate)
            && ctx.next.content_first_token.is_some_and(|head| head.lemma.as_ref() == "越す")
            && ctx.next.function_first_token.is_some_and(|aux| aux.is_ta_aux())
        {
            chain.particles = vec![grammar::nominal_chain::ParticleKind::Complement];
        }
        None
    }

    pub(super) fn apply_doushi_toka_toori(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        grammar::nominal_chain::apply_doushi(tokens, segment, chain);
        grammar::nominal_chain::apply_toka(tokens, segment, chain, call.quote_next);
        if ctx.pair.toori_head {
            grammar::nominal_chain::apply_toori_head(chain);
        }
        None
    }

    pub(super) fn try_absorb_koto_head(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        if let Some(role) = ctx.pair.koto_head
            && grammar::nominal_chain::apply_koto_head(tokens, segment, chain, role)
        {
            call.carry = call.carry.then(SegmentCarry::koto());
            if grammar::nominal_chain::koto_absorbed_particle(role.form).is_some() {
                let span = NormalizedSpan::new(segment.span.start, role.koto_end);
                return Some(self.finish_chain_over(call, chain, span));
            }
        }
        None
    }

    pub(super) fn try_koto_role(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        if let Some(role) = ctx.pair.koto {
            grammar::nominal_chain::apply_koto(chain, role);
            if role.kind == grammar::nominal_chain::KotoHead::Person
                && grammar::nominal_chain::koto_is_cause_copula(tokens, segment)
                && let Some(merged_start) = self.merge_person_koto_copula(segment, chain)
            {
                let span = NormalizedSpan::new(merged_start, segment.span.end);
                return Some(self.finish_chain_over(call, chain, span));
            }
        }
        None
    }

    pub(super) fn adjust_pair_particles(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let ctx = call.ctx;
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Subject]
            && ctx.pair.object_ga()
        {
            chain.particles = vec![grammar::nominal_chain::ParticleKind::Object];
        }
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Subject]
            && ctx.pair.reported_koto()
        {
            chain.particles = vec![grammar::nominal_chain::ParticleKind::Instrumental];
        }
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && ctx.pair.object_ga()
        {
            chain.particles = vec![grammar::nominal_chain::ParticleKind::Object];
        }
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && ctx.pair.ga_no_subject()
        {
            chain.particles = vec![grammar::nominal_chain::ParticleKind::Subject];
        }
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && matches!(
                chain.particles[..],
                [grammar::nominal_chain::ParticleKind::Instrumental | grammar::nominal_chain::ParticleKind::Locative]
            )
            && ctx.pair.topic_contrast_de()
        {
            chain.particles = vec![grammar::nominal_chain::ParticleKind::LikeText("이고")];
        }
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && let [word] = chain.words.as_mut_slice()
            && !ctx.pair.ga_no_subject()
            && let Some(determiner) = ctx.pair.nani_determiner().or_else(|| ctx.pair.quality_adnominal())
        {
            word.set_text(determiner);
            chain.particles.clear();
        }
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && ctx.pair.modifies_thing_noun()
            && let Some(word) = chain.words.last_mut()
            && let Some(modifier) = grammar::nominal_chain::attributive_thing_gloss(word)
        {
            word.set_text(modifier);
            chain.particles.clear();
        }
        grammar::nominal_chain::attribute_thing_glosses(call.segment.content(call.tokens), chain);
        if ctx.next.kind() == Some(BunsetsuKind::Nominal) {
            grammar::nominal_chain::modify_as_half_done(call.segment.content(call.tokens), chain);
        }
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && (ctx.pair.drop_genitive() || genitive_names_light_verb_object(call.tokens, call.segment))
            && !ctx.pair.ga_no_subject()
            && !chain.words.last().is_some_and(takes_contracted_possessive)
        {
            chain.particles.clear();
        }
        chain.model_kept_genitive = chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && ctx.pair.genitive_kept_by_model();
        chain.spoken_drops_genitive = chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && ctx.pair.genitive_drops_when_spoken();
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && chain.words.last().is_some_and(|word| word.adnominal_gloss)
        {
            chain.particles.clear();
        }
        grammar::nominal_chain::conjugate_adnominal_gloss_before_copula(chain);
        grammar::nominal_chain::drop_adverbial_case_before_genitive(
            call.segment.content(call.tokens),
            chain,
        );
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && chain.particles == [grammar::nominal_chain::ParticleKind::Genitive]
            && is_community_possessor(call.tokens, call.segment)
            && let [word] = chain.words.as_mut_slice()
        {
            let pronoun = &call.tokens[call.segment.content.start];
            word.set_text(
                crate::transfer::humble_pronoun::humble_korean(pronoun, COMMUNITY_POSSESSOR)
                    .unwrap_or(COMMUNITY_POSSESSOR),
            );
            chain.particles.clear();
        }
        if matches!(chain.tail, grammar::nominal_chain::NominalTail::Copula(_))
            && is_city_predicate(call.tokens, call.segment)
            && let Some(word) = chain.words.last_mut()
        {
            word.set_text(CITY_NOUN);
        }
        let distributive = chain.particles == [grammar::nominal_chain::ParticleKind::Each];
        let counts_bare_object = chain.particles.is_empty()
            && ctx.next.kind() == Some(BunsetsuKind::Predicate)
            && counts_concrete_object(call.tokens, call.segment);
        if chain.tail == grammar::nominal_chain::NominalTail::None
            && (distributive || counts_bare_object)
            && let [word] = chain.words.as_mut_slice()
            && let Some(text) = grammar::nominal_chain::counted_object_numeral(
                call.segment.content(call.tokens),
                distributive,
            )
        {
            word.set_text(text);
        }
        None
    }

    pub(super) fn append_vocative_honorific(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        use crate::semantic_class::{self, SemClass};
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let [title] = segment.content(tokens) else {
            return None;
        };
        let bare_title = chain.particles.is_empty()
            && chain.tail == grammar::nominal_chain::NominalTail::None
            && title.is(pos::NOUN)
            && semantic_class::has_base(&title.lemma, SemClass::VocativeTitleNoun);
        let start = segment.span.start;
        let opens_utterance = start == 0
            || tokens[start - 1].is_sentence_break_mark()
            || tokens[start - 1].is_opening_bracket_mark();
        let closes_address = ctx.next.is_comma() || ctx.next.is_terminal_punct();
        if bare_title && opens_utterance && closes_address
            && let Some(word) = chain.words.last_mut()
            && !word.korean.ends_with('님')
        {
            word.push_text("님");
        }
        None
    }

    pub(super) fn prefix_hou_comparative(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let start = segment.content.start;
        if ctx.prev.previous_hou
            && grammar::nominal_chain::is_gradable_head(tokens, start)
            && grammar::nominal_chain::comparative_prefix_applies(tokens, start)
        {
            if let grammar::nominal_chain::NominalTail::Predicate(stem, _) = &mut chain.tail {
                stem.insert_prefix("더 ");
            } else if let Some(word) = chain.words.first_mut() {
                word.insert_text(0, "더 ");
            }
        }
        None
    }

    pub(super) fn try_merge_hou(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let next_is_adjective = if ctx.next.is_comma() {
            ctx.next.next_next_kind == Some(BunsetsuKind::Predicate)
                && ctx
                    .next
                    .next_next_content_first_token
                    .is_some_and(|token| token.is(pos::ADJECTIVE))
        } else {
            ctx.next.kind() == Some(BunsetsuKind::Predicate)
                && ctx.next.content_first_token.is_some_and(|token| token.is(pos::ADJECTIVE))
        };
        let hou = self.apply_hou(tokens, segment, chain, next_is_adjective);
        call.carry = call.carry.then(hou.carry);
        if let Some(merged_start) = hou.value {
            let span = NormalizedSpan::new(merged_start, segment.span.end);
            return Some(self.finish_chain_over(call, chain, span));
        }
        None
    }

    pub(super) fn fix_mae_readings(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        if let [only] = segment.content(tokens)
            && only.is_lemma(pos::NOUN, "前")
            && self.previous_node_is_nominalized(segment)
            && let Some(word) = chain.words.first_mut()
            && word.is_untouched(&["前"])
        {
            word.set_text("전");
        }
        grammar::nominal_chain::apply_number_amari(tokens, segment, chain);
        if let [.., _, amari, only_last] = segment.content(tokens)
            && only_last.is_lemma(pos::NOUN, "前")
            && amari.is_lemma(pos::NOUN, "余り")
            && let Some(word) = chain.words.last_mut()
            && word.is_untouched(&["前"])
        {
            word.set_text("전");
        }
        if let [.., number, only_last] = segment.content(tokens)
            && only_last.is_lemma(pos::NOUN, "前")
            && (number.is(pos::NOUN_NUMERAL)
                || number.is(pos::SUFFIX_NOMINAL_COUNTER)
                || number.is(pos::NOUN_COMMON_COUNTER_CAPABLE))
            && let Some(word) = chain.words.last_mut()
            && word.is_untouched(&["前"])
        {
            word.set_text("전");
        }
        None
    }

    pub(super) fn try_lex_role(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (segment, ctx) = (call.segment, call.ctx);
        let index = &mut *call.index;
        if let Some(role) = ctx.pair.lex_role() {
            if role == grammar::nominal_chain::LexRole::KoreKaraSaki
                && let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(_))) =
                    self.state.nodes.last().map(|node| (&node.origin, node.kind()))
                && span.end == segment.span.start
            {
                let start = span.start;
                self.state.nodes.pop();
                grammar::nominal_chain::apply_lex_role(chain, role);
                self.record_attempt(CENSUS_NOMINAL, segment, true);
                let merged = NormalizedSpan::new(start, segment.span.end);
                self.emit_chain_span(index, merged, chain);
                return Some(Dispatched::done(call.carry));
            }
            grammar::nominal_chain::apply_lex_role(chain, role);
        }
        None
    }

    pub(super) fn try_merge_toori(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        if let Some(role) = ctx.pair.toori {
            let mut merged_start = None;
            let mut applied = false;
            let mut applicable = true;
            let mut head_words = None;
            if matches!(role, grammar::nominal_chain::TooriRole::Demonstrative(_)) {
                match self.state.nodes.last() {
                    Some(PlanNode { origin: PlanOrigin::Tokens(span), .. })
                        if span.end == segment.span.start =>
                    {
                        merged_start = Some(span.start);
                    }
                    _ => applicable = false,
                }
            }
            if matches!(role, grammar::nominal_chain::TooriRole::As)
                && let Some((PlanOrigin::Tokens(span), PlanNodeKind::Nominal(head))) =
                    self.state.nodes.last().map(|node| (&node.origin, node.kind()))
                && span.end == segment.span.start
                && head.particles == [grammar::nominal_chain::ParticleKind::Genitive]
                && segment.content(tokens).len() == 1
            {
                merged_start = Some(span.start);
                head_words = Some(head.words.clone());
            }
            if applicable {
                applied =
                    grammar::nominal_chain::apply_toori(tokens, segment, chain, role);
            }
            if let Some(mut words) = head_words
                && applied
            {
                if let Some(last) = words.last_mut() {
                    last.push_text("대로");
                }
                chain.words = words;
            }
            if let Some(start) = merged_start
                && applied
            {
                self.state.nodes.pop();
                grammar::nominal_chain::drop_toori_compound_particle(tokens, segment, chain);
                let span = NormalizedSpan::new(start, segment.span.end);
                return Some(self.finish_chain_over(call, chain, span));
            }
        }
        None
    }

    pub(super) fn try_join_as_is_to_noun(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        let [as_is] = chain.words.as_slice() else {
            return None;
        };
        if as_is.korean != "대로" || !tokens[..segment.span.start].last()?.is_no_case_particle() {
            return None;
        }
        let node = self.state.nodes.last()?;
        let (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(head)) = (&node.origin, node.kind()) else {
            return None;
        };
        let genitive_only = matches!(head.particles.as_slice(), [] | [grammar::nominal_chain::ParticleKind::Genitive]);
        if span.end != segment.span.start || !genitive_only || head.tail != NominalTail::None {
            return None;
        }
        let start = span.start;
        let mut words = head.words.clone();
        words.last_mut()?.push_text("대로");
        chain.words = words;
        self.state.nodes.pop();
        grammar::nominal_chain::drop_toori_compound_particle(tokens, segment, chain);
        Some(self.finish_chain_over(call, chain, NormalizedSpan::new(start, segment.span.end)))
    }

    pub(super) fn try_absorb_kind_head(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        let [head, place @ ..] = segment.content(tokens) else {
            return None;
        };
        let [.., kind, no] = &tokens[..segment.span.start] else {
            return None;
        };
        let node = self.state.nodes.last()?;
        let (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(modifier)) = (&node.origin, node.kind())
        else {
            return None;
        };
        let genitive_only = matches!(
            modifier.particles.as_slice(),
            [] | [grammar::nominal_chain::ParticleKind::Genitive]
        );
        if !no.is_no_case_particle()
            || span.end != segment.span.start
            || !genitive_only
            || modifier.tail != NominalTail::None
        {
            return None;
        }
        let (modifier_word, [head_word]) = (modifier.words.last()?, chain.words.as_slice()) else {
            return None;
        };
        let (head_korean, place_korean) = match head_word.korean.split_once(' ') {
            Some((head_korean, place_korean)) if !place.is_empty() => (head_korean, Some(place_korean)),
            _ => (head_word.korean.as_ref(), None),
        };
        let restated = grammar::nominal_chain::head_restates_kind(
            kind,
            &modifier_word.korean,
            head,
            head_korean,
        );
        if !restated || place.is_empty() == place_korean.is_some() {
            return None;
        }
        let start = span.start;
        let mut words = modifier.words.clone();
        if let (Some(place_korean), Some(last)) = (place_korean, words.last_mut()) {
            last.korean = format!("{} {place_korean}", last.korean).into();
        }
        chain.words = words;
        self.state.nodes.pop();
        Some(self.finish_chain_over(call, chain, NormalizedSpan::new(start, segment.span.end)))
    }

    pub(super) fn apply_tame_role(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        grammar::nominal_chain::drop_toori_compound_particle(tokens, segment, chain);
        if grammar::nominal_chain::is_tame_bunsetsu(tokens, segment) {
            let bare_final = ctx.next.ends_bare();
            let role = ctx.pair.tame.or_else(|| {
                (segment.function.is_empty() && !bare_final)
                    .then_some(grammar::nominal_chain::TameRole::Cause)
            });
            if let Some(role) = role {
                grammar::nominal_chain::apply_tame(tokens, segment, chain, role);
            }
        } else if let Some(reading) = self.tame_reading_ending_at(segment.span.start) {
            let bare_final = ctx.next.ends_bare();
            grammar::nominal_chain::apply_clause_head(tokens, segment, chain, reading, bare_final);
        }
        None
    }

    pub(super) fn apply_time_topic_adverbial(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let likes_the_time = call.ctx.next.content_first_token.is_some_and(|token| {
            semantic_class::has_sym(token.lemma.sym(), SemClass::TimeLikedPredicate)
        }) && !call
            .tokens
            .get(call.segment.span.end + 1)
            .is_some_and(Token::is_plain_adnominal_da);
        let is_counted_as_existing = matches!(
            call.segment.function(call.tokens),
            [only] if only.is_surface(pos::BINDING_PARTICLE, "も")
        ) && call.ctx.next.content_first_token.is_some_and(|token| {
            semantic_class::has_sym(token.lemma.sym(), SemClass::TimeCountedPredicate)
        });
        let dated_from_now = call.segment.content(call.tokens).last().is_some_and(|token| {
            semantic_class::has_sym(token.lemma.sym(), SemClass::TimeDatedFromNow)
        });
        if is_counted_as_existing && !dated_from_now {
            return None;
        }
        if !dated_from_now && (likes_the_time || call.ctx.next.time_topic_head_measures()) {
            return None;
        }
        let head_is_action = call.ctx.next.time_topic_head_acts();
        let head_is_present = call.ctx.next.time_topic_head_present();
        let head_is_state = call.ctx.next.time_topic_head_states();
        grammar::nominal_chain::apply_time_topic_adverbial(
            call.tokens,
            call.segment,
            chain,
            grammar::nominal_chain::TimeTopicHead {
                is_action: head_is_action,
                is_state: head_is_state,
                is_present: head_is_present,
                keeps_bare: call.ctx.next.time_word_stays_bare(),
            },
        );
        None
    }

    pub(super) fn adnominalize_orphan_copula(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        if ctx.next.follow.orphan_no_follows
            && orphan_copula_host(tokens, segment)
            && let grammar::nominal_chain::NominalTail::Copula(inflection) = &mut chain.tail
            && inflection.is_bare_final()
        {
            inflection.replace_ending(ir::FrameEnding::ADNOMINAL);
        }
        None
    }

    pub(super) fn try_mono_de_na(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if self.absorb_mono_de_na(tokens, segment, chain) {
            self.record_attempt(CENSUS_NOMINAL, segment, true);
            let kind = PlanNodeKind::word("말이야");
            self.emit_segment(segment, index, kind, "lex.mono_de_na");
            return Some(Dispatched::done(call.carry));
        }
        None
    }

    pub(super) fn try_join_previous(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        let grammar::nominal_chain::ChainEffect::JoinPrevious(join) = chain.effect else {
            return None;
        };
        let joined = self.join_previous(tokens, segment, join, chain)?;
        self.record_attempt(CENSUS_NOMINAL, segment, true);
        self.note_unknown_words(chain, segment.span.start);
        if let Joined::AbsorbedFrom(from) = joined {
            if let Some(word) = chain.words.first_mut() {
                word.spaced = true;
            }
            let merged = NormalizedSpan::new(from, segment.span.end);
            self.push_node_tagged(
                PlanOrigin::Tokens(merged.clone()),
                PlanNodeKind::Nominal(std::mem::take(chain)),
                "chain.nominal",
                NodeTag::ChainNominal,
            );
            self.push_interior_gaps(&merged);
        }
        *index = segment.span.end;
        Some(Dispatched::done(call.carry))
    }

    fn fall_back_after_failed_chain(&mut self, call: NominalCall<'_>) -> Dispatched {
        let NominalCall { tokens, segment, ctx, index, carry, .. } = call;
        if segment.merged_from.is_none() {
            let mut ops = (self.options.trace || self.options.compete || self.options.chain_alt).then(Vec::new);
            if let Some(chain) = grammar::predicate_chain::interpret_shaped_de_iru(
                tokens,
                segment,
                self.dictionary,
                ctx,
                ops.as_mut(),
            ) {
                self.record_chain_ops(tokens, segment, ops);
                self.emit_segment(
                    segment,
                    index,
                    PlanNodeKind::Predicate(chain),
                    "chain.shaped_de_iru",
                );
                return Dispatched::done(carry);
            }
        }
        if let Some(originals) = &segment.merged_from {
            trace_merged_retry(MergedRetryPath::Nominal, MergedRetryStep::Enter, segment);
            if let Some(attempt) = self.retry_merged_as_whole(tokens, segment, ctx, index) {
                let step = MergedRetryStep::WholeAdopted;
                trace_merged_retry(MergedRetryPath::Nominal, step, segment);
                return Dispatched::done(carry.then(attempt));
            }
            trace_merged_retry(MergedRetryPath::Nominal, MergedRetryStep::OriginalPieces, segment);
            let merged = self.retry_original_pieces(tokens, segment, originals, ctx, index);
            return Dispatched::done(carry.then(merged));
        }
        Dispatched::declined(carry)
    }

    pub(super) fn retry_lone_ja_nominal(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Dispatched {
        if segment.kind != BunsetsuKind::Nominal || segment.merged_from.is_some() || ctx.suru_passive.is_some() {
            return Dispatched::DECLINED;
        }
        let Some(branch) = lone_ja_branch(tokens, segment, ctx) else {
            return Dispatched::DECLINED;
        };
        let ja_index = segment.function.start;
        let checkpoint = self.checkpoint(*index);
        self.undo_census_attempt(segment, CENSUS_NOMINAL);
        let mut rewritten = tokens.to_vec();
        branch.rewrite(&mut rewritten[ja_index]);
        let dispatched = if branch == LoneJa::NotThat {
            let mut forced = ctx.clone();
            forced.next.site.forced_terminal(ForceReason::Contextual);
            forced.next.follow.force_not_that = true;
            self.dispatch_nominal(&rewritten, segment, &forced, index)
        } else {
            self.dispatch_nominal(&rewritten, segment, ctx, index)
        };
        if dispatched.handled {
            self.note_retry_adopted(tokens, segment, RetryVariant::LoneJa);
            return dispatched;
        }
        self.reject_retry(
            checkpoint,
            index,
            RetryVariant::LoneJa,
            segment,
            Some(Unadopted::NotHandled),
        );
        Dispatched::DECLINED
    }
}

impl TransferPlanner<'_> {
    fn join_previous(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        join: grammar::nominal_chain::Retro,
        chain: &mut NominalChainMatch,
    ) -> Option<Joined> {
        use grammar::nominal_chain::Retro;
        let start = segment.content.start;
        let at = |back: usize| start.checked_sub(back).map(|index| &tokens[index]);
        let is_to = |token: Option<&Token>| token.is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "と"));
        match join {
            Retro::TokoroVol { think_tokens } => {
                self.join_tokoro_vol(segment.span.start, think_tokens);
                None
            }
            Retro::TokoroIng => {
                self.join_tokoro_ing(segment.span.start);
                None
            }
            Retro::TokoroCopula => {
                let joined = self.join_tokoro_copula(segment, chain);
                if !joined {
                    chain.effect = grammar::nominal_chain::ChainEffect::Plain;
                }
                joined.then_some(Joined::IntoPredicate)
            }
            Retro::WakeTte => self
                .absorb_tail(tokens, start.checked_sub(1)?, segment.span.start, false)
                .map(Joined::AbsorbedFrom),
            Retro::WakeTena => self
                .absorb_tail(tokens, start.checked_sub(2)?, segment.span.start, false)
                .map(Joined::AbsorbedFrom),
            Retro::WakeToiu => {
                let from = if is_to(at(2)) {
                    start.checked_sub(2)?
                } else if at(2).is_some_and(is_punctuation) && is_to(at(3)) {
                    start.checked_sub(3)?
                } else {
                    start.checked_sub(1)?
                };
                self.absorb_tail(tokens, from, segment.span.start, true).map(Joined::AbsorbedFrom)
            }
        }
    }

    fn absorb_tail(
        &mut self,
        tokens: &[Token],
        from: usize,
        end: usize,
        keep_interjection: bool,
    ) -> Option<usize> {
        let mut from = from;
        let mut count = self.tail_count(from, end)?;
        if keep_interjection && from + 1 < end {
            let first = &self.state.nodes[self.state.nodes.len() - count..]
                .iter()
                .find(|node| matches!(&node.origin, PlanOrigin::Tokens(span) if span.start == from))?;
            if first.tag() == NodeTag::Urge {
                from = end.checked_sub(1)?;
                count = self.tail_count(from, end)?;
            }
        }
        let keep = self.state.nodes.len() - count;
        for node in &self.state.nodes[keep..] {
            if let PlanOrigin::Tokens(span) = &node.origin {
                for token in &tokens[span.start..span.end] {
                    if token.is(pos::COMMA) {
                        self.state
                            .punct_planned
                            .extend(punct::planned_drops(token.surface.as_ref(), punct::PunctReason::ToiuWake));
                    }
                }
            }
        }
        let dropped_gaps: Vec<_> = self.state.nodes[keep..]
            .iter()
            .filter_map(|node| match &node.origin {
                PlanOrigin::Residual(range) => Some(range.clone()),
                PlanOrigin::Tokens(_) => None,
            })
            .collect();
        for gap in &dropped_gaps {
            self.release_residual(gap);
        }
        self.state.nodes.truncate(keep);
        Some(from)
    }

    fn tail_count(&self, from: usize, end: usize) -> Option<usize> {
        let source_from = (from < self.line.len()).then(|| self.line.source_start(from))?;
        let mut low = end;
        let mut count = 0;
        for node in self.state.nodes.iter().rev() {
            match &node.origin {
                PlanOrigin::Tokens(span) if span.start >= from && span.end <= low => {
                    low = span.start;
                    count += 1;
                }
                PlanOrigin::Residual(range) if range.start >= source_from => count += 1,
                _ => return None,
            }
            if low == from {
                return Some(count);
            }
        }
        None
    }

    fn join_tokoro_vol(&mut self, end: usize, think_tokens: usize) {
        let Some(think_start) = end.checked_sub(think_tokens) else {
            return;
        };
        let count = self.state.nodes.len();
        if count < 2 {
            return;
        }
        let (Some(PlanOrigin::Tokens(think)), Some(PlanOrigin::Tokens(volitional))) = (
            self.state.nodes.last().map(|node| &node.origin),
            count
                .checked_sub(2)
                .and_then(|index| self.state.nodes.get(index))
                .map(|node| &node.origin),
        ) else {
            return;
        };
        if think.start != think_start || think.end != end || volitional.end != think_start {
            return;
        }
        let merged = NormalizedSpan::new(volitional.start, end);
        if !matches!(self.state.nodes[count - 1].kind(), PlanNodeKind::Predicate(_)) {
            return;
        }
        let PlanNodeKind::Predicate(chain) = self.state.nodes[count - 2].kind_mut() else {
            return;
        };
        if !chain.inflection.is_intention_only() {
            return;
        }
        chain.inflection.ending = chain.inflection.ending.with_retro(ir::Retro::Intention);
        chain.inflection.tense = inflection::Tense::Past;
        self.state.nodes[count - 2].origin = PlanOrigin::Tokens(merged);
        self.state.nodes.pop();
    }

    fn join_tokoro_ing(&mut self, end: usize) {
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Predicate(chain))) =
            self.state.nodes.last_mut().map(PlanNode::origin_mut_and_kind_mut)
        else {
            return;
        };
        if span.end != end || !chain.inflection.is_plain_adnominal() {
            return;
        }
        let Some(inner) = chain.stem.without_outer_layer(crate::layer::LayerOp::Progressive) else {
            return;
        };
        chain.stem = inner;
        chain.inflection.ending = chain.inflection.ending.with_retro(ir::Retro::Progressive);
    }

    fn join_tokoro_copula(&mut self, segment: &Bunsetsu, chain: &NominalChainMatch) -> bool {
        let grammar::nominal_chain::NominalTail::Copula(copula) = &chain.tail else {
            return false;
        };
        let Some((PlanOrigin::Tokens(span), PlanNodeKind::Predicate(verb))) =
            self.state.nodes.last_mut().map(PlanNode::origin_mut_and_kind_mut)
        else {
            return false;
        };
        if span.end != segment.span.start {
            return false;
        }
        let Some(joined) = grammar::predicate_chain::tokoro_progressive_chain(verb, copula) else {
            return false;
        };
        let merged = NormalizedSpan::new(span.start, segment.span.end);
        *verb = joined;
        *span = merged.clone();
        self.absorb_interior_events(&merged);
        self.push_interior_gaps(&merged);
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Joined {
    AbsorbedFrom(usize),
    IntoPredicate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LoneJa {
    Topic,
    Particle,
    Final,
    NotThat,
}

impl LoneJa {
    fn rewrite(self, ja: &mut Token) {
        match self {
            Self::NotThat => {
                ja.pos = pos!("助動詞");
                ja.lemma = "だ".into();
                ja.conjugation_type = ctype!("助動詞-ダ");
                ja.form = CForm::CONTINUATIVE_FUSION;
            }
            Self::Topic => {
                ja.pos = pos!("助動詞");
                ja.lemma = "だ".into();
                ja.surface = "なら".into();
                ja.conjugation_type = ctype!("助動詞-ダ");
                ja.form = CForm::CONDITIONAL_GENERAL;
            }
            Self::Particle => {
                ja.pos = pos!("助詞-格助詞");
                ja.lemma = "で".into();
                ja.conjugation_type = CType::EMPTY;
                ja.form = CForm::EMPTY;
            }
            Self::Final => {
                ja.pos = pos!("助動詞");
                ja.lemma = "だ".into();
                ja.surface = "だ".into();
                ja.conjugation_type = ctype!("助動詞-ダ");
                ja.form = CForm::TERMINAL_GENERAL;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct LoneJaFacts<'t> {
    head: &'t Token,
    after: &'t [Token],
    sou_head: bool,
    omitted_not: bool,
    interrogative: bool,
    predicative: bool,
    sore: bool,
}

fn lone_ja_head<'t>(tokens: &'t [Token], segment: &Bunsetsu) -> Option<&'t Token> {
    let [ja] = segment.function(tokens) else {
        return None;
    };
    if ja.surface.as_ref() != "じゃ" || !(ja.is(pos::AUX_VERB) || ja.is(pos::CASE_PARTICLE)) {
        return None;
    }
    let head = segment.content(tokens).last()?;
    if !(head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::SUFFIX_NOMINAL) || head.is(pos::NOMINALIZING_PARTICLE))
    {
        return None;
    }
    if grammar::nominal_chain::negation_follows(tokens, segment.span.end) {
        return None;
    }
    Some(head)
}

fn lone_ja_facts<'t>(
    tokens: &'t [Token],
    segment: &Bunsetsu,
    ctx: &NeighborContext<'_>,
) -> Option<LoneJaFacts<'t>> {
    let head = lone_ja_head(tokens, segment)?;
    let after = &tokens[segment.span.end..];
    let stem_head = head.is(pos::ADJECTIVAL_NOUN_AUX_STEM) || head.is(pos::NOUN_AUX_STEM);
    let sou_head = stem_head && head.lemma.as_str().starts_with("そう");
    if (stem_head && !sou_head) || (head.surface.as_ref() == "ご" && segment.content(tokens).len() == 1) {
        return None;
    }
    if ctx.next.kind() == Some(BunsetsuKind::Adverbial)
        && after.first().is_some_and(|adverb| {
            semantic_class::has_exact_lemma(adverb, SemClass::NegConcordAdverbLemma)
        })
    {
        return None;
    }
    Some(LoneJaFacts {
        head,
        after,
        sou_head,
        omitted_not: grammar::nominal_chain::janai_omitted_head(head),
        interrogative: head.is(pos::PRONOUN)
            && semantic_class::has_exact_lemma(head, SemClass::WhWordLemmaSix),
        predicative: head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE),
        sore: head.is(pos::PRONOUN) && head.lemma.as_ref() == "其れ",
    })
}

fn lone_ja_branch(
    tokens: &[Token],
    segment: &Bunsetsu,
    ctx: &NeighborContext<'_>,
) -> Option<LoneJa> {
    let facts = lone_ja_facts(tokens, segment, ctx)?;
    let LoneJaFacts { head, sou_head, omitted_not, interrogative, sore, .. } = facts;
    if sou_head {
        return match ctx.next.kind() {
            None | Some(BunsetsuKind::Symbol | BunsetsuKind::Independent) => Some(LoneJa::Final),
            _ => None,
        };
    }
    match ctx.next.kind() {
        None if sore => Some(LoneJa::Particle),
        None => Some(if omitted_not { LoneJa::NotThat } else { LoneJa::Final }),
        Some(BunsetsuKind::Symbol) => symbol_branch(tokens, segment, &facts),
        Some(BunsetsuKind::Independent) if sore => Some(LoneJa::Particle),
        Some(BunsetsuKind::Independent) => Some(LoneJa::Final),
        Some(BunsetsuKind::Nominal | BunsetsuKind::Predicate | BunsetsuKind::Adverbial) if sore || interrogative => {
            Some(if sore { LoneJa::Particle } else { LoneJa::Final })
        }
        Some(BunsetsuKind::Nominal) if ctx.next.next_is_vocative() && !head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) => {
            Some(LoneJa::Final)
        }
        Some(BunsetsuKind::Predicate | BunsetsuKind::Nominal | BunsetsuKind::Adverbial) => {
            if is_demonstrative_head(head) {
                Some(LoneJa::Particle)
            } else {
                Some(LoneJa::Topic)
            }
        }
    }
}

struct SymbolFollow {
    mark: char,
    exclaim_after_dash: bool,
    ellipsis: bool,
}

fn symbol_follow(after: &[Token]) -> Option<SymbolFollow> {
    let mark = after.first()?.surface.chars().next()?;
    let is_dash = |c: char| DASH_MARKS.contains(&c);
    let exclaim_after_dash = is_dash(mark)
        && after
            .iter()
            .find(|token| !matches!(token.surface.chars().next(), Some(c) if is_dash(c)))
            .is_some_and(|token| token.is_question_or_exclaim_mark());
    let first = after.first()?.surface.as_ref();
    let dots = matches!(mark, '.' | '・' | '·')
        && (first.chars().count() >= 2 || after.get(1).is_some_and(|next| next.surface.starts_with(mark)));
    let ellipsis = ELLIPSIS_MARKS.contains(&mark) || dots || (is_dash(mark) && !exclaim_after_dash);
    Some(SymbolFollow { mark, exclaim_after_dash, ellipsis })
}

fn accepts_closing_ellipsis_not_that(head: &Token) -> bool {
    !is_demonstrative_head(head)
        && !(head.is(pos::PRONOUN)
            && semantic_class::has_sym(head.surface.sym(), SemClass::KochiraPronounSurface))
        && !head.is(pos::NOMINALIZING_PARTICLE)
}

fn symbol_branch(tokens: &[Token], segment: &Bunsetsu, facts: &LoneJaFacts) -> Option<LoneJa> {
    let SymbolFollow { mark, exclaim_after_dash, ellipsis } = symbol_follow(facts.after)?;
    let LoneJaFacts { head, omitted_not, interrogative, predicative, sore, .. } = *facts;
    if sore {
        Some(LoneJa::Particle)
    } else if omitted_not && (ellipsis || SENTENCE_END_MARKS_NO_ELLIPSIS.contains(&mark)) {
        Some(LoneJa::NotThat)
    } else if interrogative || exclaim_after_dash {
        Some(LoneJa::Final)
    } else if ellipsis
        && !predicative
        && ellipsis_closes_line(tokens, segment.span.end)
        && accepts_closing_ellipsis_not_that(head)
    {
        Some(LoneJa::NotThat)
    } else if ellipsis && !predicative {
        Some(if is_demonstrative_head(head) { LoneJa::Particle } else { LoneJa::Topic })
    } else {
        Some(LoneJa::Final)
    }
}

fn ellipsis_closes_line(tokens: &[Token], from: usize) -> bool {
    let is_dots = |at: usize| tokens[at].surface.chars().all(|c| "…‥⋯―—─-.・·".contains(c));
    let is_closer = |at: usize| tokens[at].surface.chars().all(|c| "」』)”’。!?　 ".contains(c));
    let dots_end = (from..tokens.len()).find(|&at| !is_dots(at)).unwrap_or(tokens.len());
    dots_end > from && (dots_end..tokens.len()).all(is_closer)
}

fn is_demonstrative_head(head: &Token) -> bool {
    head.is(pos::PRONOUN)
        && semantic_class::has_exact_lemma(head, SemClass::DemonstrativePronounLemma)
}

fn takes_contracted_possessive(word: &grammar::nominal_chain::NominalWord) -> bool {
    let noun = word.korean.rsplit(' ').next().unwrap_or_default();
    crate::hangul::contracted_pronoun(noun).is_some()
}

fn is_community_possessor(tokens: &[Token], segment: &Bunsetsu) -> bool {
    use crate::semantic_class::{self, SemClass};
    let [owner] = segment.content(tokens) else {
        return false;
    };
    grammar::nominal_chain::is_first_person_token(owner)
        && matches!(segment.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
        && tokens.get(segment.span.end).is_some_and(|next| {
            next.is(pos::NOUN_COMMON)
                && semantic_class::has_base(&next.lemma, SemClass::CommunityNoun)
        })
}

fn counts_concrete_object(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let before = &tokens[..segment.span.start];
    let [.., counted, argument_particle] = before else {
        return false;
    };
    argument_particle.is(pos::PARTICLE)
        && semantic_class::has_sym(
            argument_particle.surface.sym(),
            SemClass::CountedCaseParticleSurface,
        )
        && counted.is(pos::NOUN_COMMON)
        && crate::noun_class::token_noun_classes(counted)
            .first()
            .is_some_and(|class| class.is_countable_object())
}

fn is_city_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    use crate::semantic_class::{self, SemClass};
    let Some(head) = segment.content(tokens).last() else {
        return false;
    };
    if !semantic_class::has_sym(head.lemma.sym(), SemClass::CityPredicateNoun) {
        return false;
    }
    let before = &tokens[..segment.span.start];
    let clause_start = before
        .iter()
        .rposition(|token| token.is(pos::COMMA) || token.is(pos::PERIOD))
        .map_or(0, |at| at + 1);
    before[clause_start..].windows(2).any(|pair| {
        pair[0].is(pos::NOUN_PROPER_PLACE) && pair[1].is_lemma(pos::BINDING_PARTICLE, "は")
    })
}

const NON_ENTITY_NOUN_POS: [&str; 3] = ["形状詞可能", "副詞可能", "数詞"];
const SAHEN_NOUN_POS_PART: &str = "サ変";
const ADVERBIAL_NOUN_POS_PART: &str = "副詞可能";

fn genitive_names_light_verb_object(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let end = segment.span.end;
    let Some([modifier, no, noun, light]) = tokens.get(end.saturating_sub(2)..end + 2) else {
        return false;
    };
    let modifier_pos: &str = modifier.pos.as_ref();
    let noun_pos: &str = noun.pos.as_ref();
    no.is_no_case_particle()
        && modifier.is_nominal_word()
        && !NON_ENTITY_NOUN_POS.iter().any(|part| modifier_pos.contains(part))
        && noun_pos.contains(SAHEN_NOUN_POS_PART)
        && light.is_suru_verb()
        && !clause_modifies_noun(tokens, end + 1)
}

fn clause_modifies_noun(tokens: &[Token], light: usize) -> bool {
    let after = &tokens[light + 1..];
    let ending = after
        .iter()
        .take_while(|token| token.is(pos::AUX_VERB) || token.is_surface(pos::CONJUNCTIVE_PARTICLE, "て"))
        .count();
    let is_passive = after.first().is_some_and(Token::is_passive_aux);
    let modifies = tokens[light + ending].form.is(JaForm::Adnominal)
        && after.get(ending).is_some_and(|head| {
            let head_pos: &str = head.pos.as_ref();
            head.is(pos::NOUN_COMMON) && !head_pos.contains(ADVERBIAL_NOUN_POS_PART)
        });
    is_passive || modifies
}
