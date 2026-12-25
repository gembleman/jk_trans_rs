use crate::case_frame;
use crate::semantic_class::{self, SemClass};
use crate::data_table::DataTable;
use crate::fast_hash::HashMap;
use crate::ja_form::JaForm;
use crate::feature_dump::{
    FeatureSink, KeySet, collect_ids, offset_column, original_char_spans, push_report_row,
};
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::rewrite::Rewrite;
use crate::table_schema::{QUOTED_CLAUSE_VERB, TO_ROLE_WEIGHTS};
use crate::teiru_aspect::lexical_key;
use crate::token::{ToRole, Token, pos};
use crate::transfer::grammar::predicate_chain::PredicateChainMatch;
use crate::transfer::ir::{self, FrameEnding, QuoteMood, Rel};
use crate::transfer::normalize::NormalizedToken;
use crate::transfer::bunsetsu::{Bunsetsu, is_quote_verb};
use crate::transfer::inflection::{Inflection, Tense};

const PARTICLE_SURFACE: &str = "と";
const ALSO_SURFACE: &str = "も";
const LINKING_PARTICLES: [&str; 2] = ["て", "で"];
const MODEL_NAME: &str = "to_role";
const REPORT_TAG: &str = "#torole";
pub const TRACE_PREFIX: &str = "#torule\t";
const WINDOW_BEFORE: usize = 16;
const WINDOW_AFTER: usize = 64;
const NEAR_WORDS: usize = 3;
const DISTANCE_CAP: usize = 5;
const NO_WORD: &str = "$";
const SETTLED_FEATURE: &str = "settled";
const BEFORE_SAY_FEATURE: &str = "before_say";
const SAY_THINK_CLASS: SemClass = SemClass::QuoteVerbAcrossSubject;
const CLASSICAL_NEGATION: &str = "ず";
const GOOD_LEMMA: &str = "良い";
const UNSAID_QUOTE_MARGIN: f64 = 0.5;
const EVENT_QUOTE_MARGIN: f64 = 3.0;
const UNFRAMED_STATE_MARGIN: f64 = 0.9;
const EXISTENCE_LEMMAS: [&str; 2] = ["有る", "居る"];
const REPORT_CLASSES: [SemClass; 4] = [
    SemClass::QuoteVerbCore,
    SemClass::QuoteSuru,
    SemClass::QuoteReportAcross,
    SemClass::QuoteHostJudgment,
];
const RELATIVE_SUBJECT: &str = "の";
const POINTS_AHEAD: &str = "こう";
const QUOTE_PARTICLES: [&str; 2] = ["と", "って"];
const EVENT_AUXILIARIES: [&str; 3] = ["れる", "られる", "てる"];
const DO_LEMMA: &str = "為る";
const CAN_DO_LEMMA: &str = "出来る";
const TOPIC_PARTICLE: &str = "は";
const KNOW_LEMMA: &str = "知る";
const MAY_BE_LEMMA: &str = "知れる";
const QUOTED_CLAUSE_VERB_COLUMN: usize = 0;
const QUOTED_LINES_COLUMN: usize = 1;
const CONDITIONAL_LINES_COLUMN: usize = 2;
const MANNER_ADVERBS: [&str; 2] = ["そう", "こう"];
const HUMBLE_SAY_LEMMA: &str = "申す";
const OBJECT_PARTICLE: &str = "を";
const POLITE_LEMMA: &str = "ます";
const THINK_LEMMAS: [&str; 2] = ["思う", "考える"];
const PREPARE_LEMMAS: [&str; 2] = ["とく", "置く"];
const CASUAL_QUOTE_SURFACE: &str = "って";
const DASH: char = '―';
const BECOME_LEMMA: &str = "成る";
const MORE_THAN_THOUGHT: &str = "以上";
const PLAIN_PAST: &str = "た";

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&TO_ROLE_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, MODEL_NAME)
}

pub static MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_model);

type QuoteLogOdds = HashMap<&'static str, f64>;

fn load_quoted_clause_verbs() -> Result<QuoteLogOdds, String> {
    QUOTED_CLAUSE_VERB
        .read_rows(QUOTED_CLAUSE_VERB.text())?
        .map(|row| {
            let row = row?;
            let lines = |column| {
                row.cell(column).parse::<u32>().map_err(|_| row.cell_error(column, "line count is not an integer"))
            };
            let quoted = f64::from(lines(QUOTED_LINES_COLUMN)? + 1);
            let conditional = f64::from(lines(CONDITIONAL_LINES_COLUMN)? + 1);
            Ok((row.cell(QUOTED_CLAUSE_VERB_COLUMN), (quoted / conditional).ln()))
        })
        .collect()
}

pub static QUOTED_CLAUSE_VERBS: DataTable<QuoteLogOdds> = DataTable::new(load_quoted_clause_verbs);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToReading {
    Quote,
    Condition,
}

impl ToReading {
    fn name(self) -> &'static str {
        match self {
            ToReading::Quote => "Quote",
            ToReading::Condition => "Condition",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "Quote" => Some(ToReading::Quote),
            "Condition" => Some(ToReading::Condition),
            _ => None,
        }
    }
}

fn is_to_site(tokens: &[NormalizedToken], index: usize) -> bool {
    let token = &tokens[index].token;
    if token.surface.as_ref() != PARTICLE_SURFACE
        || !(token.is(pos::CASE_PARTICLE) || token.is(pos::CONJUNCTIVE_PARTICLE))
    {
        return false;
    }
    let previous = &tokens[index - 1].token;
    let follows_predicate = previous.is(pos::VERB)
        || previous.is(pos::ADJECTIVE)
        || previous.is(pos::AUX_VERB) && !previous.is_ta_aux();
    follows_predicate
        && !tokens
            .get(index + 1)
            .is_some_and(|next| next.token.surface.as_ref() == ALSO_SURFACE)
}

pub(crate) fn sites(tokens: &[NormalizedToken]) -> Vec<usize> {
    (1..tokens.len()).filter(|&index| is_to_site(tokens, index)).collect()
}

fn is_predicate(token: &Token) -> bool {
    token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::ADJECTIVAL_NOUN)
}

fn says_or_thinks(token: &Token) -> bool {
    is_quote_verb(token) || semantic_class::has_exact_lemma(token, SAY_THINK_CLASS)
}

fn is_content(token: &Token) -> bool {
    is_predicate(token) || token.is(pos::NOUN) || token.is(pos::ADVERB) || token.is(pos::PRONOUN)
}

fn is_auxiliary_at(view: &[&Token], at: usize) -> bool {
    let token = view[at];
    token.is(pos::AUX_VERB)
        || token.is(pos::VERB_NON_INDEPENDENT)
            && at.checked_sub(1).is_some_and(|before| {
                let link = view[before];
                link.is(pos::CONJUNCTIVE_PARTICLE)
                    && LINKING_PARTICLES.contains(&link.surface.as_ref())
            })
}

fn steps_over(view: &[&Token], at: usize) -> bool {
    is_auxiliary_at(view, at) || view[at].is(pos::CONJUNCTIVE_PARTICLE)
}

#[derive(Clone, Copy)]
struct Clause<'a, 'v> {
    view: &'v [&'a Token],
    index: usize,
    host: usize,
    end: usize,
}

impl<'a, 'v> Clause<'a, 'v> {
    fn of(view: &'v [&'a Token], index: usize) -> Self {
        let mut host = index - 1;
        while host > 0 && steps_over(view, host) && index - host < WINDOW_BEFORE {
            host -= 1;
        }
        let window_end = view.len().min(index + 1 + WINDOW_AFTER);
        let end = view[index + 1..window_end]
            .iter()
            .position(|token| token.is(pos::PERIOD))
            .map_or(window_end, |at| index + 1 + at);
        Self { view, index, host, end }
    }

    fn word(&self, at: usize) -> &'a str {
        self.view.get(at).map_or(NO_WORD, |token| lexical_key(token))
    }

    fn host_word(&self) -> &'a str {
        self.word(self.host)
    }

    fn first_predicate(&self) -> Option<usize> {
        (self.index + 1..self.end).find(|&at| is_predicate(self.view[at]))
    }

    fn predicate_word(&self) -> &'a str {
        self.first_predicate().map_or(NO_WORD, |at| self.word(at))
    }

    fn form(&self) -> &'static str {
        self.view[self.index - 1].form.function.into()
    }

    fn before_say_verb(&self) -> bool {
        self.view.get(self.index + 1).is_some_and(|next| says_or_thinks(next))
    }

    fn past_modifiers(&self) -> usize {
        let mut at = self.index + 1;
        while let Some(token) = self.view.get(at) {
            let topic = self
                .view
                .get(at + 1)
                .is_some_and(|next| next.is_surface(pos::BINDING_PARTICLE, TOPIC_PARTICLE));
            if token.is_surface(pos::BINDING_PARTICLE, TOPIC_PARTICLE) {
                at += 1;
            } else if token.is(pos::PRONOUN) && topic {
                at += 2;
            } else if token.is(pos::ADVERB)
                || token.is(pos::ADJECTIVE) && token.form.function == JaForm::Continuative
            {
                at += 1;
            } else {
                break;
            }
        }
        at
    }

    fn may_be(&self) -> bool {
        self.view[self.index.saturating_sub(4)..self.index].windows(2).any(|pair| {
            pair[0].surface.as_ref() == ALSO_SURFACE && pair[1].lemma_untagged() == MAY_BE_LEMMA
        })
    }

    fn quote_log_odds_of_next_verb(&self) -> Option<f64> {
        let at = self.past_modifiers();
        let across_modifiers = at > self.index + 1
            && !self.view[self.index + 1].is_surface(pos::BINDING_PARTICLE, TOPIC_PARTICLE);
        let next = self.view.get(at)?;
        let after = self.view.get(at + 1);
        let does = after.is_some_and(|verb| [DO_LEMMA, CAN_DO_LEMMA].contains(&verb.lemma_untagged()));
        let takes_a_clause = next.is(pos::VERB) || next.is(pos::NOUN) && does;
        let unknowingly = lexical_key(next) == KNOW_LEMMA && after.is_some_and(|negation| negation.is_nai());
        if !takes_a_clause || unknowingly {
            return None;
        }
        let odds = QUOTED_CLAUSE_VERBS.get().get(lexical_key(next)).copied();
        let previous = self.view[self.index - 1];
        let follows_bare_action = (previous.is(pos::VERB) || previous.is(pos::VERB_NON_INDEPENDENT))
            && !is_auxiliary_at(self.view, self.index - 1)
            && !self.view[self.index + 1].is(pos::PRONOUN);
        odds.filter(|&odds| !across_modifiers || odds > 0.0 && !follows_bare_action)
    }

    fn case_particle_before_predicate(&self) -> bool {
        self.view[self.index].is(pos::CASE_PARTICLE)
            && self.view.get(self.index + 1).is_some_and(|next| {
                next.is(pos::VERB) || next.is(pos::NOUN_COMMON_SURU_CAPABLE)
            })
    }

    fn cites_to_say_verb(&self) -> bool {
        self.view[self.index].is(pos::CASE_PARTICLE)
            && self.first_predicate().is_some_and(|at| says_or_thinks(self.view[at]))
    }

    fn negated_after(&self) -> bool {
        self.view[self.index + 1..self.end]
            .iter()
            .any(|token| token.is_nai() || token.is_lemma(pos::AUX_VERB, CLASSICAL_NEGATION))
    }

    fn only_conditions(&self) -> bool {
        let previous = self.view[self.index - 1];
        self.speaks_or_thinks_first()
            || self.sums_up_what_was_said()
            || self.must_be_done_beforehand()
            || self.is_quoted_itself()
            || self.describes_what_brings_a_change()
            || previous.is_nai() && !self.may_be() && self.negated_after()
            || self.view.get(self.index + 1).is_some_and(|next| next.is_lemma(pos::ADJECTIVE, GOOD_LEMMA))
    }

    fn speaks_or_thinks_first(&self) -> bool {
        let previous = self.view[self.index - 1];
        let politely = previous.is_lemma(pos::AUX_VERB, POLITE_LEMMA);
        let last = if politely { self.view[self.index.saturating_sub(2)] } else { previous };
        semantic_class::has_exact_lemma(last, SemClass::QuoteVerbSay)
            || last.lemma_untagged() == HUMBLE_SAY_LEMMA
            || !politely && last.is(pos::VERB) && THINK_LEMMAS.contains(&last.lemma_untagged()) && !self.before_say_verb()
    }

    fn sums_up_what_was_said(&self) -> bool {
        self.index >= 2
            && self.view[self.index - 1].lemma_untagged() == DO_LEMMA
            && MANNER_ADVERBS.contains(&self.view[self.index - 2].surface.as_ref())
            && !self.before_say_verb()
    }

    fn must_be_done_beforehand(&self) -> bool {
        self.index >= 2
            && self.view[self.index - 1].is_nai()
            && PREPARE_LEMMAS.contains(&self.view[self.index - 2].lemma_untagged())
            && !self.before_say_verb()
    }

    fn is_quoted_itself(&self) -> bool {
        self.view[self.index + 1..self.end]
            .iter()
            .find(|token| !token.is(pos::COMMA))
            .is_some_and(|next| next.surface.as_ref() == CASUAL_QUOTE_SURFACE)
    }

    fn follows_an_event_verb(&self) -> bool {
        let previous = self.view[self.index - 1];
        let event = previous.is(pos::VERB)
            || previous.is(pos::VERB_NON_INDEPENDENT)
            || previous.is(pos::AUX_VERB) && EVENT_AUXILIARIES.contains(&previous.lemma_untagged());
        event && previous.form.function == JaForm::Terminal
    }

    fn quote_margin(&self) -> f64 {
        let previous = self.view[self.index - 1];
        if matches!(previous.form.function, JaForm::Imperative | JaForm::Volitional) {
            return 0.0;
        }
        let taker = (self.index + 1..self.end).find(|&at| self.takes_the_quote(at));
        let continues = self.first_predicate().is_some();
        if !self.follows_an_event_verb() {
            let unsaid = taker.is_none() && (continues || self.breaks_off_with_a_dash());
            return if unsaid { UNSAID_QUOTE_MARGIN } else { 0.0 };
        }
        if continues {
            let framed = taker.is_some_and(|at| self.takes_only_the_quote(at));
            return match (framed, self.is_reported()) {
                (true, _) => 0.0,
                (false, true) => UNSAID_QUOTE_MARGIN,
                (false, false) => EVENT_QUOTE_MARGIN,
            };
        }
        if self.asks_back() {
            if self.acts_on_an_object() { UNSAID_QUOTE_MARGIN } else { 0.0 }
        } else if EXISTENCE_LEMMAS.contains(&previous.lemma_untagged()) {
            UNFRAMED_STATE_MARGIN
        } else {
            UNSAID_QUOTE_MARGIN
        }
    }

    fn asks_back(&self) -> bool {
        self.view.get(self.index + 1).is_some_and(|next| next.surface.contains(['？', '?']))
    }

    fn is_reported(&self) -> bool {
        (self.index + 1..self.end)
            .take_while(|&at| {
                let token = self.view[at];
                !(token.is(pos::PARTICLE) && QUOTE_PARTICLES.contains(&token.surface.as_ref()))
            })
            .any(|at| {
                let reports = REPORT_CLASSES
                    .iter()
                    .any(|class| semantic_class::has_exact_lemma(self.view[at], *class));
                reports && !self.has_its_own_object(at)
            })
    }

    fn has_its_own_object(&self, at: usize) -> bool {
        self.view[at - 1].is_surface(pos::CASE_PARTICLE, OBJECT_PARTICLE)
    }

    fn acts_on_an_object(&self) -> bool {
        self.host > 0 && self.view[self.host].is(pos::VERB) && self.has_its_own_object(self.host)
    }

    fn describes_what_brings_a_change(&self) -> bool {
        self.view[self.index - 1].is(pos::ADJECTIVE)
            && !self.is_reported()
            && !(self.index + 1..self.end).any(|at| self.takes_the_quote(at))
            && (self.index + 2..self.end).any(|at| {
                self.view[at].is_lemma(pos::VERB, BECOME_LEMMA)
                    || self.view[at].is_lemma(pos::VERB_NON_INDEPENDENT, BECOME_LEMMA)
            })
    }

    fn breaks_off_with_a_dash(&self) -> bool {
        self.view[self.index + 1..self.end]
            .iter()
            .take_while(|token| !is_content(token) && !token.is(pos::PARTICLE))
            .any(|token| token.surface.contains(DASH))
    }

    fn takes_the_quote(&self, at: usize) -> bool {
        let before = self.view[at - 1];
        let belongs_to_a_name = before.is_surface(pos::CASE_PARTICLE, RELATIVE_SUBJECT);
        let points_ahead = before.surface.as_ref() == POINTS_AHEAD;
        let has_its_own_quote = self.view[self.index + 1..at]
            .iter()
            .any(|token| token.is(pos::PARTICLE) && QUOTE_PARTICLES.contains(&token.surface.as_ref()));
        says_or_thinks(self.view[at])
            && !has_its_own_quote
            && !belongs_to_a_name
            && !points_ahead
            && !self.compares_with_a_thought(at)
    }

    fn takes_only_the_quote(&self, at: usize) -> bool {
        self.takes_the_quote(at) && !self.has_its_own_object(at)
    }

    fn compares_with_a_thought(&self, at: usize) -> bool {
        self.view[at + 1..self.end]
            .iter()
            .find(|token| {
                !token.is(pos::VERB_NON_INDEPENDENT)
                    && !token.is(pos::CONJUNCTIVE_PARTICLE)
                    && token.surface.as_ref() != PLAIN_PAST
            })
            .is_some_and(|token| token.surface.as_ref() == MORE_THAN_THOUGHT)
    }

    fn leads_to_an_event(&self) -> bool {
        self.follows_an_event_verb()
            && self.first_predicate().is_some_and(|at| {
                let next = self.view[at];
                let becomes = next.is_lemma(pos::VERB, BECOME_LEMMA)
                    || next.is_lemma(pos::VERB_NON_INDEPENDENT, BECOME_LEMMA);
                let other_speech = says_or_thinks(next) && !self.takes_the_quote(at);
                at > self.index + 1
                    && (other_speech
                        || becomes && !(at..self.end).any(|later| self.takes_only_the_quote(later)))
            })
    }

    fn only_quotes(&self) -> bool {
        let previous = self.view[self.index - 1];
        !self.leads_to_an_event() && self.has_quote_form(previous)
    }

    fn has_quote_form(&self, previous: &Token) -> bool {
        matches!(previous.form.function, JaForm::Imperative | JaForm::Volitional)
            || self.view.get(self.index + 1).is_some_and(|next| next.is(pos::COMMA))
            || self.before_say_verb()
            || self.case_particle_before_predicate()
            || self.cites_to_say_verb()
    }
}

fn settles(reading: ToReading, quote_form: bool, condition_form: bool) -> bool {
    match reading {
        ToReading::Quote => quote_form,
        ToReading::Condition => condition_form,
    }
}

fn insert_sentence_features(keys: &mut impl FeatureSink, clause: &Clause) {
    let Clause { view, index, host, end } = *clause;
    let verb = clause.host_word();
    let previous = view[index - 1];
    keys.insert("to_v", &[verb]);
    keys.insert("to_vp", &[view[host].pos.as_str()]);
    for token in &view[host + 1..index] {
        keys.insert("to_aux", &[lexical_key(token)]);
    }
    keys.insert("to_prev", &[previous.surface.as_ref()]);
    keys.insert("to_form", &[clause.form()]);
    keys.insert("to_p", &[view[index].pos.as_str()]);
    for distance in 1..=NEAR_WORDS {
        let at = index + distance;
        let step = distance.to_string();
        keys.insert("to_x", &[&step, clause.word(at)]);
        let class = view.get(at).map_or(NO_WORD, |token| token.pos.as_str());
        keys.insert("to_xp", &[&step, class]);
    }
    keys.insert("to_vx", &[verb, clause.word(index + 1)]);
    keys.insert("to_x12", &[clause.word(index + 1), clause.word(index + 2)]);
    let start = view[host.saturating_sub(WINDOW_BEFORE)..host]
        .iter()
        .rposition(|token| token.is(pos::SUPPLEMENTARY_SYMBOL))
        .map_or(host.saturating_sub(WINDOW_BEFORE), |at| host.saturating_sub(WINDOW_BEFORE) + at + 1);
    for token in &view[start..host] {
        if token.is(pos::PARTICLE) {
            keys.insert("to_bp", &[lexical_key(token)]);
            keys.insert("to_vbp", &[verb, lexical_key(token)]);
        } else if is_content(token) {
            keys.insert("to_bw", &[lexical_key(token)]);
        }
    }
    if host > start && view[host - 1].is(pos::PARTICLE) && host > 1 {
        let particle = lexical_key(view[host - 1]);
        keys.insert("to_lp", &[particle, verb]);
        keys.insert("to_np", &[particle, view[host - 2].pos.as_str()]);
        keys.insert("to_nv", &[lexical_key(view[host - 2]), verb]);
    }
    for token in &view[index + 1..end] {
        if token.is(pos::PARTICLE) || token.is(pos::AUX_VERB) {
            keys.insert("to_a", &[lexical_key(token)]);
        } else if is_content(token) {
            keys.insert("to_w", &[lexical_key(token)]);
        }
    }
    if let Some(first) = clause.first_predicate() {
        keys.insert("to_nvp", &[verb, clause.word(first)]);
        keys.insert("to_dist", &[&(first - index).min(DISTANCE_CAP).to_string()]);
        keys.insert("to_nform", &[view[first].form.function.into()]);
    }
    keys.insert("to_end", &[clause.word(end)]);
}

fn insert_reading_features(keys: &mut impl FeatureSink, clause: &Clause, reading: ToReading) {
    let name = reading.name();
    keys.insert("rule", &[name]);
    keys.insert("rule_v", &[name, clause.host_word()]);
    keys.insert("rule_x", &[name, clause.word(clause.index + 1)]);
    keys.insert("rule_next", &[name, clause.predicate_word()]);
    keys.insert("rule_form", &[name, clause.form()]);
}

fn insert_rule_features(keys: &mut impl FeatureSink, reading: ToReading, rule_id: &str) {
    keys.insert("rule_id", &[reading.name(), rule_id]);
}

pub(crate) fn score_sites(view: &[&Token], sites: &[usize]) -> Vec<(usize, ToRole)> {
    if sites.is_empty() {
        return Vec::new();
    }
    let model = MODEL.get();
    sites
        .iter()
        .map(|&index| {
            let clause = Clause::of(view, index);
            let partial = |reading| {
                let ids = collect_ids(model.feature_index(), |ids| {
                    insert_sentence_features(ids, &clause);
                    insert_reading_features(ids, &clause, reading);
                });
                model.score_ids(ids).logit
            };
            let (quote, condition) = if clause.leads_to_an_event() {
                (f64::NEG_INFINITY, f64::NEG_INFINITY)
            } else if clause.may_be() {
                (f64::INFINITY, f64::INFINITY)
            } else if let Some(odds) = clause.quote_log_odds_of_next_verb() {
                (partial(ToReading::Quote) + odds, partial(ToReading::Condition) + odds)
            } else {
                (partial(ToReading::Quote), partial(ToReading::Condition) - clause.quote_margin())
            };
            let role = ToRole {
                quote_bits: (quote as f32).to_bits(),
                condition_bits: (condition as f32).to_bits(),
                site: index as u32,
                quote_form: clause.only_quotes(),
                condition_form: clause.only_conditions(),
            };
            (index, role)
        })
        .collect()
}

pub(crate) fn mark_sites(tokens: &mut [NormalizedToken], roles: Vec<(usize, ToRole)>) {
    for (index, role) in roles {
        tokens[index].token.mark.to_role = Some(role);
    }
}

pub(crate) fn choose(role: ToRole, reading: ToReading, rule_id: &str) -> ToReading {
    let model = MODEL.get();
    let ids = collect_ids(model.feature_index(), |ids| {
        insert_rule_features(ids, reading, rule_id);
    });
    let rule_weight = model.score_ids(ids).logit - model.score_ids([]).logit;
    let partial = match reading {
        ToReading::Quote => role.quote_bits,
        ToReading::Condition => role.condition_bits,
    };
    if f64::from(f32::from_bits(partial)) + rule_weight > 0.0 {
        ToReading::Quote
    } else {
        ToReading::Condition
    }
}

fn reading_of(ending: FrameEnding) -> Option<ToReading> {
    if [Rel::Condition, Rel::Discovery, Rel::Background]
        .into_iter()
        .any(|relation| ending.frames == ir::relation(relation).frames)
    {
        return Some(ToReading::Condition);
    }
    [QuoteMood::Declarative, QuoteMood::Question, QuoteMood::Imperative, QuoteMood::Propositive]
        .into_iter()
        .any(|mood| ending.frames == ir::quotative(mood).frames)
        .then_some(ToReading::Quote)
}

pub(crate) fn settle(tokens: &[Token], bunsetsu: &Bunsetsu, matched: &mut PredicateChainMatch) {
    let Some(last) = bunsetsu.span.end.checked_sub(1) else { return };
    let Some(role) = tokens.get(last).and_then(|token| token.mark.to_role) else { return };
    let Some(reading) = reading_of(matched.inflection.ending) else { return };
    let rule_id = matched.inflection.rule_id;
    case_frame::log_to_role(role.site, || format!("{}\t{rule_id}", reading.name()));
    if settles(reading, role.quote_form, role.condition_form) {
        return;
    }
    match (reading, choose(role, reading, rule_id)) {
        (ToReading::Condition, ToReading::Quote) => {
            let inflection = matched.inflection.clone().reading_completion();
            matched.inflection =
                Inflection { ending: ir::quotative(QuoteMood::Declarative), ..inflection };
        }
        (ToReading::Quote, ToReading::Condition) => {
            let ends_sentence =
                tokens.get(bunsetsu.span.end).is_none_or(|next| next.is(pos::PERIOD));
            matched.inflection.ending = if ends_sentence {
                ir::relation_final(Rel::Condition)
            } else {
                ir::relation(Rel::Condition)
            };
            matched.inflection.tense = Tense::NonPast;
            matched.inflection.past_korean_only = false;
        }
        _ => {}
    }
}

pub fn report_lines(
    line_number: usize,
    line: &str,
    normalized: &[NormalizedToken],
    rewrites: &[Rewrite],
    trace: &[String],
) -> String {
    let found = sites(normalized);
    if found.is_empty() {
        return String::new();
    }
    let view: Vec<&Token> = normalized.iter().map(|item| &item.token).collect();
    let spans = original_char_spans(line, rewrites, normalized);
    let mut report = String::new();
    for index in found {
        let marker = format!("{TRACE_PREFIX}{index}\t");
        let Some((name, rule_id)) = trace
            .iter()
            .rev()
            .find_map(|row| row.strip_prefix(&marker))
            .and_then(|answer| answer.split_once('\t'))
        else {
            continue;
        };
        let Some(reading) = ToReading::from_name(name) else {
            continue;
        };
        let clause = Clause::of(&view, index);
        let mut keys = KeySet::default();
        insert_sentence_features(&mut keys, &clause);
        insert_reading_features(&mut keys, &clause, reading);
        insert_rule_features(&mut keys, reading, rule_id);
        if settles(reading, clause.only_quotes(), clause.only_conditions()) {
            keys.insert(SETTLED_FEATURE, &[reading.name()]);
        }
        if clause.before_say_verb() {
            keys.insert(BEFORE_SAY_FEATURE, &[reading.name()]);
        }
        let joined = keys.into_keys().join(" ");
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            index,
            [offset_column(spans[index].start), joined],
        );
    }
    report
}
