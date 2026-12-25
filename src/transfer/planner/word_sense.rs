use super::*;
use jk_trans_core::sense_keys::OBJECT_FREE_TAG;

fn ukagau_past_or_progressive(function: &[Token]) -> bool {
    let tense_or_progressive = match function {
        [first, ..] if first.lemma.as_ref() == "た" => true,
        [mase, ta, ..] if mase.is_masu() && ta.lemma.as_ref() == "た" => true,
        [first, ..] if first.lemma.as_ref() == "てる" => true,
        [te, aux, ..] if te.is_te_de() => {
            semantic_class::has_exact_lemma(aux, SemClass::PlanIruOruLemma)
        }
        _ => false,
    };
    tense_or_progressive && !function.iter().any(|token| {
        token.lemma.as_ref() == "たい"
            || (token.lemma.as_ref() == "ます"
                && (token.form.is(JaForm::Irrealis)
                    || token.surface.as_ref() == "ましょう"))
            || token.surface.as_ref() == "ましょう"
            || token.is_surface(pos::ADVERBIAL_PARTICLE, "も")
    })
}

fn ukagau_particle_position(
    tokens: &[Token],
    start: usize,
    past_or_progressive: bool,
    gap_before_start: bool,
) -> (usize, bool) {
    let mut prev_index = start - 1;
    let mut skipped = gap_before_start;
    while past_or_progressive && prev_index >= 2 && {
        let skippable = &tokens[prev_index];
        skippable.is(pos::ADVERB)
            || (skippable.is(pos::SUPPLEMENTARY_SYMBOL)
                && !matches!(
                    skippable.surface.as_ref(),
                    "。" | "!" | "?" | "." | "」" | "』" | ")"
                ))
    } {
        prev_index -= 1;
        skipped = true;
    }
    let mut wide = false;
    if past_or_progressive && prev_index >= 2 && !tokens[prev_index].is(pos::PARTICLE) {
        let mut scan = prev_index;
        let mut hops = 0;
        while scan >= 2 && hops < 8 {
            let token = &tokens[scan];
            if token.is_surface(pos::CASE_PARTICLE, "から") || token.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") {
                wide = true;
                prev_index = scan;
                break;
            }
            let phrase = token.is(pos::NOUN)
                || token.is(pos::PRONOUN)
                || token.is(pos::SUFFIX)
                || token.is(pos::ADVERB)
                || token.is(pos::CASE_PARTICLE)
                || token.is(pos::BINDING_PARTICLE)
                || (token.is(pos::SUPPLEMENTARY_SYMBOL)
                    && !matches!(
                        token.surface.as_ref(),
                        "。" | "!" | "?" | "." | "」" | "』" | ")"
                    ));
            if !phrase {
                break;
            }
            scan -= 1;
            hops += 1;
        }
    }
    (prev_index, skipped || wide)
}

fn gaman_particle<'t>(tokens: &'t [Token], segment: &Bunsetsu) -> Option<&'t str> {
    if segment.kind != BunsetsuKind::Nominal {
        return None;
    }
    let [gaman] = segment.content(tokens) else {
        return None;
    };
    if gaman.surface.as_ref() != "我慢" || !gaman.is(pos::NOUN) {
        return None;
    }
    match segment.function(tokens) {
        [] => Some(""),
        [only]
            if only.is(pos::PARTICLE)
                && semantic_class::has_sym(
                    only.surface.sym(),
                    SemClass::PlanGamanParticleSurface,
                ) =>
        {
            Some(only.surface.as_ref())
        }
        _ => None,
    }
}

fn is_modified_from_front(tokens: &[Token], start: usize) -> bool {
    start > 0 && {
        let prev = &tokens[start - 1];
        prev.surface.as_ref() == "の" || prev.is(pos::ADNOMINAL) || prev.form.is(JaForm::Adnominal)
    }
}

fn end_of_segment_run(
    tokens: &[Token],
    segments: &[Bunsetsu],
    from: usize,
    skippable: impl Fn(&Token) -> bool,
) -> usize {
    let run = segments
        .iter()
        .skip(from)
        .take_while(|segment| tokens[segment.span.start..segment.span.end].iter().all(&skippable));
    from + run.count()
}

fn is_dekiru_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Predicate
        && matches!(segment.content(tokens), [verb] if verb.lemma.as_ref() == "出来る")
}

fn continues_gaman_phrase(tokens: &[Token], next: &Bunsetsu) -> bool {
    let first = &tokens[next.span.start];
    let single_predicate = next.kind == BunsetsuKind::Predicate && next.content(tokens).len() == 1;
    !single_predicate
        && (semantic_class::has_exact_lemma(first, SemClass::PlanGamanFollowLemma)
            || first.is(pos::CASE_PARTICLE)
            || first.is(pos::BINDING_PARTICLE)
            || first.is(pos::ADVERBIAL_PARTICLE))
}

fn ukagau_verb<'t>(tokens: &'t [Token], segment: &Bunsetsu) -> Option<&'t Token> {
    let verb = match segment.content_after_honorific_prefix(tokens) {
        [verb] => verb,
        [verb, suru] if bunsetsu::is_humble_suru_aux(suru) => verb,
        _ => return None,
    };
    let active_ukagau = verb.is(pos::VERB)
        && verb.lemma.as_ref() == "伺う"
        && !segment.function(tokens).iter().any(|token| token.has_voice_lemma());
    active_ukagau.then_some(verb)
}

struct UkagauSource<'t> {
    particle: &'t Token,
    before: &'t Token,
    past_or_progressive: bool,
    skipped: bool,
}

impl UkagauSource<'_> {
    fn is_marked(&self) -> bool {
        let particle = self.particle;
        if self.skipped
            && !(self.past_or_progressive
                && particle.is(pos::PARTICLE)
                && semantic_class::has_sym(
                    particle.surface.sym(),
                    SemClass::PlanUkagauSourceSurface,
                ))
        {
            return false;
        }
        particle.is(pos::PARTICLE) || particle.surface.as_ref() == "に"
    }

    fn korean_verb(&self, verb: &Token, function: &[Token]) -> Option<&'static str> {
        if verb.conjugation_type.is(ctype::SHIMO_ICHIDAN) {
            return self.shows(function).then_some("엿보이다");
        }
        let asks = self.asks();
        let hears = self.hears();
        if self.visits(asks) {
            Some("찾아뵙다")
        } else {
            (hears || asks).then_some("듣다")
        }
    }

    fn shows(&self, function: &[Token]) -> bool {
        match self.particle.surface.as_ref() {
            "が" => true,
            _ if semantic_class::has_sym(self.particle.surface.sym(), SemClass::MoWaSurface) => {
                !function.iter().any(|token| token.lemma.as_ref() == "ます")
            }
            _ => false,
        }
    }

    fn asks(&self) -> bool {
        let before = self.before;
        match self.particle.surface.as_ref() {
            "から" => {
                !before.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
                    && !before.is(pos::NOUN_NUMERAL)
                    && !before.is(pos::NOUN_PROPER_PLACE)
            }
            "と" if self.skipped => true,
            "と" => {
                !(before.is(pos::NOUN) || before.is(pos::PRONOUN) || before.is(pos::SUFFIX))
                    && (before.is(pos::AUX_VERB)
                        || before.is(pos::VERB)
                        || before.is(pos::ADJECTIVE)
                        || before.is(pos::SUPPLEMENTARY_SYMBOL))
            }
            "に" => {
                before.surface.as_ref() == "よう"
                    || (before.surface.as_ref() == "様" && !before.is(pos::SUFFIX))
            }
            _ => false,
        }
    }

    fn hears(&self) -> bool {
        let noun = self.before;
        self.past_or_progressive
            && semantic_class::has_sym(
                self.particle.surface.sym(),
                SemClass::PlanHearParticleSurface,
            )
            && (semantic_class::has_sym(noun.surface.sym(), SemClass::PlanHearNounLemma)
                || semantic_class::has_base(&noun.lemma, SemClass::PlanHearNounLemma))
    }

    fn visits(&self, asks: bool) -> bool {
        semantic_class::has_sym(self.particle.surface.sym(), SemClass::PlanVisitParticleSurface)
            && !asks
            && !grammar::nominal_chain::is_dative_personal(self.before)
            && !grammar::nominal_chain::is_name_honorific(self.before)
            && !semantic_class::has_sym(self.before.surface.sym(), SemClass::PersonGroupNoun)
            && !is_agent_noun(std::slice::from_ref(self.before))
    }
}

const COMPOUND_VERB_POS: &str = "動詞-一般";

fn holds_own_object(korean: &str) -> bool {
    korean.split_once(' ').is_some_and(|(lead, _)| lead.ends_with(['을', '를']))
}

impl TransferPlanner<'_> {
    pub(super) fn object_free_stem(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
    ) -> Option<crate::conjugate::Stem> {
        let (verb, lemma) = match segment.content(tokens) {
            [verb] => (verb, verb.lemma_base().to_owned()),
            [lead, verb] => (verb, format!("{}{}", lead.surface, verb.lemma_base())),
            _ => return None,
        };
        if !verb.is(pos::VERB)
            || segment.function(tokens).iter().any(|token| token.has_voice_lemma())
            || !self.object_among_dependents(ctx)
        {
            return None;
        }
        if !holds_own_object(self.dictionary.lookup(&lemma, COMPOUND_VERB_POS)?.korean) {
            return None;
        }
        let key = format!("{lemma}{OBJECT_FREE_TAG}");
        let sense = self.dictionary.lookup(&key, COMPOUND_VERB_POS)?;
        crate::conjugate::Stem::from_dictionary_form(sense.korean, crate::conjugate::PredKind::Action)
    }

    pub(super) fn gaman_follow(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<grammar::GamanFollow> {
        let segment = &segments[index];
        let particle = gaman_particle(tokens, segment)?;
        if is_modified_from_front(tokens, segment.span.start) {
            return None;
        }
        let next_index = end_of_segment_run(tokens, segments, index + 1, |token| {
            token.is(pos::SUPPLEMENTARY_SYMBOL)
        });
        let after_interjections = end_of_segment_run(tokens, segments, next_index, |token| {
            token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is(pos::INTERJECTION)
        });
        if after_interjections > next_index
            && let Some(next) = segments.get(after_interjections)
            && is_dekiru_predicate(tokens, next)
        {
            return Some(grammar::GamanFollow::Dekiru);
        }
        let next = segments.get(next_index);
        if next.is_some_and(|next| continues_gaman_phrase(tokens, next)) {
            return None;
        }
        match next {
            Some(next) if next.kind == BunsetsuKind::Predicate => {
                is_dekiru_predicate(tokens, next).then_some(grammar::GamanFollow::Dekiru)
            }
            next => {
                let punct_between = next_index > index + 1;
                (particle.is_empty() && (punct_between || next.is_none()))
                    .then_some(grammar::GamanFollow::Verbless)
            }
        }
    }

    pub(super) fn suru_noun_collocation(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
    ) -> Option<crate::conjugate::Stem> {
        let content = segment.content(tokens);
        let (before, noun, verb, tail): (&[Token], &Token, &Token, Option<&Token>) = match content {
            [noun, verb] => (&[], noun, verb, None),
            [prefix, noun, verb] if prefix.is_go_prefix() => (&[], noun, verb, None),
            [noun, verb, tail]
                if verb.lemma.as_ref() == "為る"
                    && semantic_class::has_exact_lemma(tail, SemClass::PlanGamanTailLemma)
                    && (!semantic_class::has_exact_lemma(tail, SemClass::PlanGamanHonorificLemma)
                        || segment.function(tokens).iter().all(|t| t.surface.as_ref() == "よ"))
                    && noun.surface.as_ref() == "我慢" =>
            {
                (&[], noun, verb, Some(tail))
            }
            [before @ .., noun, verb]
                if !before.is_empty()
                    && before.iter().all(|token| token.is(pos::NOUN))
                    && noun.surface.as_ref() == "我慢" =>
            {
                (before, noun, verb, None)
            }
            _ => return None,
        };
        if !noun.is(pos::NOUN)
            || !verb.is(pos::VERB)
            || !semantic_class::has_exact_lemma(verb, SemClass::PlanGamanVerbLemma)
        {
            return None;
        }
        let gaman = noun.surface.as_ref() == "我慢";
        let function = segment.function(tokens);
        let causative = function.iter().any(|token| token.has_causative_lemma());
        let passive = function.iter().any(|token| token.has_passive_lemma());
        if (!gaman && (causative || passive)) || (gaman && passive && !causative) {
            return None;
        }
        let dekiru = verb.lemma.as_ref() == "出来る";
        let verb_lemma = if semantic_class::has_exact_lemma(verb, SemClass::PlanDekiruChisuLemma) {
            "為る"
        } else {
            verb.lemma.as_ref()
        };
        let surface = noun.surface.as_ref();
        let lemma = noun.lemma_base();
        let hit = self.dictionary.collocation(
            &[surface, lemma],
            "-",
            &[verb_lemma],
            CollocCondSet::NONE,
        )?;
        let (phrase, descriptive) = (hit.phrase, hit.descriptive);
        let kind = if descriptive {
            crate::conjugate::PredKind::Descriptive
        } else {
            crate::conjugate::PredKind::Action
        };
        let mut stem = crate::conjugate::Stem::from_dictionary_form_with(phrase, kind, hit.conj)?;
        if dekiru {
            stem = grammar::predicate_chain::potential_stem(&stem);
        }
        if tail.is_some_and(|t| semantic_class::has_exact_lemma(t, SemClass::PlanSugiruLemma)) {
            stem = stem.with_prefix("너무 ");
        }
        if !before.is_empty() {
            let mut words = Vec::new();
            for token in before {
                if semantic_class::has_sym(token.surface.sym(), SemClass::PlanYaseSurface) {
                    words.push("억지로".to_owned());
                    continue;
                }
                let entry = lexicon::realize_content_word(self.dictionary, token)?;
                words.push(entry.korean.to_owned());
            }
            stem = stem.with_prefix(&format!("{} ", words.join(" ")));
        }
        let row_key = format!("{lemma}-{verb_lemma}");
        let via = crate::conjugate::LexVia::Collocation {
            resultative: hit.resultative,
            past_state: hit.past_state,
        };
        Some(stem.with_source(row_key, via))
    }

    pub(super) fn ukagau_stem(&self, tokens: &[Token], segment: &Bunsetsu) -> Option<crate::conjugate::Stem> {
        let verb = ukagau_verb(tokens, segment)?;
        let function = segment.function(tokens);
        let source = self.ukagau_source(tokens, segment.span.start, function)?;
        let word = source.korean_verb(verb, function)?;
        crate::conjugate::Stem::from_dictionary_form(word, crate::conjugate::PredKind::Action)
    }

    fn ukagau_source<'t>(
        &self,
        tokens: &'t [Token],
        start: usize,
        function: &[Token],
    ) -> Option<UkagauSource<'t>> {
        if start < 2 {
            return None;
        }
        let past_or_progressive = ukagau_past_or_progressive(function);
        let (prev_index, skipped) =
            ukagau_particle_position(tokens, start, past_or_progressive, self.line.gap_before(start));
        let source = UkagauSource {
            particle: &tokens[prev_index],
            before: &tokens[prev_index - 1],
            past_or_progressive,
            skipped,
        };
        source.is_marked().then_some(source)
    }

    pub(super) fn name_quote_stem(&self, tokens: &[Token], segment: &Bunsetsu) -> Option<crate::conjugate::Stem> {
        use crate::case_frame::{self, CaseParticle, CaseRole, Via};
        let [verb] = segment.content(tokens) else {
            return None;
        };
        if !verb.is(pos::VERB) {
            return None;
        }
        if segment.function(tokens).iter().any(|token| {
            token.has_voice_lemma()
        }) {
            return None;
        }
        let quoted = quote::quote_say_of(tokens, self.state.nodes.last()?, segment.span.start)?;
        if !matches!(quoted.role, Some(CaseRole::Quote | CaseRole::QuoteAdjective)) {
            return None;
        }
        let lemma = verb.lemma.as_str();
        let (row, realize) = case_frame::lemma_realize(CaseParticle::To, lemma)?;
        let stem = crate::conjugate::Stem::from_dictionary_form(
            case_frame::dictionary_form(realize),
            crate::conjugate::PredKind::Action,
        )?;
        case_frame::log_via(row, Via::NameQuote, "と", lemma);
        Some(stem)
    }
}
