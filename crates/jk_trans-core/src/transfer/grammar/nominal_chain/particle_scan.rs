use jk_trans_text::letters;
use crate::noun_class::{self, NounClass};
use super::*;
use crate::transfer::context::punct::{ELLIPSIS_MARKS, is_opening_quote_surface};
use super::super::guard::function_scan;
use super::super::stages::first_hit;

const POLITE_TOPIC_FILLER_TEXT: &str = "요";

const WH_TIME_ADDITIVE_TEXT: &str = "나";
const WH_ADDITIVE_TEXT: &str = "든";
const TIME_NANTE_ASK_AGAIN_TEXT: &str = " 뭐라고";
const COPULA_ONLY_AND_TEXT: &str = "이고";
const ONLY_TOPIC_TEXT: &str = "으로는";

#[derive(Clone, Copy)]
enum OnlyTopicMark {
    Bare,
    Wa,
    Mo,
}

impl OnlyTopicMark {
    fn of_function(function: &[Token]) -> Option<Self> {
        match function {
            [] => Some(Self::Bare),
            [wa] if wa.is_lemma(pos::BINDING_PARTICLE, "は") => Some(Self::Wa),
            [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => Some(Self::Mo),
            _ => None,
        }
    }
}

const ONLY_NI_TEXTS: [[&str; 3]; 2] = [["에만", "에만은", "에만도"], ["한테만", "한테만은", "한테만도"]];

fn only_ni_text(personal: bool, mark: OnlyTopicMark) -> &'static str {
    ONLY_NI_TEXTS[usize::from(personal)][mark as usize]
}

#[derive(Clone, Copy)]
enum FillerRegister {
    Plain,
    Polite,
}

fn is_soft_interjection(token: &Token) -> bool {
    token.is_plain_final_particle(SemClass::FinalNeNa)
}

fn closes_clause(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL)
        || token.is(pos::FINAL_PARTICLE)
        || token.is(pos::CONJUNCTIVE_PARTICLE)
        || token.is(pos::VERB)
        || token.is(pos::AUX_VERB)
}

fn is_discourse_opener(token: &Token) -> bool {
    is_interjection(token) || token.is(pos::CONJUNCTION)
}

fn is_compound_part(token: &Token) -> bool {
    token.is(pos::NOUN) || token.is(pos::PRONOUN) || token.is(pos::SUFFIX) || token.is(pos::PREFIX)
}

fn is_address_phrase_token(token: &Token) -> bool {
    token.is(pos::NOUN_PROPER)
        || token.is(pos::PRONOUN)
        || token.is(pos::SUFFIX)
        || semantic_class::has_sym(token.surface.sym(), SemClass::VocativeAddressWord)
}

fn opens_quotation(token: &Token) -> bool {
    token.is(pos::BRACKET_OPEN) && is_opening_quote_surface(token.surface.as_ref())
}

fn is_closing_punctuation(token: &Token) -> bool {
    !token.is(pos::BRACKET_OPEN)
        && (token.is(pos::SUPPLEMENTARY_SYMBOL)
            || (!token.is_vacant() && !token.surface.chars().any(letters::is_alphanumeric)))
}

fn is_interjection(token: &Token) -> bool {
    token.is(pos::INTERJECTION)
}

fn copula_register(copula: &Token) -> Option<FillerRegister> {
    if !copula.form.is_plain(JaForm::Terminal) {
        return None;
    }
    if copula.is_desu_aux() {
        Some(FillerRegister::Polite)
    } else if copula.is_da_aux() {
        Some(FillerRegister::Plain)
    } else {
        None
    }
}

impl FunctionScan<'_> {
    fn datte_additive_site(&self) -> bool {
        (self.index == self.function_start
            || matches!(self.particles.last(), Some(ParticleKind::Comitative)))
            && self.cur().is_copula(CopulaForm::Plain)
            && self.ahead(1).is(pos::ADVERBIAL_PARTICLE)
    }

    fn is_datte_personal_pronoun_closing(&self) -> bool {
        let pronoun_head = plural_suffix_host_head(self.bunsetsu.content(self.tokens), self.head);
        self.quote_next.is_final()
            && !self.quote_next.is_question_punct()
            && (is_disparaged_pronoun(pronoun_head) || pronoun_head.is_first_person_plural_lemma())
            && !topic_precedes_in_clause(self.tokens, self.bunsetsu.content.start)
    }

    fn datte_additive_allowed(&self, person_like: bool) -> bool {
        let person_like = person_like || self.is_datte_known_fact_holder();
        let sentence_final = self.quote_next.is_final();
        if datte_echoes(self.tokens, self.bunsetsu, self.index, self.quote_next) {
            return false;
        }
        let adnominal_quote = self.index == self.function_start
            && !person_like
            && self.quote_next.next_is_formal_nominal_head();
        (!sentence_final
            || self.is_datte_personal_pronoun_closing()
            || self.is_datte_listed_or_resumed_noun()
            || self.is_datte_trailing_off_person())
            && !adnominal_quote
            && (!self.quote_next.quote.licenses_tte_quote()
                || (person_like && !self.quote_next.quote.nante_quote())
                || self.is_datte_time_concession()
                || self.is_datte_talk_partner())
    }

    fn is_datte_talk_partner(&self) -> bool {
        matches!(self.particles.last(), Some(ParticleKind::Comitative))
            && names_a_person(self.head)
            && self.tokens.get(self.index + 2).is_some_and(|verb| {
                semantic_class::has_exact_lemma(verb, SemClass::TalkWithVerb)
            })
    }

    fn is_datte_time_concession(&self) -> bool {
        names_a_time(self.bunsetsu.content(self.tokens)) && !self.tells_the_time_after_datte()
    }

    fn tells_the_time_after_datte(&self) -> bool {
        let Some(verb) = self.tokens[self.index + 2..]
            .iter()
            .take_while(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
            .find(|token| token.is(pos::VERB))
        else {
            return false;
        };
        let lemma = verb.lemma.untagged_sym();
        let is_in = |class| semantic_class::has_sym(lemma, class);
        let told = is_in(SemClass::QuoteVerbFactive)
            || ((is_in(SemClass::QuoteVerbCore) || is_in(SemClass::QuoteVerbRemoteTo))
                && !is_in(SemClass::QuoteVerbDarou));
        told || (is_in(SemClass::QuoteVerbTteOnly)
            && topic_precedes_in_clause(self.tokens, self.bunsetsu.content.start))
    }

    fn is_datte_known_fact_holder(&self) -> bool {
        let head_at = self.bunsetsu.content.end.saturating_sub(1);
        let unmodified = head_at.checked_sub(1).and_then(|before| self.tokens.get(before)).is_none_or(
            |before| before.is(pos::SUPPLEMENTARY_SYMBOL) || before.is(pos::BINDING_PARTICLE),
        );
        unmodified
            && semantic_class::has_exact_lemma(self.head, SemClass::Person)
            && self.quote_next.next_is_factive_verb()
            && !self.tokens[self.index + 2..]
                .iter()
                .take_while(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
                .any(Token::is_ta_aux)
    }

    fn is_datte_listed_or_resumed_noun(&self) -> bool {
        (self.head.is(pos::NOUN) || self.head.is(pos::PRONOUN))
            && !self.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
            && !self.quote_next.is_question_punct()
            && !topic_precedes_in_clause(self.tokens, self.bunsetsu.content.start)
            && (self.follows_parallel_datte() || self.resumes_after_datte_pause())
    }

    fn is_datte_trailing_off_person(&self) -> bool {
        let after = &self.tokens[self.index + 2..];
        let pause = after
            .iter()
            .take_while(|token| token.surface.chars().all(|c| ELLIPSIS_MARKS.contains(&c)))
            .count();
        let clefted = matches!(
            &self.tokens[..self.bunsetsu.span.start],
            [.., no, wa] if no.is(pos::NOMINALIZING_PARTICLE) && wa.surface.as_ref() == "は"
        );
        pause > 0
            && !clefted
            && !self.head.is(pos::PRONOUN)
            && (is_personal(self.head) || (is_datte_person_like(self.head) && !self.follows_topic()))
            && !self.quote_next.is_question_punct()
            && !after.get(pause).is_some_and(|next| next.surface.starts_with(['?', '？']))
    }

    fn follows_topic(&self) -> bool {
        self.tokens[..self.bunsetsu.span.start]
            .iter()
            .rev()
            .take_while(|token| !token.is_sentence_end_mark())
            .any(|token| token.is_surface(pos::BINDING_PARTICLE, "は"))
    }

    fn follows_parallel_datte(&self) -> bool {
        self.tokens[..self.index]
            .windows(2)
            .rev()
            .take_while(|pair| !pair.iter().any(Token::is_sentence_end_mark))
            .any(|pair| {
                pair[0].is_copula(CopulaForm::Plain)
                    && pair[1].is_surface(pos::ADVERBIAL_PARTICLE, "って")
            })
    }

    fn resumes_after_datte_pause(&self) -> bool {
        let after = &self.tokens[self.index + 2..];
        let pause = after
            .iter()
            .take_while(|token| token.surface.chars().all(|c| ELLIPSIS_MARKS.contains(&c)))
            .count();
        pause > 0
            && after.get(pause).is_some_and(|next| next.surface.chars().any(letters::is_alphanumeric))
    }

    fn datte_additive_particle(&self) -> ParticleKind {
        let wh = self.index == self.function_start
            && !(self.head.lemma.as_ref() == "何" && self.quote_next.is_comma())
            && self.head.is(pos::PRONOUN)
            && semantic_class::has_text(self.head.lemma.text(), SemClass::WhWordLemmaFive);
        if !wh {
            return ParticleKind::Additive;
        }
        ParticleKind::LikeText(if self.head.lemma.as_ref() == "何時" {
            WH_TIME_ADDITIVE_TEXT
        } else {
            WH_ADDITIVE_TEXT
        })
    }

    pub(super) fn step(&mut self) -> Option<Step> {
        first_hit!(site = &*self, |member| member(&mut *self);
            function_scan::DATTE_ADDITIVE => Self::try_datte_additive,
            function_scan::TEMPORAL_NI_COPULA => Self::try_temporal_ni_copula,
            function_scan::PERSONAL_NA => Self::try_personal_na,
            function_scan::OBJECT_TSUU => Self::try_object_tsuu,
            function_scan::TOPIC_YO => Self::try_topic_yo,
            function_scan::TOPIC_FILLER => Self::try_topic_filler,
            function_scan::SUBJECT_YO => Self::try_subject_yo,
            function_scan::SUBJECT_KASHIRA => Self::try_subject_kashira,
            function_scan::KA_TO_KA => Self::try_ka_to_ka,
            function_scan::OR_SOMETHING_FINAL => Self::try_or_something_final,
            function_scan::OR_SOMETHING_QUESTION => Self::try_or_something_question,
            function_scan::FINAL_NE_SA => Self::try_final_ne_sa,
            function_scan::CASE_QUESTION => Self::try_case_question,
            function_scan::COMMA_SA => Self::try_comma_sa,
            function_scan::QUOTE_NO_TAIL => Self::try_quote_no_tail,
            function_scan::QUOTE_BA => Self::try_quote_ba,
            function_scan::MARKED_TSUU => Self::try_marked_tsuu,
            function_scan::HEAD_TSUU => Self::try_head_tsuu,
            function_scan::NI_NANTE => Self::try_ni_nante,
            function_scan::NANTE_KOTO_NAI => Self::try_nante_koto_nai,
            function_scan::COPULA_NANTE => Self::try_copula_nante,
            function_scan::TIME_NANTE => Self::try_time_nante,
            function_scan::LIMIT_NANTE => Self::try_limit_nante,
            function_scan::TIME_NANKA => Self::try_time_nanka,
            function_scan::ADVERBIAL_NANKA => Self::try_adverbial_nanka,
            function_scan::NANKA_TAIL => Self::try_nanka_tail,
            function_scan::NANKA_TOPIC => Self::try_nanka_topic,
            function_scan::NANKA_NOT_THAT => Self::try_nanka_not_that,
            function_scan::NANKA_DISPARAGING => Self::try_nanka_disparaging,
            function_scan::NANTE_NANKA => Self::try_nante_nanka,
            function_scan::BARE_JA => Self::try_bare_ja,
            function_scan::INSTRUMENTAL_DE => Self::try_instrumental_de,
            function_scan::DE_ARU_JA_NAI => Self::try_de_aru_ja_nai,
            function_scan::DAKE_NI_CAUSE => Self::try_dake_ni_cause,
            function_scan::ONLY_NI => Self::try_only_ni,
            function_scan::COPULA_ONLY => Self::try_copula_only,
            "OnlyTopic" => Self::try_only_topic,
            function_scan::DE_RESTRICTIVE => Self::try_de_restrictive,
            "QuoteOnlyDe" => Self::try_quote_only_de,
            function_scan::CLAUSE_MEDIAL_NE => Self::try_clause_medial_ne,
            "Copula" => Self::try_copula,
            function_scan::TOPIC_QUOTE => Self::try_topic_quote,
            function_scan::FROM_CERTAIN => Self::try_from_certain,
            "Particle" => Self::try_particle,
        )
    }

    fn try_datte_additive(&mut self) -> Step {
        if !self.datte_additive_site() {
            return Step::NoMatch;
        }
        let person_like = is_datte_person_like(self.head);
        let quotes = self.index == self.function_start
            && datte_closes_quote(self.tokens, self.bunsetsu, self.index, self.quote_next);
        if quotes || !self.datte_additive_allowed(person_like) {
            return Step::NoMatch;
        }
        let particle = self.datte_additive_particle();
        self.particles.push(particle);
        self.index += 2;
        Step::Next
    }

    fn try_temporal_ni_copula(&mut self) -> Step {
        let matched = (self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
                || semantic_class::has_text(self.head.lemma.text(), SemClass::TsugiAtoLemma))
            && self.cur().is(pos::CASE_PARTICLE)
            && self.tokens.get(self.index + 1).is_some_and(|next| {
                next.is(pos::AUX_VERB)
                    && next.has_bare_copula_spelling()
            });
        self.advance_if(matched, 1)
    }

    fn try_personal_na(&mut self) -> Step {
        let matched = self.head.is(pos::PRONOUN)
            && semantic_class::has_text(self.head.lemma.text(), SemClass::OmaePronounLemma)
            && self.cur().is(pos::FINAL_PARTICLE)
            && !self.cur().has_wave_dash()
            && self.quote_next.is_final_or_comma();
        self.take_if(matched, 1, ParticleKind::FinalMaliya)
    }

    fn try_object_tsuu(&mut self) -> Step {
        let matched = self.cur().is_tsuu_aux()
            && self.cur().form.is_plain(JaForm::Adnominal);
        self.take_if(matched, 1, ParticleKind::LikeText(" 말하는"))
    }

    fn try_topic_yo(&mut self) -> Step {
        let matched = self.cur().is(pos::FINAL_PARTICLE)
            && !self.cur().has_wave_dash();
        self.take_if(matched, 1, ParticleKind::FinalMaliya)
    }

    fn try_subject_yo(&mut self) -> Step {
        self.finish_subject_final(FrameEnding::ASSERTIVE, "chain.subject_yo")
    }

    fn try_subject_kashira(&mut self) -> Step {
        self.finish_subject_final(FrameEnding::WONDER, "chain.subject_kashira")
    }

    fn asks_subject(&self) -> bool {
        self.quote_next.is_question_punct()
            || is_interrogative_pronoun_head(self.head)
            || (self.head.is(pos::PRONOUN)
                && semantic_class::has_text(self.head.lemma.text(), SemClass::WhWordLemmaFive))
    }

    fn finish_subject_final(&mut self, ending: FrameEnding, rule_id: &'static str) -> Step {
        if !self.asks_subject() {
            return Step::NoMatch;
        }
        Step::Done(Some(NominalTail::Copula(Inflection::plain(ending, rule_id))))
    }

    fn try_ka_to_ka(&mut self) -> Step {
        let matched = !self.head.is(pos::PRONOUN)
            && !self.head.is(pos::ADVERB)
            && (self.cur().is(pos::FINAL_PARTICLE) || self.cur().is(pos::ADVERBIAL_PARTICLE))
            && !self.cur().has_wave_dash()
            && self.ahead(1).is(pos::CASE_PARTICLE)
            && self.ahead(2).is(pos::ADVERBIAL_PARTICLE);
        self.take_if(matched, 1, ParticleKind::LikeText("인지"))
    }

    fn try_or_something_final(&mut self) -> Step {
        let matched = self.cur().is(pos::FINAL_PARTICLE)
            && !self.cur().has_wave_dash();
        self.take_if(matched, 1, ParticleKind::FinalMaliya)
    }

    fn try_or_something_question(&mut self) -> Step {
        if self.cur().is(pos::FINAL_PARTICLE)
            && !self.cur().has_wave_dash()
            && (self.index + 1 == self.function_end
                || (self.index + 2 == self.function_end
                    && self.ahead(1).is_lemma(pos::FINAL_PARTICLE, "い")))
        {
            self.index = self.function_end;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_final_ne_sa(&mut self) -> Step {
        self.advance_if(self.cur().is(pos::FINAL_PARTICLE), 1)
    }

    fn topic_marker_precedes(&self) -> bool {
        self.index > 0 && self.behind(1).is_lemma(pos::BINDING_PARTICLE, "は")
    }

    fn topic_filler_register(&self) -> Option<FillerRegister> {
        if !self.topic_marker_precedes() {
            return None;
        }
        let tail = &self.tokens[self.index..self.function_end];
        if self.particles.is_empty() && super::super::content::is_lone_ne_final(tail) {
            return Some(FillerRegister::Plain);
        }
        match tail {
            [copula, particle] if is_soft_interjection(particle) => copula_register(copula),
            _ => None,
        }
    }

    fn try_topic_filler(&mut self) -> Step {
        let Some(register) = self.topic_filler_register() else {
            return Step::NoMatch;
        };
        if matches!(register, FillerRegister::Polite) {
            self.particles.push(ParticleKind::LikeText(POLITE_TOPIC_FILLER_TEXT));
        }
        self.index = self.function_end;
        Step::Next
    }

    fn head_is_noun_like(&self) -> bool {
        self.head.is(pos::NOUN) || self.head.is(pos::PRONOUN) || self.head.is(pos::SUFFIX)
    }

    fn head_is_addressee(&self) -> bool {
        self.head.is(pos::PRONOUN)
            || self.head.is(pos::NOUN_PROPER_PERSON)
            || (self.head.is(pos::SUFFIX)
                && semantic_class::has_sym(self.head.surface.sym(), SemClass::VocativeSuffix))
            || semantic_class::has_sym(self.head.surface.sym(), SemClass::VocativeAddressWord)
    }

    fn clause_start(&self) -> usize {
        self.tokens[..self.bunsetsu.span.start]
            .iter()
            .rposition(closes_clause)
            .map_or(0, |boundary| boundary + 1)
    }

    fn subject_precedes_in_clause(&self) -> bool {
        (self.clause_start()..self.bunsetsu.span.start).any(|at| {
            crate::transfer::grammar::marks_nominal_topic(
                self.tokens,
                at,
                SemClass::GmodWaGaSurface,
            )
        })
    }

    fn head_is_second_person_pronoun(&self) -> bool {
        let surface = self.head.surface.sym();
        self.head.is(pos::PRONOUN)
            && semantic_class::has_sym(surface, SemClass::SecondPersonPronounSurface)
    }

    fn clause_prefix(&self) -> &[Token] {
        &self.tokens[self.clause_start()..self.bunsetsu.span.start]
    }

    fn head_opens_clause(&self) -> bool {
        let head_at = self.bunsetsu.content.end.saturating_sub(1);
        let compound = self.tokens.get(self.bunsetsu.span.start..head_at).unwrap_or_default();
        let calls_out_to_listener = self.head_is_second_person_pronoun();
        let opens = |token: &Token| {
            is_discourse_opener(token) || (calls_out_to_listener && token.is(pos::ADVERB))
        };
        self.clause_prefix().iter().all(opens) && compound.iter().all(is_compound_part)
    }

    fn interjections_end_at(&self, end: usize) -> bool {
        let before = &self.tokens[..end];
        let run_start = before.iter().rposition(closes_clause).map_or(0, |boundary| boundary + 1);
        let run = &before[run_start..];
        !run.is_empty() && run.iter().all(is_interjection)
    }

    fn head_echoes_interjection(&self) -> bool {
        self.interjections_end_at(self.bunsetsu.span.start)
    }

    fn interjection_precedes_across_comma(&self) -> bool {
        let start = self.bunsetsu.span.start;
        let comma_before = start > 0 && self.tokens[start - 1].is(pos::COMMA);
        self.interjections_end_at(start - usize::from(comma_before))
    }

    fn head_is_person_pronoun(&self) -> bool {
        semantic_class::has_sym(self.head.surface.sym(), SemClass::PersonPronoun)
            || semantic_class::has_sym(self.head.lemma.sym(), SemClass::PersonPronoun)
    }

    fn symbol_follows_ne(&self) -> bool {
        self.tokens.get(self.function_end).is_some_and(is_closing_punctuation)
    }

    fn only_symbols_follow_ne(&self) -> bool {
        let after = &self.tokens[self.function_end..];
        !after.is_empty() && after.iter().all(is_closing_punctuation)
    }

    fn utterance_ends_after_ne(&self) -> bool {
        self.quote_next.punct.ellipsis_only_next || self.only_symbols_follow_ne()
    }

    fn ne_confirms_head(&self) -> bool {
        self.utterance_ends_after_ne()
            && !self.head_is_person_pronoun()
            && (!self.head.is(pos::NOUN_PROPER_PERSON) || self.interjection_precedes_across_comma())
    }

    fn name_continues_after_ne(&self) -> bool {
        let Some(next) = self.tokens.get(self.function_end) else {
            return false;
        };
        let title_follows = semantic_class::has_sym(next.surface.sym(), SemClass::VocativeSuffix)
            && (next.is(pos::SUFFIX) || self.head.is(pos::NOUN_PROPER));
        title_follows && !self.head.is(pos::PRONOUN) && !self.origins.gap_before(self.function_end)
    }

    fn quoted_word_continues_after_ne(&self) -> bool {
        matches!(
            &self.tokens[self.function_end..],
            [close, next, ..]
                if close.is(pos::BRACKET_CLOSE)
                    && (next.is(pos::FINAL_PARTICLE) || next.is(pos::AUX_VERB))
        )
    }

    fn sentence_closes_after_ne(&self) -> bool {
        self.symbol_follows_ne()
            && self.quote_next.is_terminal_punct()
            && !self.quote_next.punct.ellipsis_only_next
    }

    fn boundary_follows_ne(&self) -> bool {
        self.quote_next.is_comma()
            || self.symbol_follows_ne()
            || self.origins.gap_before(self.function_end)
    }

    fn address_closes_sentence(&self) -> bool {
        let after = &self.tokens[self.function_end..];
        let phrase_len = after.iter().take_while(|token| is_address_phrase_token(token)).count();
        let (phrase, rest) = after.split_at(phrase_len);
        !phrase.is_empty() && rest.first().is_none_or(is_closing_punctuation)
    }

    fn next_is_bunsetsu(&self) -> bool {
        matches!(
            self.quote_next.kind(),
            Some(
                BunsetsuKind::Nominal
                    | BunsetsuKind::Predicate
                    | BunsetsuKind::Adverbial
                    | BunsetsuKind::Independent
            )
        )
    }

    fn ne_is_clause_medial(&self) -> bool {
        if self.subject_precedes_in_clause()
            || self.head.is(pos::ADJECTIVAL_NOUN_LIKE)
            || self.head.is_formal_noun()
            || self.sentence_closes_after_ne()
            || self.name_continues_after_ne()
            || self.quoted_word_continues_after_ne()
        {
            return false;
        }
        if self.boundary_follows_ne() {
            return self.head_is_addressee() && self.head_opens_clause() && !self.ne_confirms_head();
        }
        self.next_is_bunsetsu()
            && !self.address_closes_sentence()
            && !self.head_echoes_interjection()
    }

    fn try_clause_medial_ne(&mut self) -> Step {
        let tail = &self.tokens[self.index..self.function_end];
        if self.head_is_noun_like()
            && super::super::content::is_lone_ne_final(tail)
            && self.ne_is_clause_medial()
        {
            self.index = self.function_end;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn is_ka_before_note(&self) -> bool {
        self.cur().is_lemma(pos::ADVERBIAL_PARTICLE, "か")
            && self
                .tokens
                .get(self.function_end)
                .is_some_and(|t| t.is(pos::BRACKET_OPEN) && !opens_quotation(t))
    }

    fn try_case_question(&mut self) -> Step {
        if !(self.behind(1).surface.as_ref() == "で"
                && self.index >= self.function_start + 2
                && self.behind(2).surface.as_ref() == "と")
            && !matches!(self.particles.last(), Some(ParticleKind::Enumerate { .. }))
            && (self.cur().is(pos::FINAL_PARTICLE) || self.is_ka_before_note())
            && (self.index + 1 == self.function_end
                || (self.index + 2 == self.function_end
                    && self.ahead(1).is_plain_final_particle(SemClass::FinalINeLemma)))
            && self
                .tokens
                .get(self.function_end)
                .is_none_or(|t| t.is(pos::SUPPLEMENTARY_SYMBOL) && !opens_quotation(t))
        {
            self.particles.push(ParticleKind::LikeText("인가"));
            self.index = self.function_end;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_comma_sa(&mut self) -> Step {
        let matched = self.cur().is(pos::FINAL_PARTICLE)
            && (self.head.is(pos::NOUN) || self.head.is(pos::PRONOUN));
        self.advance_if(matched, 1)
    }

    fn try_quote_no_tail(&mut self) -> Step {
        if self.is_hearsay_to_no() {
            let ending = ir::quote_adnominal(QuoteMood::Declarative);
            let inflection = Inflection::plain(ending, "chain.quote_no_hearsay");
            return Step::Done(Some(NominalTail::Copula(inflection)));
        }
        if (self.head.is(pos::NOUN)
                || self.head.is(pos::PRONOUN)
                || self.head.is(pos::SUFFIX_NOMINAL))
            && let Some(kind) = quote_no_tail_kind(&self.tokens[self.index..self.function_end])
        {
            let ending = kind;
            let inflection = Inflection::plain(ending, "chain.quote_no_nominal");
            return Step::Done(Some(NominalTail::Copula(inflection)));
        }
        Step::NoMatch
    }

    fn is_hearsay_to_no(&self) -> bool {
        matches!(
            &self.tokens[self.index..self.function_end],
            [to, no] if to.is_surface(pos::CASE_PARTICLE, "と") && no.is_surface(pos::CASE_PARTICLE, "の")
        ) && !is_personal(self.head)
            && !self.head.is(pos::PRONOUN)
            && !semantic_class::has_exact_lemma(self.head, SemClass::Person)
            && self.quote_next.next_states_a_report()
    }

    fn try_quote_ba(&mut self) -> Step {
        if (is_tte_or_tsuu(self.cur())
                || (self.cur().is_tsuu_aux()
                    && self.cur().surface.as_ref() == "て"
                    && (is_personal(self.head)
                        || semantic_class::has_text(&self.head.surface, SemClass::Person))))
            && self.ahead(1).is(pos::CONJUNCTIVE_PARTICLE)
            && (self.head.is(pos::NOUN)
                || self.head.is(pos::PRONOUN)
                || self.head.is(pos::SUFFIX_NOMINAL))
        {
            if self.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) && self.particles.is_empty() {
                let inflection = Inflection::plain(
                    ir::insistent(QuoteMood::Declarative),
                    "chain.shaped_noun_insistent",
                );
                return Step::Done(Some(NominalTail::Copula(inflection)));
            }
            self.particles.push(ParticleKind::QuoteTopicEmphatic);
            self.index += 2;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_marked_tsuu(&mut self) -> Step {
        if self.cur().is_tsuu_aux()
            && self.cur().form.is_plain(JaForm::Adnominal)
            && (self.head.is(pos::NOUN)
                || self.head.is(pos::PRONOUN)
                || self.head.is(pos::SUFFIX_NOMINAL))
            && let Some(last) = self.particles.last().copied()
            && !matches!(last, ParticleKind::Object)
        {
            if self.behind(1).is_surface(pos::CASE_PARTICLE, "に")
                && semantic_class::has_text(self.head.lemma.text(), SemClass::IsshoLemma)
                && matches!(last, ParticleKind::Locative | ParticleKind::Dative { .. })
            {
                self.particles.pop();
                self.particles.push(ParticleKind::QuoteAsNominal);
                self.index += 1;
                return Step::Next;
            }
            self.particles.push(match last {
                ParticleKind::Topic
                | ParticleKind::TopicIn
                | ParticleKind::TopicAt
                | ParticleKind::TopicWith
                | ParticleKind::TopicInPerson
                | ParticleKind::TopicFrom(_)
                | ParticleKind::Additive
                | ParticleKind::AlsoAt
                | ParticleKind::AlsoIn
                | ParticleKind::AlsoInPerson
                | ParticleKind::AlsoFrom(_)
                | ParticleKind::Subject => ParticleKind::LikeText(" 그렇다는"),
                ParticleKind::OrSomething => ParticleKind::LikeText(" 하는"),
                ParticleKind::Genitive => ParticleKind::LikeText(" 것이라는"),
                _ => ParticleKind::QuoteAsNominal,
            });
            self.index += 1;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_head_tsuu(&mut self) -> Step {
        if self.cur().is_tsuu_aux()
            && self.cur().form.is_plain(JaForm::Adnominal)
            && (self.head.is(pos::NOUN)
                || self.head.is(pos::PRONOUN)
                || self.head.is(pos::SUFFIX_NOMINAL)
                || self.head.is(pos::NOMINALIZING_PARTICLE))
        {
            let kind = if self.quote_next.next_names_quoted_noun(self.head) {
                ParticleKind::QuoteAsNominal
            } else {
                ParticleKind::QuoteTopic
            };
            self.particles.push(kind);
            self.index += 1;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_ni_nante(&mut self) -> Step {
        if self.cur().is(pos::CASE_PARTICLE)
            && self.ahead(1).is(pos::ADVERBIAL_PARTICLE)
            && self.nante_head_ok()
        {
            self.particles
                .push(ParticleKind::LikeText(if is_dative_personal(self.head) {
                    "에게 뭐라고"
                } else {
                    "에 뭐라고"
                }));
            self.index += 2;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_nante_koto_nai(&mut self) -> Step {
        let matched = self.cur().is(pos::ADVERBIAL_PARTICLE)
            && (self.nante_head_ok() || self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE));
        self.take_if(matched, 1, ParticleKind::LikeText("는"))
    }

    fn try_copula_nante(&mut self) -> Step {
        if (self.index == self.function_start
            || (self.index == self.function_start + 1
                && self.tokens[self.function_start].is_surface(pos::CASE_PARTICLE, "に")))
            && self.cur().is_copula(CopulaForm::Plain)
            && self.ahead(1).is(pos::ADVERBIAL_PARTICLE)
            && (self.nante_head_ok() || self.head.is(pos::ADJECTIVAL_NOUN))
        {
            self.particles
                .push(if self.quote_next.quote.nante_quote_neg_thought() {
                    ParticleKind::NanteQuoteTopic
                } else if self.quote_next.quote.licenses_tte_quote()
                    || self.quote_next.next_is_yobu()
                    || self.quote_next.quote.nante_quote()
                {
                    ParticleKind::NanteQuote
                } else {
                    ParticleKind::NanteWonder
                });
            self.index += 2;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn nante_cue_follows(&self) -> bool {
        self.quote_next.is_comma()
            || self.quote_next.quote.licenses_tte_quote()
            || self.quote_next.quote.nante_quote()
            || self.quote_next.is_final()
            || self.quote_next.punct.ellipsis_only_next
    }

    fn time_nante_site(&self) -> bool {
        let time_word = predicate_chain::is_nante_time_word(self.head);
        let predicate_follows = self.quote_next.kind() == Some(BunsetsuKind::Predicate);
        self.cur().is(pos::ADVERBIAL_PARTICLE)
            && self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && (self.nante_cue_follows() || (predicate_follows && !time_word))
    }

    fn plain_predicate_follows(&self) -> bool {
        self.quote_next.kind() == Some(BunsetsuKind::Predicate)
            && !self.quote_next.quote.nante_quote()
            && !self.quote_next.quote.licenses_tte_quote()
            && !self.quote_next.is_comma()
            && !semantic_class::has_text(&self.head.surface, SemClass::HitoriFutariSurface)
    }

    fn time_nante_particle(&self) -> ParticleKind {
        let time_word = predicate_chain::is_nante_time_word(self.head);
        let asks_again = self.quote_next.quote.nante_quote()
            || self.quote_next.punct.ellipsis_only_next
            || self.quote_next.is_final();
        if asks_again && time_word {
            ParticleKind::LikeText(TIME_NANTE_ASK_AGAIN_TEXT)
        } else if self.quote_next.quote.nante_quote() {
            ParticleKind::NanteQuote
        } else if self.plain_predicate_follows() {
            ParticleKind::Nante
        } else {
            ParticleKind::NanteWonder
        }
    }

    fn try_time_nante(&mut self) -> Step {
        if !self.time_nante_site() {
            return Step::NoMatch;
        }
        let particle = self.time_nante_particle();
        self.particles.push(particle);
        self.index += 1;
        Step::Next
    }

    fn try_limit_nante(&mut self) -> Step {
        if self.cur().is(pos::ADVERBIAL_PARTICLE)
            && self.ahead(1).is(pos::ADVERBIAL_PARTICLE)
            && self.nante_head_ok()
        {
            let is_dake = self.cur().surface.as_ref() == "だけ";
            let predicate_follows = self.quote_next.kind() == Some(BunsetsuKind::Predicate)
                && !self.quote_next.quote.nante_quote()
                && !self.quote_next.quote.licenses_tte_quote();
            if !is_dake && predicate_follows {
                self.particles.push(ParticleKind::LikeText("까지는"));
            } else {
                self.particles.push(ParticleKind::LikeText(if is_dake {
                    "뿐"
                } else {
                    "까지"
                }));
                self.particles
                    .push(if self.quote_next.quote.nante_quote_neg_thought() {
                        ParticleKind::NanteQuoteTopic
                    } else if self.quote_next.quote.nante_quote() {
                        ParticleKind::NanteQuote
                    } else {
                        ParticleKind::NanteWonder
                    });
            }
            self.index += 2;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_time_nanka(&mut self) -> Step {
        let matched = self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && (predicate_chain::is_nante_time_word(self.head)
                || semantic_class::has_text(self.head.lemma.text(), SemClass::TimePointLemma))
            && self.cur().is(pos::ADVERBIAL_PARTICLE);
        self.take_if(matched, 1, ParticleKind::Topic)
    }

    fn try_adverbial_nanka(&mut self) -> Step {
        let matched = self.cur().is(pos::ADVERBIAL_PARTICLE)
            && self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && semantic_class::has_text(&self.head.surface, SemClass::AdverbIchiouSurface);
        self.take_if(matched, 1, ParticleKind::LikeText(" 뭐랄까"))
    }

    fn try_nanka_tail(&mut self) -> Step {
        if self.cur().is(pos::ADVERBIAL_PARTICLE)
            && self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && self.ahead(1).is(pos::BINDING_PARTICLE)
        {
            return self.advance_if(true, 1);
        }
        if self.cur().is(pos::ADVERBIAL_PARTICLE)
            && self.nante_head_ok()
            && let Some(text) = nanka_particle_text(self.head, self.ahead(1))
        {
            self.particles.push(ParticleKind::LikeText(text));
            self.index += 2;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_nanka_topic(&mut self) -> Step {
        let matched = self.cur().is(pos::ADVERBIAL_PARTICLE)
            && self.nante_head_ok()
            && (self.ahead(1).is_da_aux()
                || self.ahead(1).is_lemma(pos::CASE_PARTICLE, "で"))
            && semantic_class::has_sym(
                self.ahead(1).surface.sym(),
                SemClass::JaJaaSurface,
            )
            && !self.tokens[self.function_end..]
                .iter()
                .take(4)
                .find(|t| !t.is(pos::SUPPLEMENTARY_SYMBOL))
                .is_some_and(|t| {
                    t.is_nai()
                });
        let kind = if self.head.is(pos::PRONOUN) || self.head.is(pos::NOUN_PROPER_PERSON) {
            ParticleKind::Nanka
        } else {
            ParticleKind::LikeText(" 같은 걸로는")
        };
        self.take_if(matched, 2, kind)
    }

    fn try_nanka_not_that(&mut self) -> Step {
        let matched = self.cur().is(pos::ADVERBIAL_PARTICLE)
            && (self.nante_head_ok() || self.head.lemma.as_ref() == "為")
            && !self.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
            && nanka_not_that_follows(&self.tokens[self.index + 1..self.function_end]);
        self.take_if(matched, 1, ParticleKind::LikeText(" 같은 것"))
    }

    fn try_nanka_disparaging(&mut self) -> Step {
        let matched = self.cur().is(pos::ADVERBIAL_PARTICLE)
            && (self.cur().surface.as_ref() == "なんぞ" || self.index + 1 < self.function_end)
            && self.nante_head_ok()
            && self.head.surface.as_ref() != "n"
            && !self.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE);
        let kind = if self.cur().surface.as_ref() == "なんぞ" {
            ParticleKind::LikeText(" 따위")
        } else {
            ParticleKind::LIKE_THING
        };
        self.take_if(matched, 1, kind)
    }

    fn try_nante_nanka(&mut self) -> Step {
        if (self.index + 1 == self.function_end
                || (self.cur().surface.as_ref() == "なんて"
                    && self.ahead(1).is(pos::FINAL_PARTICLE)
                    && semantic_class::has(self.ahead(1).lemma.as_ref(), SemClass::FinalNeSa)
                    && !self.ahead(1).has_wave_dash()))
            && self.cur().is(pos::ADVERBIAL_PARTICLE)
            && (self.nante_head_ok()
                || (self.head.is(pos::ADJECTIVAL_NOUN) && self.quote_next.next_is_koto_noun()))
        {
            let kind = if self.cur().surface.as_ref() == "なんて" {
                if self.quote_next.quote.nante_quote() {
                    ParticleKind::NanteQuote
                } else if self.head.is_koto_noun() {
                    ParticleKind::Topic
                } else if self.quote_next.next_is_koto_noun() {
                    ParticleKind::Enumerate { with_coda: "이라는", without_coda: "라는" }
                } else {
                    ParticleKind::Nante
                }
            } else {
                ParticleKind::Nanka
            };
            self.particles.push(kind);
            self.index += 1;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_bare_ja(&mut self) -> Step {
        if self.cur().is(pos::CASE_PARTICLE) && self.cur().has_ja_surface()
        {
            let kind = if is_personal(self.head) {
                ParticleKind::AsPersonal
            } else {
                ParticleKind::AsGeneral
            };
            self.particles.push(kind);
            self.index += 1;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_instrumental_de(&mut self) -> Step {
        let de_with_final_ne = self.index + 2 == self.function_end
            && self.ahead(1).is_surface(pos::FINAL_PARTICLE, "ね")
            && self.quote_next.is_final();
        if (self.index + 1 == self.function_end || de_with_final_ne)
            && self.cur().is(pos::AUX_VERB)
            && (self.head.lemma.as_ref() == "事" && self.quote_next.is_final_or_comma()
                || de_with_final_ne && self.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE))
        {
            self.particles.push(ParticleKind::Instrumental);
            self.index += if de_with_final_ne { 2 } else { 1 };
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_de_aru_ja_nai(&mut self) -> Step {
        let matched = self.cur().is(pos::AUX_VERB)
            && self.ahead(1).is_lemma(pos::VERB, "有る")
            && self.ahead(1).form.is(JaForm::Terminal)
            && self.ahead(2).is_da_aux()
            && self.ahead(2).surface.as_ref() == "じゃ"
            && self.ahead(3).is_nai_adjective();
        self.advance_if(matched, 2)
    }

    fn copula_before_dake(&self) -> Option<(usize, bool)> {
        let is_da = |token: &Token, surface: &str| {
            token.is_da_aux() && token.surface.as_ref() == surface
        };
        let is_aru = |token: &Token, surface: &str| {
            token.is(pos::VERB) && token.lemma.as_ref() == "有る" && token.surface.as_ref() == surface
        };
        let first = self.at(0)?;
        if is_da(first, "な") {
            Some((1, false))
        } else if is_da(first, "だっ") && self.at(1).is_some_and(Token::is_ta_aux_surface) {
            Some((2, true))
        } else if is_da(first, "で") && self.at(1).is_some_and(|aru| is_aru(aru, "ある")) {
            Some((2, false))
        } else if is_da(first, "で")
            && self.at(1).is_some_and(|aru| is_aru(aru, "あっ"))
            && self.at(2).is_some_and(Token::is_ta_aux_surface)
        {
            Some((3, true))
        } else {
            None
        }
    }

    fn try_dake_ni_cause(&mut self) -> Step {
        let copula = self.copula_before_dake();
        let (copula_len, past) = copula.unwrap_or((0, false));
        let dake_at = self.index + copula_len;
        let is_nominal_head = self.head.is(pos::NOUN)
            || self.head.is(pos::PRONOUN)
            || self.head.is(pos::SUFFIX_NOMINAL)
            || self.head.is(pos::ADJECTIVAL_NOUN);
        if is_nominal_head
            && !self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && dake_at + 2 == self.function_end
            && self.tokens[dake_at].is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
            && self.tokens[dake_at + 1].is_surface(pos::CASE_PARTICLE, "に")
            && (copula.is_some()
                || (self.quote_next.is_comma()
                    && !is_ni_personal(self.head)
                    && !self.head.is(pos::PRONOUN)))
        {
            let shaped = self.head.is(pos::ADJECTIVAL_NOUN) || self.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE);
            self.particles.push(ParticleKind::CopulaAsMuch { past, shaped, topic: false });
            self.index = self.function_end;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn only_ni_is_ungoverned(&self) -> bool {
        match self.frame_for_head(&self.particles) {
            None => true,
            Some(role) => role == CaseRole::Choice && self.takes_person_dative(),
        }
    }

    fn is_only_ni_head(&self) -> bool {
        (self.head.is(pos::NOUN) || self.head.is(pos::PRONOUN) || self.head.is(pos::SUFFIX_NOMINAL))
            && (!self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) || self.is_adverbial_people_head())
    }

    fn is_adverbial_people_head(&self) -> bool {
        self.head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && noun_class::token_noun_classes(self.head)
                .iter()
                .any(|class| matches!(class, NounClass::Person | NounClass::Group))
            && self.only_ni_marks_a_recipient()
    }

    fn only_ni_marks_a_recipient(&self) -> bool {
        self.tokens[self.function_end.min(self.tokens.len())..]
            .iter()
            .find(|next| !next.is(pos::SUPPLEMENTARY_SYMBOL))
            .is_none_or(|next| {
                !next.has_naru_suru_lemma()
                    && !semantic_class::has_sym(next.lemma.sym(), SemClass::NiExperiencerVerb)
                    && !semantic_class::has_sym(next.lemma.sym(), SemClass::StemHostVerb)
            })
    }

    fn takes_person_dative(&self) -> bool {
        is_ni_personal(self.head) || self.is_adverbial_people_head()
    }

    fn only_ni_site(&self) -> bool {
        let ni_follows = self
            .tokens
            .get(self.index + 1)
            .is_some_and(|ni| ni.is_surface(pos::CASE_PARTICLE, "に"));
        let boundary_after = self
            .tokens
            .get(self.function_end)
            .is_some_and(|after| !after.is(pos::SUPPLEMENTARY_SYMBOL) || after.is(pos::COMMA));
        self.is_only_ni_head()
            && self.cur().is(pos::ADVERBIAL_PARTICLE)
            && !self.quote_next.next_is_naru()
            && ni_follows
            && boundary_after
            && self.only_ni_is_ungoverned()
    }

    fn try_only_ni(&mut self) -> Step {
        if !self.only_ni_site() {
            return Step::NoMatch;
        }
        let Some(mark) = OnlyTopicMark::of_function(&self.tokens[self.index + 2..self.function_end])
        else {
            return Step::NoMatch;
        };
        let text = only_ni_text(self.takes_person_dative(), mark);
        self.particles.push(ParticleKind::LikeText(text));
        self.index = self.function_end;
        Step::Next
    }

    fn is_copula_only_head(&self) -> bool {
        self.head.is(pos::NOUN)
            || self.head.is(pos::ADJECTIVAL_NOUN)
            || self.head.is(pos::PRONOUN)
            || self.head.is(pos::SUFFIX_NOMINAL)
            || self.head.is(pos::SUFFIX_ADJECTIVAL_NOUN)
    }

    fn is_dake_at(&self, offset: usize) -> bool {
        self.at(offset).is_some_and(|dake| dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ"))
    }

    fn is_copula_only_present(&self) -> bool {
        self.cur().surface.as_ref() == "な" && self.is_dake_at(1)
    }

    fn is_copula_only_past(&self) -> bool {
        self.cur().surface.as_ref() == "だっ"
            && self.tokens.get(self.index + 1).is_some_and(Token::is_ta_aux_surface)
            && self.is_dake_at(2)
    }

    fn take_copula_only(&mut self, past: bool) -> Step {
        let shaped = self.head.is(pos::ADJECTIVAL_NOUN)
            || self.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE);
        let width = if past { 3 } else { 2 };
        let before_aru = self.index + width == self.function_end
            && self
                .tokens
                .get(self.function_end)
                .is_some_and(|aru| aru.is(pos::VERB) && aru.lemma.as_ref() == "有る");
        self.particles.push(if before_aru {
            ParticleKind::CopulaAsMuch { past, shaped, topic: true }
        } else {
            ParticleKind::CopulaOnly { past, shaped }
        });
        self.index += width;
        if self.index + 1 == self.function_end
            && self.cur().is_surface(pos::CASE_PARTICLE, "で")
        {
            self.particles.push(ParticleKind::LikeText(COPULA_ONLY_AND_TEXT));
            self.index += 1;
        }
        Step::Next
    }

    fn try_copula_only(&mut self) -> Step {
        if !(self.is_copula_only_head() && self.cur().is(pos::AUX_VERB)) {
            return Step::NoMatch;
        }
        let present = self.is_copula_only_present();
        let past = self.is_copula_only_past();
        if present && self.head.lemma.as_ref() == "好き" && self.index + 2 == self.function_end {
            self.particles.push(ParticleKind::WantedAmount);
            self.index += 2;
            return Step::Next;
        }
        let fits_function = (present && self.index + 2 <= self.function_end)
            || (past && self.index + 3 <= self.function_end);
        if !fits_function {
            return Step::NoMatch;
        }
        self.take_copula_only(past)
    }

    fn only_topic_site(&self) -> bool {
        self.index > 0
            && (self.behind(1).is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
                || self.behind(1).is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり"))
            && (self.particles.is_empty()
                || matches!(self.particles.last(), Some(ParticleKind::Only | ParticleKind::Merely)))
    }

    fn is_only_ja(&self) -> bool {
        let token = self.cur();
        (token.is_da_aux()
            || token.is_lemma(pos::AUX_VERB, "じゃ")
            || token.is_lemma(pos::CASE_PARTICLE, "で"))
            && token.has_ja_surface()
            && self.index + 1 == self.function_end
            && !self
                .tokens
                .get(self.function_end)
                .is_some_and(|next| next.lemma_untagged() == "無い")
    }

    fn is_only_dewa(&self) -> bool {
        let token = self.cur();
        (token.is_surface(pos::CASE_PARTICLE, "で")
            || (token.is_da_aux() && token.surface.as_ref() == "で"))
            && self
                .tokens
                .get(self.index + 1)
                .is_some_and(|wa| wa.is_lemma(pos::BINDING_PARTICLE, "は"))
            && self.index + 2 == self.function_end
    }

    fn is_bakari_then_nai(&self) -> bool {
        self.behind(1).is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり")
            && self
                .tokens
                .get(self.function_end..)
                .and_then(|rest| rest.iter().find(|t| !t.is(pos::COMMA)))
                .is_some_and(|next| {
                    semantic_class::has_sym(next.lemma.untagged_sym(), SemClass::NonexistenceAdjective)
                })
    }

    fn try_only_topic(&mut self) -> Step {
        if !self.only_topic_site() {
            return Step::NoMatch;
        }
        let is_ja = self.is_only_ja();
        let is_dewa = self.is_only_dewa();
        if !((is_ja || is_dewa) && !self.is_bakari_then_nai()) {
            return Step::NoMatch;
        }
        self.particles.push(ParticleKind::LikeText(ONLY_TOPIC_TEXT));
        self.index += if is_ja { 1 } else { 2 };
        Step::Next
    }

    fn try_de_restrictive(&mut self) -> Step {
        if self.cur().is(pos::AUX_VERB)
            && self.ahead(1).is(pos::ADVERBIAL_PARTICLE)
            && (self.head.is(pos::NOUN) || self.head.is(pos::PRONOUN))
            && !self
                .tokens
                .get(self.function_end)
                .is_some_and(|next| semantic_class::has_sym(next.lemma.untagged_sym(), SemClass::ExistenceOrNegationWord))
        {
            let default = de_default_settled(self.tokens, self.index, self.head);
            self.particles.push(default_particle(default));
            self.index += 1;
            return Step::Next;
        }
        Step::NoMatch
    }

    fn try_quote_only_de(&mut self) -> Step {
        let is_de = self.cur().surface.as_ref() == "で"
            && (self.cur().is(pos::CASE_PARTICLE)
                || self.cur().is_da_aux());
        let de_closes_with_topic = self.index + 2 == self.function_end
            && self.tokens.get(self.index + 1).is_some_and(|t| {
                t.is(pos::BINDING_PARTICLE)
                    && semantic_class::has_sym(t.surface.sym(), SemClass::MoWaSurface)
            });
        let matched = is_de
            && self.index > 0
            && self.behind(1).is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
            && matches!(self.particles.last(), Some(ParticleKind::QuoteOnlyThat))
            && (self.index + 1 == self.function_end || de_closes_with_topic)
            && !self
                .tokens
                .get(self.function_end)
                .is_some_and(|after| semantic_class::has_sym(after.lemma.untagged_sym(), SemClass::ExistenceOrNegationWord));
        self.take_if(matched, 1, ParticleKind::Instrumental)
    }

    fn try_copula(&mut self) -> Step {
        if self.cur().is_de_copula()
            && super::de::is_aux_de_case_reading(self.tokens, self.index, self.head)
        {
            return Step::NoMatch;
        }
        let wonder_tail = !self.particles.is_empty()
            && crate::transfer::orphan_hosts::is_wonder_tail(&self.tokens[self.index..self.function_end]);
        let closing_ka_run = self.index == self.function_start
            && self.quote_next.is_final()
            && !is_interrogative_pronoun_head(self.head)
            && adverbial_ka_run_len(&self.tokens[self.index..self.function_end])
                == Some(self.function_end - self.index);
        let copula_entry = if closing_ka_run {
            Some(self.index)
        } else {
            copula_entry_point(
                self.tokens,
                self.index,
                self.index == self.function_start || wonder_tail,
            )
        };
        if let Some(copula_start) = copula_entry {
            let preceded_by_locative = self.particles.last().is_some_and(|kind| {
                matches!(
                    kind,
                    ParticleKind::Dative { .. }
                        | ParticleKind::Complement
                        | ParticleKind::Locative
                        | ParticleKind::Direction
                )
            });
            if let Some(inflection) = parse_copula_chain(
                self.tokens,
                copula_start,
                self.bunsetsu,
                self.quote_next,
                preceded_by_locative,
                false,
            ) {
                return Step::Done(Some(NominalTail::Copula(inflection)));
            }
        }
        Step::NoMatch
    }
}
