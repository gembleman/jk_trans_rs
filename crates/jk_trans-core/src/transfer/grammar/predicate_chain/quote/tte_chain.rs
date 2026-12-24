use crate::transfer::grammar::NeighborContext;
use crate::transfer::inflection::InflectionRole;
use crate::transfer::grammar::site::ForceReason;
use crate::transfer::ir::FinalMood;
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum QuoteMarker {
    Tte,
    Nante,
}

const NANTE_CONTRAST_TOPIC: &str = "는";

enum QuoteStep {
    Continue,
    Accept(Stem, Inflection),
}

struct QuoteRead<'a, 'i> {
    stem: &'a Stem,
    input: &'a ChainInput<'i>,
    ctx: NeighborContext<'i>,
    tte_at: usize,
    marker: QuoteMarker,
    contrast_topic: bool,
    after_iu: bool,
    after_tone: bool,
    after_part: Option<&'static str>,
    before_tone: &'i [Token],
    core: &'i [Token],
    final_like: bool,
    prohibit_object: bool,
    adnominal: bool,
    has_na: bool,
    benefactive_tai: bool,
    reminder_core: bool,
    chain_trace: Option<&'a mut Vec<String>>,
    argument_shift: &'a mut ArgumentShift,
}

type QuoteStage = fn(&mut QuoteRead) -> Option<QuoteStep>;

static QUOTE_STAGES: [(&str, QuoteStage); 10] = [
    ("hearsay_tone", try_hearsay_tone),
    ("licensed_follow", try_licensed_follow),
    ("te_request", try_te_request),
    ("tone_before", try_tone_before),
    ("ka_or_tai_core", try_ka_or_tai_core),
    ("prohibit_quote", try_prohibit_quote),
    ("after_part_stop", try_after_part_stop),
    ("soft_imperative", try_soft_imperative),
    ("na_after_non_terminal", try_na_after_terminal),
    ("core_quote", try_core_quote),
];

fn tte_follows_na(tokens: &[Token], tte_at: usize) -> bool {
    tte_at >= 1 && tokens[tte_at - 1].is_surface(pos::FINAL_PARTICLE, "な")
}

fn particle_text_after_na(after_tte: &[Token], follows_na: bool) -> Option<&'static str> {
    match after_tte {
        [p] if follows_na && p.is_lemma(pos::BINDING_PARTICLE, "は") => Some("는"),
        [p] if follows_na && p.is_surface(pos::BINDING_PARTICLE, "も") => Some("도"),
        _ => None,
    }
}

fn is_no_koto_after_na(read_input: &ChainInput<'_>, after_tte: &[Token], follows_na: bool) -> bool {
    matches!(after_tte, [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
        && follows_na
        && read_input
            .next_first()
            .is_some_and(|t| semantic_class::has_sym(t.surface.sym(), SemClass::KotoHanashiSurface))
}

fn is_prohibit_object(input: &ChainInput<'_>, before_tone: &[Token]) -> bool {
    let next = &input.ctx.next;
    before_tone.first().is_some_and(|t| t.is_surface(pos::FINAL_PARTICLE, "な"))
        && next.next_is_nominal()
        && next.next_next_kind == Some(BunsetsuKind::Predicate)
        && next.function_first_token.is_some_and(|t| {
            t.is_surface(pos::CASE_PARTICLE, "を") || t.is_surface(pos::CASE_PARTICLE, "に")
        })
        && next.next_next_content_first_token.is_some_and(|t| {
            t.is(pos::VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::QuoteVerbProhibitObject)
        })
}

fn is_benefactive_tai(core: &[Token], has_na: bool) -> bool {
    has_na
        && matches!(core, [.., te, morau, tai]
            if te.is_te_de()
                && tai.is_lemma(pos::AUX_VERB, "たい")
                && morau.is_receive_benefactive_aux())
}

fn quote_marker_at(input: &ChainInput<'_>) -> Option<(usize, QuoteMarker)> {
    let tokens = input.tokens;
    if tokens.last().is_some_and(Token::is_nante_particle) && input.ctx.next.nante_clause_quote() {
        return Some((tokens.len() - 1, QuoteMarker::Nante));
    }
    tokens.iter().rposition(is_tte_or_tsuu).map(|at| (at, QuoteMarker::Tte))
}

fn has_negation_te_form(function: &[Token]) -> bool {
    function.windows(2).any(|pair| {
        crate::transfer::grammar::predicate_chain::function_has_negation(&pair[..1])
            && pair[1].is_surface(pos::CONJUNCTIVE_PARTICLE, "で")
    })
}

fn is_declarative_core(infl: &Inflection) -> bool {
    matches!(infl.bare_final_mood(), Some(FinalMood::Declarative | FinalMood::Assertive))
}

impl<'a, 'i> QuoteRead<'a, 'i> {
    fn new(
        stem: &'a Stem,
        input: &'a ChainInput<'i>,
        chain_trace: Option<&'a mut Vec<String>>,
        argument_shift: &'a mut ArgumentShift,
    ) -> Option<Self> {
        let tokens = input.tokens;
        let (tte_at, marker) = quote_marker_at(input)?;
        let after_tte = &tokens[tte_at + 1..];
        let follows_na = tte_follows_na(tokens, tte_at);
        let after_iu = matches!(after_tte, [iu] if iu.is_say_verb());
        let after_tone = !after_tte.is_empty() && after_tte.iter().all(is_quote_tone);
        let after_no = is_no_koto_after_na(input, after_tte, follows_na);
        let after_part = particle_text_after_na(after_tte, follows_na);
        if !(after_tte.is_empty() || after_iu || after_tone || after_no || after_part.is_some()) {
            return None;
        }
        let mut core_end = tte_at;
        while core_end > 0 && is_quote_tone(&tokens[core_end - 1]) {
            core_end -= 1;
        }
        let before_tone = &tokens[core_end..tte_at];
        let core = &tokens[..core_end];
        let next = &input.ctx.next;
        let prohibit_object = is_prohibit_object(input, before_tone);
        let adnominal = after_iu
            || after_no
            || (next.head_is_nominal
                && next.kind() != Some(BunsetsuKind::Symbol)
                && !next.is_quote_subject()
                && !prohibit_object);
        let has_na = before_tone.iter().any(|t| t.lemma.as_ref() == "な");
        let contrast_topic = marker == QuoteMarker::Nante
            && !adnominal
            && next.follow.function_has_negation()
            && !has_negation_te_form(next.function_tokens);
        let mut ctx = input.ctx.clone();
        ctx.next.site.without_nominal_head();
        ctx.prev.suppress_ends_conditional();
        ctx.next.site.forced_terminal(ForceReason::QuoteInner);
        Some(QuoteRead {
            stem,
            input,
            ctx,
            tte_at,
            marker,
            contrast_topic,
            after_iu,
            after_tone,
            after_part,
            before_tone,
            core,
            final_like: input.closes_or_symbol(),
            prohibit_object,
            adnominal,
            has_na,
            benefactive_tai: is_benefactive_tai(core, has_na),
            reminder_core: false,
            chain_trace,
            argument_shift,
        })
    }

    fn parse_core(&mut self, core: &[Token]) -> Option<(Stem, Inflection)> {
        let inner = ChainInput { tokens: core, ctx: &self.ctx, ..self.input.clone() };
        let trace = self.chain_trace.as_deref_mut();
        let (core_stem, mut infl) =
            parse_function_chain_carrying(self.stem, &inner, trace, self.argument_shift)?;
        let volitional_proposal = matches!(
            infl.bare_final_mood(),
            Some(FinalMood::Propositive | FinalMood::Confirm)
        );
        if infl.ending.typed.aux_mood == Some(AuxMood::Volitional) && volitional_proposal {
            infl.ending = FrameEnding::DECLARATIVE.keep_marks(infl.ending);
        }
        Some((core_stem, infl))
    }

    fn core_closes_with_reminder(&mut self) -> bool {
        if !self.core.last().is_some_and(|t| t.is(pos::FINAL_PARTICLE)) {
            return false;
        }
        let inner = ChainInput { tokens: self.core, ctx: &self.ctx, ..self.input.clone() };
        let mut argument_shift = *self.argument_shift;
        parse_function_chain_carrying(self.stem, &inner, None, &mut argument_shift)
            .is_some_and(|(_, infl)| infl.is_bare_reminder())
    }

    fn note(&mut self, op: &str) {
        if let Some(lines) = self.chain_trace.as_deref_mut() {
            lines.push(format!("って→{op}"));
        }
    }

    fn quote(&self, qmood: QuoteMood) -> FrameEnding {
        if self.adnominal {
            ir::quote_adnominal(qmood)
        } else if self.contrast_topic {
            ir::quote_tte_go(qmood, NANTE_CONTRAST_TOPIC)
        } else {
            ir::quotative(qmood)
        }
    }

    fn accept(&mut self, op: &str, stem: Stem, inflection: Inflection) -> Option<QuoteStep> {
        self.note(op);
        Some(QuoteStep::Accept(stem, inflection))
    }
}

fn try_hearsay_tone(read: &mut QuoteRead) -> Option<QuoteStep> {
    if !read.after_tone {
        return Some(QuoteStep::Continue);
    }
    let tokens = read.input.tokens;
    let before_tte = &tokens[..read.tte_at];
    if !read.before_tone.is_empty() || !read.final_like || before_tte.last().is_some_and(Token::is_te_de) {
        return None;
    }
    let (core_stem, infl) = read.parse_core(before_tte)?;
    if !is_declarative_core(&infl) {
        return None;
    }
    let infl = Inflection {
        ending: FrameEnding::HEARSAY,
        rule_id: "chain.hearsay_tone",
        role: InflectionRole::Plain,
        ..infl
    };
    read.accept("HearsayTone", core_stem, infl)
}

fn try_licensed_follow(read: &mut QuoteRead) -> Option<QuoteStep> {
    let next = &read.input.ctx.next;
    let licensed = read.adnominal
        || read.prohibit_object
        || next.kind() == Some(BunsetsuKind::Predicate)
        || next.quote.licenses_tte_quote()
        || next.is_quote_subject()
        || next.is_comma()
        || read.final_like;
    licensed.then_some(QuoteStep::Continue)
}

fn te_request_licensed(read: &QuoteRead) -> bool {
    let next = &read.input.ctx.next;
    let comes_back = read.core.iter().any(|t| t.is_lemma(pos::VERB_NON_INDEPENDENT, "来る"));
    let motion = !comes_back
        && read.input.content.last().is_some_and(|verb| {
            verb.is(pos::VERB) && semantic_class::has_sym(verb.lemma.sym(), SemClass::PcRequestMotionVerb)
        });
    read.adnominal
        || next.quote.licenses_tte_quote()
        || next.is_quote_subject()
        || next.is_comma()
        || (!read.before_tone.is_empty() && read.final_like)
        || (read.final_like && !motion)
        || (next.kind() == Some(BunsetsuKind::Predicate) && !motion)
}

fn te_request_base(read: &mut QuoteRead, prefix: &[Token]) -> Option<(Stem, Inflection)> {
    if prefix.is_empty() {
        return Some((read.stem.clone(), Inflection::plain(FrameEnding::DECLARATIVE, "chain.quote_request")));
    }
    let kamau_negation = matches!(prefix, [nai] if nai.is_lemma(pos::AUX_VERB, "ない"))
        && read.input.content.last().is_some_and(|verb| verb.is_lemma(pos::VERB, "構う"));
    if kamau_negation {
        let infl = Inflection {
            polarity: Polarity::Negative,
            ..Inflection::plain(FrameEnding::DECLARATIVE, "chain.quote_request")
        };
        return Some((read.stem.clone(), infl));
    }
    let (prefix_stem, prefix_infl) = read.parse_core(prefix)?;
    Some((prefix_stem, settle_te_prefix(prefix, prefix_infl)))
}

fn try_te_request(read: &mut QuoteRead) -> Option<QuoteStep> {
    let core = read.core;
    let reading_tail = read.before_tone.iter().all(|t| {
        semantic_class::has_exact_lemma(t, SemClass::NeYoLemma) && !is_stretched(t)
    });
    if !(core.last().is_some_and(Token::is_te_de) && reading_tail) {
        return Some(QuoteStep::Continue);
    }
    if !te_request_licensed(read) {
        return None;
    }
    let prefix = &core[..core.len() - 1];
    let (base_stem, infl) = te_request_base(read, prefix)?;
    if !is_declarative_core(&infl) {
        return None;
    }
    let input = read.input;
    let next = &input.ctx.next;
    let say_noun = read.after_iu
        && next.next_is_nominal()
        && next.content_first_token.is_some_and(|t| {
            semantic_class::has_sym(t.surface.sym(), SemClass::PcTryTeRequestNoun)
        });
    let previous_token = prefix.last().or(input.content.last());
    let say_ka = next.quote.next_say_ka() || say_noun;
    if read.before_tone.is_empty()
        && infl.polarity == Polarity::Affirmative
        && te_quote_is_reason(input, previous_token, !prefix.is_empty(), say_ka)
    {
        let infl = Inflection {
            ending: ir::reason_quote(read.after_iu),
            tense: Tense::NonPast,
            rule_id: "chain.te_reason_quote",
            role: InflectionRole::Plain,
            ..infl
        };
        return read.accept("TeReasonQuote", base_stem, infl);
    }
    let for_another = prefix.iter().any(Token::is_give_benefactive_aux);
    let unasked = !read.before_tone.is_empty() || for_another;
    let (new_stem, polarity) = request_quote_stem(base_stem, &infl, input, unasked);
    let infl = Inflection {
        ending: read.quote(QuoteMood::Imperative),
        polarity,
        tense: Tense::NonPast,
        rule_id: "chain.quote_request",
        role: InflectionRole::Plain,
        ..infl
    };
    read.accept("RequestQuote", new_stem, infl)
}

fn try_tone_before(read: &mut QuoteRead) -> Option<QuoteStep> {
    read.reminder_core = read.before_tone.is_empty() && read.core_closes_with_reminder();
    let nante = read.marker == QuoteMarker::Nante;
    (nante || !read.before_tone.is_empty() || read.reminder_core).then_some(QuoteStep::Continue)
}

fn try_ka_or_tai_core(read: &mut QuoteRead) -> Option<QuoteStep> {
    let rejected = read.core.last().is_some_and(|t| {
        t.is_surface(pos::FINAL_PARTICLE, "か")
            || (read.has_na && !read.benefactive_tai && t.is_lemma(pos::AUX_VERB, "たい"))
    });
    (!rejected || read.reminder_core).then_some(QuoteStep::Continue)
}

fn next_verb_prohibits(read: &QuoteRead) -> bool {
    read.input.ctx.next.next_verb_token(NextVerbSkip::ADVERB).is_some_and(|verb| {
        semantic_class::has_sym(verb.lemma.sym(), SemClass::DirectiveSpeechVerb)
    })
}

fn prohibit_na_candidate(read: &QuoteRead) -> bool {
    let input = read.input;
    let Some(first) = read.before_tone.first() else {
        return false;
    };
    let elongation_ok = !is_stretched(first) || next_verb_prohibits(read);
    let thought_blocks = read.marker == QuoteMarker::Tte && input.ctx.next.next_is_thought_verb();
    read.has_na
        && first.lemma.as_ref() == "な"
        && first.surface.as_ref() == "な"
        && elongation_ok
        && !thought_blocks
        && !input.content.last().is_some_and(|t| crate::transfer::rewrite_table::CommonList::NaQuoteStative.contains_untagged(&t.lemma))
        && read.stem.kind == PredKind::Action
}

fn is_zu_n_core(core: &[Token]) -> bool {
    matches!(
        core,
        [n] if n.is_lemma(pos::AUX_VERB, "ない") && n.surface.as_ref() == "ん" && n.form.is_plain(JaForm::Terminal)
    )
}

fn is_aux_core(read: &QuoteRead) -> bool {
    let (input, core) = (read.input, read.core);
    let next = &input.ctx.next;
    core.len() >= 2
        && core[core.len() - 2].is_te_de()
        && core.last().is_some_and(|aux| {
            aux.is(pos::VERB)
                && semantic_class::has_sym(aux.lemma.sym(), SemClass::PcIsAuxCore)
                && aux.form.function.ends_clause()
                && (next_verb_prohibits(read)
                    || (aux.lemma.as_ref() == "行く" && read.final_like && !next.is_comma()))
        })
}

fn is_causative_core(core: &[Token]) -> bool {
    !core.is_empty()
        && core.iter().all(|token| {
            token.is_causative_aux()
        })
        && core.last().is_some_and(|aux| aux.form.function.ends_clause())
}

fn prohibit_host_stem(read: &mut QuoteRead) -> Option<Stem> {
    let (input, stem, core) = (read.input, read.stem, read.core);
    let zu_n = is_zu_n_core(core);
    let aux_core = is_aux_core(read);
    let clause_end_head = input.content.last().is_some_and(|token| {
        (token.is(pos::VERB) || token.is(pos::SUFFIX_VERBAL)) && token.form.function.ends_clause()
    });
    if (core.is_empty() && clause_end_head && !input.head_is_potential_like)
        || (zu_n
            && super::super::special::zu_prohibition_head(input.content.last(), false)
            && !input.head_is_potential_like
            && lexical_negation_stem(stem, UnknownStem::Moreu).is_none())
    {
        Some(stem.clone())
    } else if aux_core || is_causative_core(core) {
        read.parse_core(core)
            .filter(|(_, infl)| {
                infl.polarity == Polarity::Affirmative
                    && infl.tense == Tense::NonPast
                    && matches!(infl.bare_final_mood(), Some(FinalMood::Declarative))
            })
            .map(|(core_stem, _)| core_stem)
    } else {
        None
    }
}

fn try_prohibit_quote(read: &mut QuoteRead) -> Option<QuoteStep> {
    if !prohibit_na_candidate(read) {
        return Some(QuoteStep::Continue);
    }
    let Some(host_stem) = prohibit_host_stem(read) else {
        return Some(QuoteStep::Continue);
    };
    let ending = match read.after_part {
        Some(text) => ir::quote_tte_go(QuoteMood::Imperative, text),
        None => read.quote(QuoteMood::Imperative),
    };
    let infl = Inflection::plain(ending, "chain.quote_prohibit");
    read.accept("ProhibitQuote", prohibit_stem(&host_stem), infl)
}

fn try_after_part_stop(read: &mut QuoteRead) -> Option<QuoteStep> {
    read.after_part.is_none().then_some(QuoteStep::Continue)
}

fn try_soft_imperative(read: &mut QuoteRead) -> Option<QuoteStep> {
    let input = read.input;
    let applies = read.has_na
        && read.core.is_empty()
        && read.before_tone[0].lemma.as_ref() == "な"
        && read.stem.kind == PredKind::Action
        && input.content.last().is_some_and(|token| {
            token.is(pos::VERB) && token.form.is_stem_continuative()
        });
    if !applies {
        return Some(QuoteStep::Continue);
    }
    let infl = Inflection::plain(read.quote(QuoteMood::Imperative), "chain.quote_soft_imperative");
    read.accept("SoftImperativeQuote", read.stem.clone(), infl)
}

fn try_na_after_terminal(read: &mut QuoteRead) -> Option<QuoteStep> {
    let after_terminal = read.core.last().or(read.input.content.last()).is_some_and(|prev| {
        prev.form.is(JaForm::Volitional)
            || prev.form.is(JaForm::Terminal)
            || prev.form.is(JaForm::Adnominal)
    });
    (!read.has_na || after_terminal).then_some(QuoteStep::Continue)
}

fn quote_guess_ending(read: &QuoteRead) -> FrameEnding {
    if read.adnominal {
        ir::GUESS_ADNOMINAL
    } else if read.core.iter().any(is_nominalizer_no) {
        ir::WONDER_GEOL
    } else {
        ir::GUESS_QUOTE
    }
}

fn try_core_quote(read: &mut QuoteRead) -> Option<QuoteStep> {
    let (input, core) = (read.input, read.core);
    let (core_stem, mut infl) = read.parse_core(core)?;
    if ends_with_attempt_imperative(&input.tokens[..read.tte_at]) {
        infl.ending = FrameEnding::IMPERATIVE.keep_marks(infl.ending);
    }
    let confirm_volitional = infl.bare_final_mood() == Some(FinalMood::Confirm)
        && core.last().is_some_and(|t| t.is(pos::AUX_VERB) && t.form.is(JaForm::Volitional));
    if confirm_volitional {
        let ending = quote_guess_ending(read);
        let role = InflectionRole::Plain;
        return read.accept("QuoteGuess", core_stem, Inflection { ending, rule_id: "chain.quote_guess", role, ..infl });
    }
    let next = &input.ctx.next;
    let ending = if read.has_na
        && !read.benefactive_tai
        && infl.quote_mood_of_final() == Some(QuoteMood::Declarative)
        && !read.adnominal
        && !next.next_is_speech_verb()
    {
        ir::WONDER_EXCLAIM
    } else if read.contrast_topic && !infl.is_bare_reminder() {
        read.quote(infl.quote_mood_of_final()?)
    } else {
        infl.final_as_quote(read.adnominal)?
    };
    let role = InflectionRole::Plain;
    read.accept("QuoteTone", core_stem, Inflection { ending, rule_id: "chain.quote_tone", role, ..infl })
}

pub fn quote_particle_chain(
    stem: &Stem,
    input: &ChainInput<'_>,
    chain_trace: Option<&mut Vec<String>>,
    argument_shift: &mut ArgumentShift,
) -> Option<(Stem, Inflection)> {
    let mut read = QuoteRead::new(stem, input, chain_trace, argument_shift)?;
    for (_, stage) in QUOTE_STAGES.iter() {
        if let QuoteStep::Accept(core_stem, infl) = stage(&mut read)? {
            return Some((core_stem, infl));
        }
    }
    None
}
