use super::*;
use super::facts::LazyFacts;
use crate::transfer::grammar::predicate_chain::modal::is_easy_hard_suffix;
use crate::transfer::site_stats;
use crate::symbols::SymbolId;
use crate::transfer::grammar::site::SymbolFacts;

pub(super) fn next_context<'a>(
    tokens: &'a [Token],
    origins: Origins<'a>,
    segments: &'a [Bunsetsu],
    next_index: usize,
    flags: &'a LineFlags,
) -> NextContext<'a> {
    let env = flags.env(tokens, origins, segments);
    let Some(next) = segments.get(next_index) else {
        let site = clause_site_at(&env, next_index);
        site_stats::record(&site, None);
        return NextContext { site, ..NextContext::default() };
    };
    let content_first_token = next_content_first_token(tokens, origins, next);
    let content_last_token =
        (!next.content.is_empty()).then(|| &tokens[next.content.end - 1]).or_else(|| event_stand_in(origins, next));
    let content_second_token =
        (next.content.end.saturating_sub(next.content.start) >= 2)
            .then(|| &tokens[next.content.start + 1]);
    let function_first_token =
        (!next.function.is_empty()).then(|| &tokens[next.function.start]);
    let function_tokens: &[Token] =
        if next.function.is_empty() { &[] } else { next.function(tokens) };
    let next_next = segments.get(next_index + 1);
    let bare_te_before_verb = next.function.end - next.function.start == 1
        && function_first_token.is_some_and(|token| token.is_te_de())
        && next_next.is_some_and(|segment| segment.kind == BunsetsuKind::Predicate)
        && next_content_first_token_of(tokens, origins, next_next)
            .is_some_and(|token| token.is(pos::VERB) && !token.is(pos::VERB_NON_INDEPENDENT));
    let site = clause_site_at(&env, next_index);
    site_stats::record(&site, Some(next.kind));
    NextContext {
        next_verb_cache: Default::default(),
        site,
        content_first_token,
        content_last_token,
        content_second_token,
        token_after_ni_verb: grammar::token_after_ni_verb(next.content(tokens)),
        function_first_token,
        function_tokens,
        bare_te_before_verb,
        object_idiom: false,
        dictionary: None,
        bracket_opens_head: false,
        next_next_kind: next_next.map(|segment| segment.kind),
        state_after_next_next: segments
            .get(next_index + 2)
            .is_some_and(|segment| states_a_quality(tokens, origins, segment)),
        next_next_content_first_token: next_next
            .and_then(|segment| next_content_first_token(tokens, origins, segment)),
        bracket_modifies_noun: is_closing_bracket_only_span(tokens, &next.span)
            && next_next.is_some_and(|noun| quoted_clause_modifies(tokens, next.span.start, noun)),
        sentence: grammar::SentenceCues {
            wh_before: false,
            wh_scope_before: false,
            degree_scope_before: false,
            wh_definite_before: false,
            wh_clause_before: false,
            wh_wonder_before: false,
            why_clause_before: false,
            concessive_cue: false,
            hypothetical_before: false,
            granted_before: false,
            event_cue_before: false,
            habitual_before: false,
            admiring_before: false,
            tte_reported: false,
            tte_insisted: false,
        },
        quote: grammar::QuoteFollow {
            facts: NextFacts::anchored(env, next_index),
            nominal_head: false,
            tte_quote_withheld: false,
            copula_quote_withheld: false,
        },
        follow: grammar::FollowCues {
            facts: NextFacts::anchored(env, next_index),
            force_not_that: false,
            orphan_no_follows: false,
        },
        lazy: LazyFacts::anchored(env, next_index, next_index),
    }
}

fn quoted_clause_modifies(tokens: &[Token], closer: usize, noun: &Bunsetsu) -> bool {
    let Some(opener) = grammar::nominal_chain::closing_bracket_opener(tokens, closer).filter(|&opener| opener < closer)
    else {
        return false;
    };
    let quoted = &tokens[opener + 1..closer];
    let Some(head) = noun.content(tokens).first() else { return false };
    head.surface.contains(char::is_alphanumeric)
        && !head.is_lemma(pos::NOUN, crate::sense_keys::NADO_DEUNG)
        && !is_whole_utterance(quoted)
        && !is_aside_naming(&tokens[opener], quoted)
        && !is_stage_direction_before(&tokens[..opener], &tokens[opener], head)
        && !is_title_of(&tokens[..opener], &tokens[opener], head)
}

pub(super) fn is_whole_utterance(quoted: &[Token]) -> bool {
    quoted.last().is_some_and(|last| last.is_masu() || last.is_desu_aux())
        || quoted.iter().any(|token| {
            token.is(pos::FINAL_PARTICLE)
                || token.is_sentence_end_mark()
                || matches!(token.surface.as_ref(), "、" | ",")
        })
}

fn is_aside_naming(opener: &Token, quoted: &[Token]) -> bool {
    opener.surface.as_ref() == "(" && quoted.last().is_some_and(|last| last.is_lemma(pos::VERB, "言う"))
}

fn is_stage_direction_before(before: &[Token], opener: &Token, head: &Token) -> bool {
    opener.surface.as_ref() == "("
        && before.last().is_none_or(Token::is_sentence_end_mark)
        && names_someone_or_place(head)
}

fn names_someone_or_place(head: &Token) -> bool {
    head.is(pos::NOUN_PROPER) || head.is(pos::PRONOUN)
}

fn is_title_of(before: &[Token], opener: &Token, head: &Token) -> bool {
    if opener.surface.as_ref() == "(" {
        return false;
    }
    let names_work = before.last().is_some_and(|word| {
        word.is(pos::NOUN) && !grammar::predicate_chain::is_time_head_noun(word)
    });
    let opens_line_before_name = before.is_empty() && names_someone_or_place(head);
    names_work
        || opens_line_before_name
        || opener.surface.as_ref() == "『"
        || semantic_class::has_sym(head.lemma.sym(), SemClass::TitledHeadNoun)
}

fn next_content_first_token_of<'a>(
    tokens: &'a [Token],
    origins: Origins<'a>,
    segment: Option<&Bunsetsu>,
) -> Option<&'a Token> {
    segment.and_then(|segment| next_content_first_token(tokens, origins, segment))
}

fn next_content_first_token<'a>(
    tokens: &'a [Token],
    origins: Origins<'a>,
    segment: &Bunsetsu,
) -> Option<&'a Token> {
    (!segment.content.is_empty()).then(|| &tokens[segment.content.start]).or_else(|| event_stand_in(origins, segment))
}

pub fn clause_site_at(env: &FactEnv, next_index: usize) -> grammar::ClauseSite {
    let mut site = env.segments.get(next_index).map_or_else(grammar::ClauseSite::default, |next| {
        grammar::ClauseSite::from_facts(Some(next.content_kind), symbol_facts(env, next_index))
    });
    if follows_open_stage_direction(env, next_index) {
        site.as_comma();
    }
    site
}

fn follows_open_stage_direction(env: &FactEnv, next_index: usize) -> bool {
    let Some(previous) = next_index.checked_sub(1).and_then(|index| env.segments.get(index)) else {
        return false;
    };
    let end = previous.content.end.max(previous.function.end);
    let Some((spoken, rest)) = env.tokens.split_at_checked(end) else {
        return false;
    };
    spoken.last().is_some_and(punct::is_open_predicate_ending)
        && punct::ends_stage_direction(
            spoken.iter(),
            rest.iter(),
            punct::STAGE_DIRECTION_PAUSE_MARKS,
        )
}

fn symbol_facts(env: &FactEnv, next_index: usize) -> SymbolFacts {
    let next = &env.segments[next_index];
    if next.kind != BunsetsuKind::Symbol {
        return SymbolFacts::default();
    }
    SymbolFacts {
        is_terminal_punct: env.fact(BoolFact::AT_TERMINAL_PUNCT, next_index),
        is_question_punct: env.fact(BoolFact::AT_QUESTION_PUNCT, next_index),
        is_comma: env.fact(BoolFact::AT_COMMA, next_index),
        is_closing_bracket_only: env.fact(BoolFact::AT_CLOSING_BRACKET_ONLY, next_index),
        opens_bracket: env.fact(BoolFact::AT_OPENS_BRACKET, next_index),
        opens_aside: env.fact(BoolFact::AT_OPENS_ASIDE, next_index),
        is_event_stand_in: env.fact(BoolFact::AT_EVENT_STAND_IN, next_index),
        punct: grammar::NextPunct {
            is_exclaim_punct: env.fact(BoolFact::AT_EXCLAIM_PUNCT, next_index),
            punct_run_has_question: env.fact(BoolFact::PUNCT_RUN_HAS_QUESTION, next_index),
            ellipsis_only_next: env.fact(BoolFact::ELLIPSIS_ONLY_NEXT, next_index),
        },
    }
}

impl grammar::NextContext<'_> {
    pub fn is_period_punct(&self) -> bool {
        self.lazy.get(BoolFact::AT_PERIOD_PUNCT)
    }

    pub fn punct_run_has_emphasis(&self) -> bool {
        self.lazy.get(BoolFact::PUNCT_RUN_HAS_EMPHASIS)
    }

    pub fn reaction_after_ellipsis(&self) -> bool {
        self.lazy.get(BoolFact::REACTION_AFTER_ELLIPSIS)
    }

    pub fn is_bracket_boundary(&self) -> bool {
        !self.bracket_opens_head && self.lazy.get(BoolFact::AT_BRACKET_BOUNDARY)
    }
}

#[derive(Clone, Copy, Default)]
pub struct NextFacts<'a> {
    env: Option<FactEnv<'a>>,
    at: usize,
    carried_only: bool,
}

impl<'a> NextFacts<'a> {
    fn anchored(env: FactEnv<'a>, at: usize) -> Self {
        NextFacts { env: Some(env), at, carried_only: false }
    }

    pub fn carried_only(self) -> Self {
        NextFacts { carried_only: true, ..self }
    }

    fn carried(&self, fact: BoolFact) -> bool {
        self.env.is_some_and(|env| env.fact(fact, self.at))
    }

    fn own(&self, fact: BoolFact) -> bool {
        !self.carried_only && self.carried(fact)
    }
}

macro_rules! next_fact_readers {
    ($owner:ty { $($reader:ident => $read:ident($fact:ident)),* $(,)? }) => {
        impl $owner {
            $(pub fn $reader(&self) -> bool {
                self.facts.$read(BoolFact::$fact)
            })*
        }
    };
}

next_fact_readers!(grammar::QuoteFollow<'_> {
    quote_after_break => carried(QUOTE_AFTER_BREAK),
    wonder_follow => own(WONDER_FOLLOW),
    next_say_ka => own(NEXT_SAY_KA),
    bakari_thinking => own(BAKARI_THINKING),
    quote_after_comma => own(QUOTE_AFTER_COMMA),
    nante_quote => own(NANTE_QUOTE),
    nante_quote_neg_thought => own(NANTE_QUOTE_NEG_THOUGHT),
});

next_fact_readers!(grammar::FollowCues<'_> {
    function_has_negation => own(FUNCTION_HAS_NEGATION),
    next_is_kimatteru => carried(NEXT_IS_KIMATTERU),
    nyan_tail => own(NYAN_TAIL),
});

const LONGEST_ADJUNCT_RUN: usize = 6;

fn is_sentence_break(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Symbol && !is_comma_span(tokens, &segment.span)
}

fn fills_quote_slot(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.function(tokens).iter().any(|token| {
        token.is_lemma(pos::CASE_PARTICLE, "を")
            || token.is_quote_particle()
            || token.is_da_or_desu_aux()
    })
}

fn stands_for_the_quote(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let modifies_noun =
        matches!(segment.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"));
    !modifies_noun
        && segment
            .content(tokens)
            .iter()
            .any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteStandIn))
}

fn follows_quote_particle(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.span.start.checked_sub(1).is_some_and(|before| tokens[before].is_quote_particle())
}

fn tells_how_hard(tokens: &[Token], segment: &Bunsetsu) -> bool {
    tokens[segment.span.start..segment.span.end].iter().any(is_easy_hard_suffix)
}

fn expects_named_argument(tokens: &[Token], argument: &Bunsetsu, predicate: &Bunsetsu) -> bool {
    let names = argument.function(tokens).last().is_some_and(|particle| {
        particle.is_surface(pos::CASE_PARTICLE, "が") || particle.is_surface(pos::BINDING_PARTICLE, "は")
    });
    names
        && predicate.content(tokens).iter().any(|token| token.lemma.as_ref() == "出来る")
        && predicate.content(tokens).iter().any(|token| token.lemma.as_ref() == "期待")
}

fn sets_condition_across(host: &Token, verb: &Token, adjacent: bool) -> bool {
    let becomes = host.lemma.as_ref() == "成る";
    states_condition_with_to(host) && (!adjacent || verb.lemma.as_ref() == "信ずる")
        || becomes && !adjacent && voices_quote(verb.lemma.sym())
}

fn voices_quote(lemma: SymbolId) -> bool {
    semantic_class::has_sym(lemma, SemClass::QuoteSpeakAcross)
        || semantic_class::has_sym(lemma, SemClass::ThinkFollow)
}

pub fn states_condition_with_to(host: &Token) -> bool {
    semantic_class::has_sym(host.lemma.sym(), SemClass::ToConditionHost)
}

fn quotes_across_comma(host: &Token) -> bool {
    semantic_class::has_sym(host.lemma.sym(), SemClass::ToQuoteHost)
}

fn points_at_degree(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let Some(word) = segment.content(tokens).first() else { return false };
    let function = segment.function(tokens).first();
    semantic_class::has_sym(word.lemma.sym(), SemClass::DegreeDeixisWord)
        || semantic_class::has_sym(word.lemma.sym(), SemClass::DegreeDeixisPronoun)
            && function.is_some_and(|particle| {
                particle.is(pos::ADVERBIAL_PARTICLE) && matches!(particle.surface.as_ref(), "だけ" | "ほど" | "まで")
            })
}

impl NextContext<'_> {
    pub fn closes_degree_condition(&self) -> bool {
        self.lazy.env_and_index().is_some_and(|(env, host)| {
            env.kakari
                .dependents(host)
                .filter_map(|dependent| env.segments.get(dependent))
                .any(|segment| points_at_degree(env.tokens, segment))
        })
    }

    fn turns_out_as_told(&self, host: &Token) -> bool {
        host.lemma.as_ref() == "成る"
            && self.lazy.env_and_index().is_some_and(|(env, at)| {
                env.kakari
                    .dependents(at)
                    .filter_map(|dependent| env.segments.get(dependent))
                    .any(|segment| {
                        segment.content(env.tokens).first().is_some_and(|word| {
                            semantic_class::has_sym(word.lemma.sym(), SemClass::OutcomeDeixis)
                        })
                    })
            })
    }

    pub fn changes_state_after_pause(&self) -> bool {
        self.lazy.segments_ahead().find(|(_, segment)| segment.kind != BunsetsuKind::Symbol).is_some_and(
            |(tokens, segment)| {
                segment.content(tokens).first().is_some_and(|token| {
                    token.is(pos::VERB) && ["成る", "為る"].contains(&token.lemma_untagged())
                })
            },
        )
    }

    pub fn resumes_after_ellipsis(&self) -> bool {
        let mut ahead = self.lazy.segments_ahead();
        ahead.next().is_some_and(|(tokens, segment)| {
            tokens[segment.span.start..segment.span.end].iter().all(|token| token.surface.starts_with('…'))
        }) && ahead.any(|(_, segment)| segment.kind != BunsetsuKind::Symbol)
    }

    pub fn reports_clause_across_adjuncts(&self, host: Option<&Token>) -> bool {
        let run: Vec<_> = self
            .lazy
            .segments_ahead()
            .take(LONGEST_ADJUNCT_RUN)
            .take_while(|(tokens, segment)| {
                segment.kind == BunsetsuKind::Predicate
                    || !(is_sentence_break(tokens, segment) || fills_quote_slot(tokens, segment))
            })
            .collect();
        let Some(at) = run.iter().position(|(_, segment)| segment.kind == BunsetsuKind::Predicate) else {
            return false;
        };
        let (tokens, segment) = run[at];
        let told = |host: &Token| self.turns_out_as_told(host);
        if at > 0 && (follows_quote_particle(tokens, segment) || host.is_some_and(told)) {
            return false;
        }
        let names_stand_in =
            run[..=at].iter().any(|(tokens, segment)| stands_for_the_quote(tokens, segment));
        if names_stand_in && !self.is_comma() {
            return false;
        }
        let argument = at.checked_sub(1).map(|before| run[before].1);
        !argument.is_some_and(|argument| expects_named_argument(tokens, argument, segment))
            && !tells_how_hard(tokens, segment)
            && segment
                .content(tokens)
                .iter()
                .find(|token| !token.is(pos::PREFIX))
                .is_some_and(|verb| {
                    let lemma = verb.lemma.sym();
                    !host.is_some_and(|host| sets_condition_across(host, verb, at == 0))
                        && (semantic_class::has_sym(lemma, SemClass::QuoteReportAcross)
                            || names_stand_in && voices_quote(lemma)
                            || (!self.is_comma() || host.is_some_and(quotes_across_comma))
                                && (semantic_class::has_sym(lemma, SemClass::QuoteSpeakAcross)
                                    || semantic_class::has_sym(lemma, SemClass::QuoteExpectAcross)))
                })
    }

    pub fn denies_thought_ahead(&self) -> bool {
        self.words_to_sentence_break()
            .iter()
            .any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::ThoughtDeniedVerb))
    }

    fn words_to_sentence_break(&self) -> Vec<&Token> {
        self.lazy
            .segments_ahead()
            .take_while(|(tokens, segment)| !is_sentence_break(tokens, segment))
            .flat_map(|(tokens, segment)| &tokens[segment.span.start..segment.span.end])
            .filter(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
            .collect()
    }

    pub fn asks_or_defines_meaning(&self) -> bool {
        let words = self.words_to_sentence_break();
        let is_meaning = |token: &Token| semantic_class::has_sym(token.lemma.sym(), SemClass::MeaningHeadNoun);
        let asks = words.first().is_some_and(|word| {
            word.is_lemma(pos::PRONOUN, "何")
                || semantic_class::has_sym(word.lemma.sym(), SemClass::MeaningQuestionWord)
                    && words.iter().take(MEANING_QUESTION_SPAN).any(|token| is_meaning(token))
        });
        let closes_on_meaning = words
            .iter()
            .rev()
            .take_while(|token| !token.is_ta_aux())
            .find(|token| token.is(pos::NOUN) || token.is(pos::VERB) || token.is(pos::ADJECTIVE))
            .is_some_and(|token| is_meaning(token));
        asks || closes_on_meaning
    }
}

const MEANING_QUESTION_SPAN: usize = 5;

impl grammar::QuoteFollow<'_> {
    pub fn licenses_tte_quote(&self) -> bool {
        !self.tte_quote_withheld && self.facts.carried(BoolFact::LICENSES_TTE_QUOTE)
    }

    pub fn reason_formal_head(&self) -> bool {
        self.facts.carried(BoolFact::REASON_FORMAL_HEAD)
    }

    pub fn reason_quoted(&self, concessive: bool) -> Option<crate::transfer::ir::FrameEnding> {
        use crate::transfer::ir;
        if self.facts.carried(BoolFact::REASON_GROUND_HEAD) {
            return Some(ir::quote_adnominal(ir::QuoteMood::Declarative));
        }
        if !self.licenses_tte_quote() {
            return None;
        }
        Some(if concessive {
            ir::quotative(ir::QuoteMood::Declarative)
        } else {
            ir::CAUSE_QUOTE
        })
    }

    pub fn licenses_nominal_copula_quote(&self) -> bool {
        !self.copula_quote_withheld && self.facts.carried(BoolFact::LICENSES_NOMINAL_COPULA_QUOTE)
    }

    pub fn without_tte_quote(&mut self) {
        self.tte_quote_withheld = true;
    }

    pub fn darou_pair_follows(&self) -> bool {
        self.facts.carried(self.by_head(BoolFact::DAROU_PAIR_FOLLOWS_HEAD, BoolFact::DAROU_PAIR_FOLLOWS))
    }

    pub fn tte_clause_follows(&self) -> bool {
        self.facts.carried(self.by_head(BoolFact::TTE_CLAUSE_FOLLOWS_HEAD, BoolFact::TTE_CLAUSE_FOLLOWS))
    }

    pub fn darou_quote_verb(&self) -> bool {
        self.facts.carried(self.by_head(BoolFact::DAROU_QUOTE_VERB_HEAD, BoolFact::DAROU_QUOTE_VERB))
    }

    fn by_head(&self, head: BoolFact, other: BoolFact) -> BoolFact {
        if self.nominal_head { head } else { other }
    }
}

impl NextContext<'_> {
    pub fn quote_target_potential(&self) -> bool {
        self.quote.facts.own(BoolFact::QUOTE_TARGET_POTENTIAL)
    }
}

fn states_a_quality(tokens: &[Token], origins: Origins, segment: &Bunsetsu) -> bool {
    next_content_first_token_of(tokens, origins, Some(segment)).is_some_and(|head| {
        head.is(pos::ADJECTIVE | pos::ADJECTIVAL_NOUN | pos::ADJECTIVAL_CAPABLE)
            && !head.form.is(JaForm::Continuative)
    }) && !segment
        .function(tokens)
        .first()
        .is_some_and(|function| function.is_ni_case_or_copula())
}
