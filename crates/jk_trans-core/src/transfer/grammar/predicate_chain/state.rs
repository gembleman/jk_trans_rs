use crate::transfer::inflection::InflectionRole;
use crate::token::joined_surface;
use super::*;
use crate::ja_head::JaHead;

#[derive(Clone)]
pub struct ChainInput<'a> {
    pub tokens: &'a [Token],
    pub ctx: &'a crate::transfer::grammar::NeighborContext<'a>,
    pub dictionary: &'a Dictionary,
    pub content: &'a [Token],
    pub honored_verb: Option<Token>,
    pub head_is_potential_like: bool,
    pub has_honorific_prefix: bool,
    pub head_single_token: Option<&'a Token>,
    pub is_suru_bunsetsu: bool,
    pub content_ends_in_suru: bool,
    pub previous_ga_is_wake: bool,
    pub has_godan_potential_base: bool,
    pub passive_lexical_stem: Option<LexicalPassive>,
    pub te_aru_passive_stem: Option<LexicalPassive>,
    pub sino_verbal_passive_stem: Option<Stem>,
    pub move_verb_stem: Option<Stem>,
    pub long_causative: Option<Stem>,
    pub tail_negated_teiru: Option<NegatedTeiru>,
    pub perfect_negation_at: Option<usize>,
    pub construction: Option<&'a crate::transfer::construction::ConstructionMatch>,
    pub frame_match: Option<&'a crate::transfer::construction::FrameMatch>,
    pub function_start: usize,
    pub after_token: Option<&'a Token>,
    pub merged: bool,
}

impl<'a> ChainInput<'a> {
    pub fn next_first(&self) -> Option<&'a Token> { self.ctx.next.content_first_token }
    pub fn next_function_first(&self) -> Option<&'a Token> { self.ctx.next.function_first_token }
    pub fn adnominal_head_first(&self) -> Option<&'a Token> { self.ctx.adnominal_head_content_first_token }
    pub fn prev_last(&self) -> Option<&'a Token> { self.ctx.previous_content_last_token }
    pub fn prev_adverbial(&self) -> Option<&'a Token> { self.ctx.previous_adverbial_token }

    pub(super) fn token_before_or_none(&self, cursor: usize) -> Option<&'a Token> {
        cursor.checked_sub(1).and_then(|before| self.tokens.get(before))
    }

    pub(super) fn cform_before_or_head(&self, cursor: usize) -> Option<CForm> {
        if cursor == 0 { self.head_cform() } else { Some(self.tokens[cursor - 1].form) }
    }

    pub fn ki_ga_suru_before(&self, cursor: usize) -> Option<&Token> {
        let start = cursor.checked_sub(3)?;
        match self.tokens.get(start..cursor)? {
            [ki, ga, suru]
                if ki.is_lemma(pos::NOUN_COMMON_GENERAL, "気")
                    && ga.is_surface(pos::CASE_PARTICLE, "が")
                    && suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") =>
            {
                Some(suru)
            }
            _ => None,
        }
    }

    pub fn closes_or_comma(&self) -> bool {
        self.ctx.next.is_final_or_comma()
    }

    pub fn closes_or_bracket(&self) -> bool {
        self.ctx.next.is_final_or_bracket()
    }

    pub fn closes_comma_or_bracket(&self) -> bool {
        self.closes_or_bracket() || self.ctx.next.is_comma()
    }

    pub fn closes_or_symbol(&self) -> bool {
        self.ctx.next.is_final_or_symbol()
    }

    pub fn closes_comma_or_symbol(&self) -> bool {
        self.closes_or_symbol() || self.ctx.next.is_comma()
    }

    pub fn closes_or_terminal_punct(&self) -> bool {
        self.ctx.next.is_final() || self.ctx.next.is_terminal_punct()
    }

    pub fn closes_comma_or_terminal_punct(&self) -> bool {
        self.ctx.next.is_final() || self.ctx.next.is_comma() || self.ctx.next.is_terminal_punct()
    }

    pub fn koto_at(&self, idx: usize) -> Option<(crate::transfer::construction::KotoKind, usize)> {
        self.construction.and_then(|matched| matched.koto_kind_at(idx))
    }

    pub fn kamo_at(&self, idx: usize) -> bool {
        self.construction.is_some_and(|matched| matched.kamo_at(idx))
    }

    pub fn construction_at(&self, idx: usize, op: crate::transfer::construction::ConstructionOp) -> bool {
        self.construction.is_some_and(|matched| matched.op_at(idx, op))
    }

    pub fn construction_ending_at(
        &self,
        idx: usize,
        op: crate::transfer::construction::ConstructionOp,
    ) -> bool {
        self.construction.is_some_and(|matched| matched.op_ending_at(idx, op))
    }

    pub fn head_is_kudasai_request(&self) -> bool {
        self.content
            .last()
            .is_some_and(|aux| super::tail_prep::is_kudasai_request_form(aux, self.tokens))
    }

    pub fn starts_polite(&self) -> bool {
        self.head_is_kudasai_request() || self.head_is_honorific_nasai_command()
    }

    fn head_is_honorific_nasai_command(&self) -> bool {
        let [head, .., nasai] = self.content else {
            return false;
        };
        let verb = &self.content[self.content.len() - 2];
        let after_te = self.prev_last().is_some_and(Token::is_te_de);
        !after_te
            && !semantic_class::has_sym(verb.lemma.sym(), SemClass::NasaiGreetingVerb)
            && !verb.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
            && nasai.is_lemma(pos::VERB_NON_INDEPENDENT, "為さる")
            && nasai.form.is(JaForm::Imperative)
            && nasai.surface.as_ref() == "なさい"
            && (head.is_go_prefix() || head.is_lemma(pos::NOUN, "御覧"))
    }

    pub fn head_is_suru_command(&self) -> bool {
        self.content.last().is_some_and(|token| token.lemma.as_ref() == "為る")
    }

    pub fn head_is_verb_terminal(&self) -> bool {
        self.content
            .last()
            .is_some_and(|token| {
                (token.is(pos::VERB) || token.is(pos::SUFFIX_VERBAL)) && token.form.is_plain(JaForm::Terminal)
            })
            && !self.vacant_slot_before_function()
    }

    pub fn tokens_up_to(&self, cursor: usize) -> &'a [Token] {
        self.ctx
            .prev
            .lazy
            .env()
            .and_then(|env| env.tokens.get(..self.function_start + cursor))
            .unwrap_or_default()
    }

    fn vacant_slot_before_function(&self) -> bool {
        !self.tokens.is_empty()
            && self
                .ctx
                .prev
                .lazy
                .env()
                .is_some_and(|env| env.origins.vacant_slot_at(self.function_start))
    }

    pub fn head_is_predicate_adnominal(&self) -> bool {
        self.content.last().is_some_and(|token| {
            (token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::SUFFIX_VERBAL))
                && (token.form.is(JaForm::Terminal) || token.form.is(JaForm::Adnominal))
        })
    }

    pub fn topic_no_before_predicate(&self, cursor: usize) -> bool {
        if !self.is_final_plain_no(cursor) {
            return false;
        }
        let adnominal_before = self.adnominal_predicate_before(cursor);
        if self.lemma_rules_out_topic_no(cursor) {
            return false;
        }
        let next = &self.ctx.next;
        let Some(after) = next.after_soft_break() else {
            return false;
        };
        if !adnominal_before || next.quote.quote_after_comma() || next.sentence.wh_clause_before {
            return false;
        }
        after_break_admits_topic_no(after)
    }

    fn is_final_plain_no(&self, cursor: usize) -> bool {
        self.tokens.get(cursor).is_some_and(|token| {
            cursor + 1 == self.tokens.len()
                && token.surface.as_ref() == "の"
                && matches!(token.kana.as_ref(), "" | "ノ")
        })
    }

    fn adnominal_predicate_before(&self, cursor: usize) -> bool {
        if cursor == 0 {
            self.head_is_predicate_adnominal()
        } else {
            is_adnominal_predicate_or_aux(&self.tokens[cursor - 1])
        }
    }

    fn lemma_rules_out_topic_no(&self, cursor: usize) -> bool {
        self.content.last().is_some_and(|head| {
            head.is(pos::VERB)
                && semantic_class::has_sym(head.lemma.sym(), SemClass::PcTopicNoBeforePredicate)
        }) || last_token_before(self, cursor).is_some_and(|last| {
            semantic_class::has_sym(last.lemma.sym(), SemClass::TaiHoshiiYoiLemma)
        })
    }

    pub fn head_cform(&self) -> Option<CForm> {
        if let [te, iru, ..] = self.tokens
            && te.is_te_de()
            && iru.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
            && iru.form.is(JaForm::Imperative)
        {
            return Some(CForm::IMPERATIVE_GENERAL);
        }
        if let [te, aux, quote, ..] = self.tokens
            && te.is_te_de()
            && aux.is(pos::VERB_NON_INDEPENDENT)
            && aux.form.is(JaForm::Imperative)
            && crate::transfer::rewrite_table::CommonList::TeAuxImperativeVerbs.contains_exact(aux.lemma.text())
            && (quote.is_quote_particle())
        {
            return Some(CForm::IMPERATIVE_GENERAL);
        }
        self.content.last().map(|token| token.form)
    }

    pub fn head_is_verb(&self) -> bool {
        self.content.last().is_some_and(|token| token.is(pos::VERB))
    }

    pub fn head_is_sugoi_adverbial(&self) -> bool {
        self.head_single_token.is_some_and(|token| {
            token.is_lemma(pos::ADJECTIVE, "凄い") && token.form.is_plain(JaForm::Adnominal)
        })
    }

    pub fn progressive_past(&self, aspect_host: &[Token], stem: &Stem) -> bool {
        let before = &self.ctx.before;
        is_progressive_past_content(aspect_host)
            || (stem.is_past_state_collocation() && !before.habitual() && !before.iterative_or_gradual())
    }

    pub fn te_state_change_head(&self) -> bool {
        !self.has_honorific_prefix
            && self.content.last().is_some_and(|token| {
                (token.is(pos::VERB)
                    && semantic_class::has_any(
                        token.lemma.as_ref(),
                        &[SemClass::TeStateChange, SemClass::TeCauseVerb, SemClass::TeLocationChangeVerb],
                    ))
                    || (token.is(pos::ADJECTIVE) && self.next_is_cause_result_verb())
            })
    }

    fn next_is_cause_result_verb(&self) -> bool {
        let next = &self.ctx.next;
        let Some(head) = next.content_last_token else {
            return false;
        };
        let potential_without_negation = head.is_godan_potential_verb() && !next.follow.function_has_negation();
        let state_verb = semantic_class::has_any(
            head.lemma.as_ref(),
            &crate::teiru_aspect::RESULT_STATE_CLASSES,
        );
        let progressive = next
            .function_first_token
            .is_some_and(|token| token.is_te_de() || token.is_lemma(pos::AUX_VERB, "てる"));
        let adjectival_suffix = next.function_first_token.is_some_and(|token| token.is(pos::SUFFIX_ADJECTIVAL));
        next.content_first_token.is_some_and(|first| first.is(pos::VERB))
            && head.is(pos::VERB)
            && !adjectival_suffix
            && !next.head_is_nominal
            && next.next_next_kind != Some(BunsetsuKind::Nominal)
            && !progressive
            && !potential_without_negation
            && !state_verb
    }

    pub fn progressive_drop(&self, ends_adnominal: bool) -> bool {
        let Some(last) = self.content.last() else {
            return false;
        };
        match last.lemma.as_ref() {
            "愛する" => true,
            "知る" => {
                ends_adnominal
                    && self.ctx.next.head_is_nominal
                    && !self.adnominal_head_first().is_some_and(|head| head.lemma.as_ref() == "訳")
            }
            word if semantic_class::has(word, SemClass::ThinkVerbLemma) => self
                .prev_last()
                .is_some_and(|previous| {
                    previous.is(pos::PARTICLE)
                        && semantic_class::has_sym(previous.surface.sym(), SemClass::ToTteSurface)
                }),
            _ => false,
        }
    }
}

pub const RULE_PROGRESSIVE: &str = "chain.progressive";
pub const RULE_NEGATIVE: &str = "chain.negative";
pub const RULE_LEXICAL_NEGATION: &str = "chain.lexical_negation";

pub const RULE_DESIDERATIVE: &str = "chain.desiderative";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChainTag {
    Other,
    Progressive,
    Desiderative,
    Negative,
    LexicalNegation,
    EasyHard,
    Ppoi,
    KimaruCertain,
    ObligationCasual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CompletedAspect {
    Absent,
    SourceAspect,
    KoreanNegation,
}

#[derive(Clone, Copy, Debug)]
pub struct TenseSlot {
    source: Tense,
    completed: CompletedAspect,
}

impl TenseSlot {
    pub fn new(tense: Tense) -> Self {
        Self { source: tense, completed: CompletedAspect::Absent }
    }

    pub fn of_closed(tense: Tense, past_korean_only: bool, negation_born: bool) -> Self {
        let completed_only = past_korean_only && tense == Tense::Past;
        if !completed_only {
            return Self::new(tense);
        }
        let completed = if negation_born { CompletedAspect::KoreanNegation } else { CompletedAspect::SourceAspect };
        Self { source: Tense::NonPast, completed }
    }

    pub fn source(self) -> Tense {
        self.source
    }

    pub fn reading(self) -> Tense {
        match self.completed {
            CompletedAspect::SourceAspect => Tense::Past,
            CompletedAspect::KoreanNegation | CompletedAspect::Absent => self.source,
        }
    }

    pub fn effective(self) -> Tense {
        match self.completed {
            CompletedAspect::SourceAspect | CompletedAspect::KoreanNegation => Tense::Past,
            CompletedAspect::Absent => self.source,
        }
    }

    pub fn completed_pending(self) -> bool {
        self.completed != CompletedAspect::Absent
    }

    pub fn completed_by_source_aspect(self) -> bool {
        self.completed == CompletedAspect::SourceAspect
    }

    pub fn set_source(&mut self, tense: Tense) {
        *self = Self::new(tense);
    }

    pub fn begin_completed(&mut self) {
        self.completed = CompletedAspect::SourceAspect;
    }

    pub fn begin_negation_completed(&mut self) {
        self.completed = CompletedAspect::KoreanNegation;
    }

    pub fn end_completed(&mut self) {
        self.completed = CompletedAspect::Absent;
    }
}

#[derive(Clone)]
pub struct ChainState {
    pub cursor: usize,
    pub stem: Stem,
    pub polarity: Polarity,
    pub tense: TenseSlot,
    pub polite: bool,
    pub rule_id: &'static str,
    pub last: ChainTag,
    pub allow_bare_copula: bool,
    pub allow_hearsay_copula: bool,
    pub head_is_potential_like: bool,
    pub argument_shift: ArgumentShift,
    pub negated_teiru: Option<NegatedTeiru>,
    pub past_folded_into_adnominal: bool,
    pub source_benefactive: bool,
    pub you_ni_quote: Option<YouNiQuote>,
    pub head: JaHead,
    pub head_form: JaForm,
}

pub fn last_token_before<'a>(input: &ChainInput<'a>, cursor: usize) -> Option<&'a Token> {
    cursor
        .checked_sub(1)
        .map_or_else(|| input.content.last(), |before| input.tokens.get(before))
}

pub fn clause_host<'a>(input: &ChainInput<'a>, cursor: usize) -> Option<&'a Token> {
    let last = last_token_before(input, cursor)?;
    if last.is_masu() && cursor > 0 { last_token_before(input, cursor - 1) } else { Some(last) }
}

fn is_adnominal_predicate_or_aux(token: &Token) -> bool {
    (token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::AUX_VERB)
        || token.is(pos::SUFFIX_VERBAL))
        && !(token.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(token, SemClass::PoliteCopulaLemma))
        && (token.form.is(JaForm::Terminal) || token.form.is(JaForm::Adnominal))
}

fn after_break_admits_topic_no(after: crate::transfer::grammar::AfterSoftBreak<'_>) -> bool {
    if after.last_token().is_some_and(|last| {
        last.is(pos::PARTICLE)
            && semantic_class::has_sym(last.surface.sym(), SemClass::NoNKaKanaKaiSurface)
    }) {
        return false;
    }
    let first = after.content_first_token();
    if !after.has_comma() && after.fresh_utterance() {
        return false;
    }
    match after.kind() {
        BunsetsuKind::Predicate => {
            first.is_some_and(|first| !first.is(pos::AUX_VERB) && !first.is(pos::PARTICLE))
        }
        BunsetsuKind::Nominal => match after.function_first_token() {
            Some(function) => function.is(pos::AUX_VERB),
            None => first.is_some_and(|first| {
                first.is(pos::ADJECTIVAL_NOUN)
                    || first.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
                    || states_without_copula(first)
            }),
        },
        BunsetsuKind::Adverbial => first.is_some_and(states_without_copula),
        _ => false,
    }
}

fn states_without_copula(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::PcTopicNoBeforePredicate2)
}

pub fn head_before(input: &ChainInput<'_>, cursor: usize) -> JaHead {
    last_token_before(input, cursor).map_or(JaHead::Uninflected, JaHead::of)
}

pub fn head_form_before(input: &ChainInput<'_>, cursor: usize) -> JaForm {
    last_token_before(input, cursor).map_or(JaForm::None, |token| token.form.function)
}

impl ChainState {
    pub fn advance(&mut self, input: &ChainInput<'_>, consumed: usize) {
        self.cursor += consumed;
        self.head = head_before(input, self.cursor);
        self.head_form = head_form_before(input, self.cursor);
    }

    pub fn nucleus_form(&self, input: &ChainInput<'_>) -> JaForm {
        if self.you_ni_quote == Some(YouNiQuote::Directive) {
            JaForm::Imperative
        } else if self.cursor == 0 {
            input.head_cform().map_or(JaForm::None, |form| form.function)
        } else {
            self.head_form
        }
    }

    pub fn quote_adnominal(&self, mood: QuoteMood) -> FrameEnding {
        match self.you_ni_quote {
            Some(carried) => carried.adnominal_ending(mood),
            None => ir::quote_adnominal(mood),
        }
    }

    pub fn nucleus_quote_mood(
        &self,
        input: &ChainInput<'_>,
        asks: bool,
    ) -> Option<QuoteMood> {
        match self.nucleus_form(input) {
            JaForm::Imperative => Some(QuoteMood::Imperative),
            JaForm::Volitional if asks && (self.cursor > 0 || input.ctx.next.sentence.wh_clause_before) => {
                None
            }
            JaForm::Volitional => Some(QuoteMood::Propositive),
            _ => None,
        }
    }

    pub fn imperative_quote_mood(&self, input: &ChainInput<'_>) -> QuoteMood {
        match self.nucleus_quote_mood(input, false) {
            Some(QuoteMood::Imperative) => QuoteMood::Imperative,
            _ => QuoteMood::Declarative,
        }
    }

    pub fn replace_stem(&mut self, stem: Stem) {
        if stem.wraps(&self.stem) {
            self.tense.end_completed();
        }
        self.stem = stem;
    }

    pub fn release_completion_into(&self, inflection: Inflection, stem: &Stem) -> Inflection {
        if self.tense.completed_pending() && stem.wraps(&self.stem) {
            inflection.without_completion()
        } else {
            inflection
        }
    }

    pub fn set_rule(&mut self, rule_id: &'static str, tag: ChainTag) {
        self.rule_id = rule_id;
        self.last = tag;
    }

    pub fn set_other(&mut self, rule_id: &'static str) {
        self.set_rule(rule_id, ChainTag::Other);
    }

    pub fn inflection(&self, ending: FrameEnding, rule_id: &'static str) -> Inflection {
        Inflection {
            polarity: self.polarity,
            tense: self.tense.effective(),
            polite: self.polite,
            ending,
            rule_id,
            role: InflectionRole::Plain,
            past_korean_only: self.tense.completed_pending(),
            past_folded_into_adnominal: self.past_folded_into_adnominal,
            completion_left_unread: false,
            negated_teiru: self.negated_teiru,
        }
    }

    pub fn source_inflection(&self, ending: FrameEnding, rule_id: &'static str) -> Inflection {
        self.inflection(ending, rule_id)
            .with_tense(self.tense.source())
            .with_completion_left_unread(self.tense.completed_by_source_aspect())
    }

    pub fn with_current_tense(&self, inflection: Inflection) -> Inflection {
        let slot = match inflection.polarity {
            Polarity::Negative => self.tense_after_negation(),
            Polarity::Affirmative => self.tense,
        };
        inflection.with_surface_tense(slot.effective(), slot.completed_pending())
    }

    fn negation_completes(&self) -> bool {
        self.tense.source() == Tense::NonPast
            && !self.tense.completed_pending()
            && self.negated_teiru.is_some_and(|negated| negated.completion_due())
    }

    fn tense_after_negation(&self) -> TenseSlot {
        let mut slot = self.tense;
        if self.negation_completes() {
            slot.begin_negation_completed();
        }
        slot
    }

    pub fn set_polarity(&mut self, polarity: Polarity) {
        if polarity == Polarity::Negative && self.negation_completes() {
            self.tense.begin_negation_completed();
            self.negated_teiru = self.negated_teiru.map(NegatedTeiru::carry);
        }
        self.polarity = polarity;
    }

    pub fn settle_consumed_negation(&mut self, negation_was_live: bool) {
        let consumed = negation_was_live
            && self.polarity == Polarity::Affirmative
            && self.stem.outer_negate_kind().is_none();
        if consumed && self.negated_teiru.is_some_and(|negated| negated.completion_begun()) {
            self.tense.end_completed();
        }
    }

    pub fn inflection_past_if(&self, inflection: Inflection, past: bool) -> Inflection {
        let tense = if past { Tense::Past } else { self.tense.effective() };
        inflection.with_surface_tense(tense, self.tense.completed_pending() || tense != self.tense.effective())
    }

    pub fn benefactive_lexical_only(&self) -> bool {
        self.stem.outer_is_lexical_benefactive() && !self.source_benefactive
    }

    pub fn lacks_source_aux(&self) -> bool {
        self.stem.aux().is_none() || self.benefactive_lexical_only()
    }

    pub fn outer_benefactive_from_source(&self) -> bool {
        self.stem.outer_is_benefactive() && !self.benefactive_lexical_only()
    }

    pub fn baked_stem(&self) -> Stem {
        if self.polarity == Polarity::Affirmative {
            return self.stem.clone();
        }
        let perfect_negation = self.tense.completed_pending()
            && self.negated_teiru.is_some_and(|negated| negated.is_perfect());
        let cannot = perfect_negation.then(|| super::mood::perfect_cannot_stem(&self.stem)).flatten();
        cannot.unwrap_or_else(|| negate_stem_layered(&self.stem))
    }

    pub fn tensed(&self, stem: &Stem) -> Stem {
        match (self.tense.effective(), self.tense.completed_pending()) {
            (Tense::Past, true) => stem.past_korean_only(),
            (Tense::Past, false) => stem.past(),
            (Tense::NonPast, _) => stem.clone(),
        }
    }

    pub fn baked_tensed_stem(&self) -> Stem {
        self.tensed(&self.baked_stem())
    }
}

pub fn adnominal_dake_choice(
    input: &ChainInput<'_>,
    dake_rule_id: &'static str,
    plain_rule_id: &'static str,
) -> (FrameEnding, &'static str) {
    let (ending, rule_id) = if input
        .adnominal_head_first()
        .is_some_and(|t| t.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") || t.is_lemma(pos::ADVERBIAL_PARTICLE, "のみ"))
    {
        (FrameEnding::ADNOMINAL_DAKE, dake_rule_id)
    } else if input.adnominal_head_first().is_some_and(|t| t.is_lemma(pos::NOUN, "筈")) {
        (FrameEnding::ADNOMINAL_DAKE, "chain.hazu_adnominal")
    } else if input.adnominal_head_first().is_some_and(is_presumptive_head_noun) {
        (FrameEnding::ADNOMINAL_DAKE, dake_rule_id)
    } else if is_wake_nai_prospective(input, input.adnominal_head_first())
        && input.next_function_first().is_some_and(|t| {
            t.is(pos::CASE_PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::GaNiCaseSurface)
        })
    {
        (FrameEnding::ADNOMINAL_PROSPECTIVE, "chain.wake_nai_adnominal_prospective")
    } else {
        (FrameEnding::ADNOMINAL, plain_rule_id)
    };
    (ending, rule_id)
}

pub struct ChainTrace<'t>(pub Option<&'t mut Vec<String>>);

impl ChainTrace<'_> {
    pub fn note(&mut self, tokens: &[Token], start: usize, end: usize, op: &'static str) {
        if let Some(trace) = self.0.as_deref_mut() {
            trace.push(match tokens.get(start..end) {
                Some(span) => format!("{}→{op}", joined_surface(span)),
                None => format!("(span {start}..{end} out of range)→{op}"),
            });
        }
    }

    pub fn note_head(
        &mut self,
        tokens: &[Token],
        range: std::ops::Range<usize>,
        op: &'static str,
        head: JaHead,
        form: JaForm,
    ) {
        if let Some(trace) = self.0.as_deref_mut() {
            let surface = joined_surface(&tokens[range]);
            trace.push(format!("{surface}@{}/{}→{op}", <&str>::from(head), <&str>::from(form)));
        }
    }
}

pub fn summarize_step(before: &ChainState, after: &ChainState, step: &Step) -> String {
    let features = |polarity: Polarity, tense: Tense| {
        let mut text = String::new();
        if polarity == Polarity::Negative {
            text.push_str("/부정");
        }
        if tense == Tense::Past {
            text.push_str("/과거");
        }
        text
    };
    match step {
        Step::Done(stem, inflection) => format!(
            "end → {}{}[{}]",
            stem.text,
            features(inflection.polarity, inflection.tense),
            inflection.rule_id
        ),
        _ => format!(
            "+{} → {}{}[{}]",
            after.cursor.saturating_sub(before.cursor),
            after.stem.text,
            features(after.polarity, after.tense.effective()),
            after.rule_id
        ),
    }
}

pub fn note_competition(
    trace: &mut ChainTrace<'_>,
    input: &ChainInput<'_>,
    before: &ChainState,
    position: usize,
    name: &str,
    chosen: String,
) {
    let mut alternatives = Vec::new();
    let facts = first_token::facts(before, input);
    for &(alt_name, rule) in &baked_rules_data().chain_matchers[position + 1..] {
        let proposal = Matcher::Rule(rule).propose(before, input, facts.as_ref());
        if matches!(proposal, Proposal::NoMatch | Proposal::Fail(_)) {
            continue;
        }
        let mut alt = before.clone();
        let step = apply(&mut alt, input, &mut ChainTrace(None), proposal);
        if matches!(step, Step::Continue | Step::Done(..)) {
            alternatives.push(format!("{alt_name}: {}", summarize_step(before, &alt, &step)));
        }
    }
    if alternatives.is_empty() {
        return;
    }
    let surface = input
        .tokens
        .get(before.cursor)
        .map_or("", |token| token.surface.as_ref());
    if let Some(lines) = trace.0.as_deref_mut() {
        lines.push(format!(
            "{}{}:{surface} {name}: {chosen} | {}",
            crate::transfer::COMPETE_LINE_PREFIX,
            before.cursor,
            alternatives.join(" | ")
        ));
    }
}
