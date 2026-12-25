use crate::semantic_class::{self, SemClass};
use crate::transfer::grammar::nominal_chain::head::is_futari_token;
use crate::transfer::grammar::nominal_chain::joined_shaped_tail_start;
use crate::transfer::grammar::predicate_chain::stem::aux_verb::compound_layer::is_v2_after_voice;
use crate::transfer::grammar::nominal_chain::reading::{
    ends_quantity_tomo, starts_approximate_numeral,
};
use crate::transfer::humble_pronoun::is_humbled_by_me;
use crate::transfer::lexicon::{SelectionSource, log_token_span_reject};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::rule_log::{SpanSite, SpanVeto};
use super::word_merge::record_row;
use super::*;

const HEAD_STAGE: &str = "head";

struct HeadTrace {
    index: usize,
    candidate: CompoundCandidate,
}

impl HeadTrace {
    fn record(&self, event: &str, result: Outcome, reason: &str) {
        pattern_trace::record(|record| {
            let CompoundCandidate { k, row, sentence_like, spelling, word_entry } = self.candidate;
            record
                .phase(Phase::Merge)
                .event(event)
                .text("stage", HEAD_STAGE)
                .interval("g", self.index, self.index + k)
                .text("spelling", spelling.name())
                .display("allow_word", word_entry)
                .display("sentence_like", sentence_like)
                .result(result)
                .reason(reason);
            record_row(record, row);
        });
    }
}

#[derive(Clone, Copy)]
struct Scan<'a> {
    tokens: &'a [Token],
    origins: Origins<'a>,
    collocations: &'a Dictionary,
    dictionary: Option<&'a Dictionary>,
}

struct HeadSite<'a> {
    index: usize,
    result: &'a [Bunsetsu],
}

struct Head {
    content_end: usize,
    rule_id: Option<SegRule>,
    fixed: Option<FixedKind>,
    accepted: Option<AcceptedPrefix>,
}

enum HeadOutcome {
    Closed(Bunsetsu),
    Open(Head),
}

struct Content {
    start: usize,
    end: usize,
    rule_id: Option<SegRule>,
    fixed: Option<FixedKind>,
    dict_started: bool,
    accepted: Option<AcceptedPrefix>,
}

struct FunctionScan {
    end: usize,
    used_copula_aux: bool,
    used_adj_negative: bool,
}

enum FunctionStep {
    Advance(usize),
    CopulaAux,
    AdjNegative,
}

struct PairMerges {
    compound_noun: bool,
    prefix: bool,
    suru_verb: bool,
    suru_dekiru: bool,
    compound_verb_pair: bool,
    honorific_verb_pair: bool,
    adj_noun_pair: bool,
    teki_pair: bool,
    derived_pair: bool,
    latin_run: bool,
    latin_suffix: bool,
    moushiwake: bool,
}

enum PlainMerge {
    Rule(SegRule),
    PrefixOnly,
    Stop,
}

type HeadStage = fn(&Scan, &HeadSite, &mut Head);

const HEAD_STAGES: [HeadStage; 6] = [
    |scan, site, head| scan.honorific_ni_naru_head(site, head),
    |scan, site, head| scan.fixed_predicate_head(site, head),
    |scan, site, head| scan.renyou_suffix_head(site, head),
    |scan, site, head| scan.honorific_prefix_renyou_head(site, head),
    |scan, site, head| scan.renyou_in_context_head(site, head),
    |scan, site, head| scan.dashi_tail_head(site, head),
];

fn purpose_verb_after_continuative(tokens: &[Token], index: usize) -> bool {
    let Some(host) = index.checked_sub(1).map(|previous| &tokens[previous]) else {
        return false;
    };
    tokens[index].is_lemma(pos::VERB_NON_INDEPENDENT, "行く")
        && host.is(pos::VERB)
        && host.form.is(JaForm::Continuative)
        && semantic_class::has_base(&host.lemma, SemClass::CompoundV1IkuPurpose)
}

fn starts_looks_good_after_te(tokens: &[Token], at: usize) -> bool {
    at > 0
        && tokens[at - 1].surface.ends_with(['て', 'で'])
        && !tokens[at - 1].is(pos::NOUN)
        && tokens[at].is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "良い")
        && tokens.get(at + 1).is_some_and(Token::is_appearance_sou)
}

fn first_rule(rows: &[(bool, SegRule)]) -> Option<SegRule> {
    rows.iter().find(|(matched, _)| *matched).map(|(_, rule)| *rule)
}

fn phrase_bunsetsu(start: usize, content_end: usize, end: usize) -> Bunsetsu {
    Bunsetsu::leaf(start, content_end, end, BunsetsuKind::Independent, SegRule::DictPhrase)
}

fn ends_with_polite_negative(tokens: &[Token], end: usize) -> bool {
    tokens[end - 1].surface.as_ref() == "ん" && tokens[end - 2].is_masu()
}

fn closes_on_sahen_timing(tokens: &[Token], content: &Content) -> bool {
    let [.., host, closing] = &tokens[content.start..content.end] else { return false };
    is_suru_capable_noun(host)
        && closing.is(pos::NOUN)
        && semantic_class::has_exact_lemma(closing, SemClass::SahenClosingNoun)
}

fn closes_on_modified_mama(tokens: &[Token], content: &Content) -> bool {
    let mama = &tokens[content.start];
    content.end == content.start + 1
        && mama.is(pos::NOUN)
        && semantic_class::has_sym(mama.surface.sym(), SemClass::MamaNmamaSurface)
        && content.start > 0
        && (tokens[content.start - 1].is_plain_adnominal_predicate()
            || tokens[content.start - 1].is_no_case_particle())
}

fn is_tone_carrying_ne(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "ね")
}

fn is_droppable_after_phrase(token: &Token, previous: &Token) -> bool {
    token.is_droppable_emphasis_final(previous) && !is_tone_carrying_ne(token)
}

pub(super) fn joins_after_te(candidate: &Token) -> bool {
    candidate.is(pos::ADJECTIVE_NON_INDEPENDENT)
        || candidate.is(pos::VERB_NON_INDEPENDENT)
            && semantic_class::has(candidate.lemma_base_untagged(), SemClass::TeFunctionAuxVerb)
}

fn is_predicate_segment_rule(rule_id: SegRule) -> bool {
    matches!(
        rule_id,
        SegRule::SuruVerb
            | SegRule::SuruDekiru
            | SegRule::CompoundVerb
            | SegRule::HonorificVerb
            | SegRule::HonorificNiNaru
            | SegRule::FixedPredicate
            | SegRule::Moushiwake
    )
}

pub fn segment_core(
    tokens: &[Token],
    origins: Origins,
    collocations: &Dictionary,
    dictionary: Option<&Dictionary>,
) -> Vec<Bunsetsu> {
    if tokens.is_empty() {
        return Vec::new();
    }
    let scan = Scan { tokens, origins, collocations, dictionary };
    let mut result = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        let bunsetsu = scan.next_bunsetsu(index, &result);
        index = bunsetsu.span.end;
        result.push(bunsetsu);
    }
    scan.finish_passes(result)
}

impl Scan<'_> {
    fn finish_passes(&self, result: Vec<Bunsetsu>) -> Vec<Bunsetsu> {
        let tokens = self.tokens;
        let mut result = split_toiu_no(tokens, result);
        result = split_no_de_verb(tokens, result);
        let words = LineWords::of(tokens);
        let context = MergeContext { origins: self.origins, collocations: self.collocations, words: &words };
        for rule in MERGE_RULES {
            result = merge_segments(tokens, result, context, rule);
        }
        if let Some(dictionary) = self.dictionary {
            result = merge_adj_naru(tokens, result, self.origins, dictionary);
        }
        debug_assert!(segments_partition_tokens(&result, tokens.len()));
        result
    }

    fn next_bunsetsu(&self, index: usize, result: &[Bunsetsu]) -> Bunsetsu {
        if self.is_symbol_at(index) {
            return Bunsetsu::whole_content(index, index + 1, BunsetsuKind::Symbol, SegRule::Symbol);
        }
        let head = match self.head(&HeadSite { index, result }) {
            HeadOutcome::Closed(bunsetsu) => return bunsetsu,
            HeadOutcome::Open(head) => head,
        };
        let mut content = Content {
            start: index,
            end: head.content_end,
            rule_id: head.rule_id,
            fixed: head.fixed,
            dict_started: matches!(
                head.rule_id,
                Some(SegRule::DictCompound) | Some(SegRule::RenyouNoun)
            ),
            accepted: head.accepted,
        };
        while self.grow_content(&mut content) {}
        let function = self.scan_function(&content);
        self.bunsetsu_from(&content, &function)
    }

    fn is_symbol_at(&self, index: usize) -> bool {
        let token = &self.tokens[index];
        self.origins.bars(self.tokens, index, BoundaryPurpose::SegmentSplit)
            || (is_punctuation(token) && !is_latin_letter_token(token))
    }

    fn head(&self, site: &HeadSite) -> HeadOutcome {
        let mut head = match self.dict_compound_head(site.index) {
            Some(HeadOutcome::Closed(bunsetsu)) => return HeadOutcome::Closed(bunsetsu),
            Some(HeadOutcome::Open(head)) => head,
            None => {
                Head { content_end: site.index + 1, rule_id: None, fixed: None, accepted: None }
            }
        };
        for stage in &HEAD_STAGES {
            stage(self, site, &mut head);
        }
        HeadOutcome::Open(head)
    }

    fn dict_compound_head(&self, index: usize) -> Option<HeadOutcome> {
        let dictionary = self.dictionary?;
        let tokens = self.tokens;
        let candidate = dict_compound_merge_len(tokens, index, self.origins, dictionary)?;
        let CompoundCandidate { k, row, sentence_like, spelling, word_entry } = candidate;
        let trace = HeadTrace { index, candidate };
        if let Some(veto) = self.dict_compound_veto(dictionary, index, k) {
            let site = SpanSite::at(self.origins, index, k);
            let span = (&tokens[index..index + k], SelectionSource::of_row(row));
            log_token_span_reject(dictionary, span, veto, site);
            trace.record("head_rejected", Outcome::Rejected, <&str>::from(veto));
            return None;
        }
        let accepted = AcceptedPrefix::accepted(row, k, spelling, word_entry);
        let tail_end = sentence_alone_tail_end(tokens, index, k);
        if sentence_like || tail_end.is_some() {
            let Some(end) = tail_end.or_else(|| self.phrase_ends_after(index + k)) else {
                let span = (&tokens[index..index + k], SelectionSource::of_row(row));
                let site = SpanSite::at(self.origins, index, k);
                log_token_span_reject(dictionary, span, SpanVeto::PhraseEndsAfterMiss, site);
                let reason = <&str>::from(SpanVeto::PhraseEndsAfterMiss);
                trace.record("head_rejected", Outcome::Rejected, reason);
                return None;
            };
            trace.record("head_adopted", Outcome::Adopted, "closed_phrase");
            return Some(HeadOutcome::Closed(Bunsetsu {
                accepted,
                ..phrase_bunsetsu(index, index + k, end)
            }));
        }
        if is_te_closed_dict_compound(tokens, index + k) {
            trace.record("head_adopted", Outcome::Adopted, "closed_te_compound");
            return Some(HeadOutcome::Closed(Bunsetsu {
                accepted,
                ..Bunsetsu::whole_content(
                    index,
                    index + k,
                    BunsetsuKind::Nominal,
                    SegRule::DictCompound,
                )
            }));
        }
        trace.record("head_adopted", Outcome::Adopted, "open_compound");
        Some(HeadOutcome::Open(Head {
            content_end: index + k,
            rule_id: Some(SegRule::DictCompound),
            fixed: None,
            accepted,
        }))
    }

    fn dict_compound_veto(&self, dictionary: &Dictionary, index: usize, k: usize) -> Option<SpanVeto> {
        let tokens = self.tokens;
        let token = &tokens[index];
        if k == 2 && token.surface.as_ref() == "たび" && token.is(pos::NOUN) {
            Some(SpanVeto::TabiNoun)
        } else if k == 2 && is_verb_derived_pair(token, &tokens[index + 1]) {
            Some(SpanVeto::VerbDerivedPair)
        } else if self.sou_after_continuative(index) {
            Some(SpanVeto::SouAfterContinuative)
        } else if is_tari_light_verb(tokens, index) {
            Some(SpanVeto::TariLightVerb)
        } else if self.compound_cuts_adjective_stem_sou(index, k) {
            Some(SpanVeto::CompoundCutsAdjectiveStemSou)
        } else if purpose_verb_after_continuative(tokens, index) {
            Some(SpanVeto::PurposeVerbAfterContinuative)
        } else if self.naru_after_continuative(index, k) {
            Some(SpanVeto::NaruAfterContinuative)
        } else if tokens.get(index + 1).is_some_and(|noun| {
            derives_known_honorific_verb(Some(dictionary), noun)
                || is_go_honorific_sahen_noun(&tokens[index], noun)
        }) && honorific_ni_naru_len(tokens, self.origins, index, Some(dictionary)).is_some()
        {
            Some(SpanVeto::HonorificNiNaru)
        } else if merges_honorific_no_head(tokens, self.origins, index) {
            Some(SpanVeto::HonorificNoHead)
        } else {
            None
        }
    }

    fn sou_after_continuative(&self, index: usize) -> bool {
        let tokens = self.tokens;
        tokens[index].is_appearance_sou()
            && index > 0
            && (tokens[index - 1].is(pos::VERB)
                || tokens[index - 1].is(pos::AUX_VERB)
                || tokens[index - 1].is(pos::ADJECTIVE))
            && tokens[index - 1].form.is(JaForm::Continuative)
    }

    fn compound_cuts_adjective_stem_sou(&self, index: usize, k: usize) -> bool {
        let tokens = self.tokens;
        tokens[index + k - 1].is(pos::ADJECTIVE)
            && tokens[index + k - 1].form.is(JaForm::Stem)
            && tokens.get(index + k).is_some_and(Token::is_appearance_sou)
    }

    fn naru_after_continuative(&self, index: usize, k: usize) -> bool {
        let tokens = self.tokens;
        let token = &tokens[index];
        k == 2
            && token.surface.as_ref() == "なる"
            && token.is(pos::VERB)
            && index > 0
            && ((tokens[index - 1].is(pos::AUX_VERB) && !tokens[index - 1].is_da_aux())
                || tokens[index - 1].is(pos::ADJECTIVE))
            && tokens[index - 1].form.is(JaForm::Continuative)
            && !tokens.get(index + 2).is_some_and(|after| {
                (after.is(pos::PARTICLE)
                    && !after.is_surface(pos::CASE_PARTICLE, "に")
                    && !after.is_surface(pos::CASE_PARTICLE, "の"))
                    || (after.is(pos::AUX_VERB) && after.surface.as_ref() == "で")
            })
    }

    fn phrase_ends_after(&self, end: usize) -> Option<usize> {
        let tokens = self.tokens;
        let polite_negative = ends_with_polite_negative(tokens, end);
        let finals_end = if polite_negative { self.final_particle_run_end(end) } else { end };
        let Some(next_token) = tokens.get(finals_end) else {
            return Some(finals_end);
        };
        let barred = self.origins.bars(tokens, finals_end, BoundaryPurpose::PhraseEnd);
        let ends_clause = if finals_end > end {
            final_run_closes_before(self.origins, tokens, finals_end)
        } else {
            is_punctuation(next_token) || (polite_negative && !next_token.is_particle_or_aux())
        };
        (ends_clause || barred).then_some(finals_end)
    }

    fn final_particle_run_end(&self, start: usize) -> usize {
        let tokens = self.tokens;
        let continues_run = |at: usize| {
            is_droppable_after_phrase(&tokens[at], &tokens[at - 1])
                && !self.origins.gap_before(at)
                && !self.origins.bars(tokens, at, BoundaryPurpose::PhraseEnd)
        };
        (start..tokens.len()).find(|&at| !continues_run(at)).unwrap_or(tokens.len())
    }

    fn honorific_ni_naru_head(&self, site: &HeadSite, head: &mut Head) {
        if head.rule_id.is_none()
            && let Some(len) = honorific_ni_naru_len(self.tokens, self.origins, site.index, self.dictionary)
        {
            head.rule_id = Some(SegRule::HonorificNiNaru);
            head.content_end = site.index + len;
        }
    }

    fn fixed_predicate_head(&self, site: &HeadSite, head: &mut Head) {
        if head.rule_id.is_none()
            && let Some(kind) = fixed_predicate_at(self.tokens, self.origins, site.index)
        {
            head.rule_id = Some(SegRule::FixedPredicate);
            head.content_end = site.index + kind.token_len();
            head.fixed = Some(kind);
        }
    }

    fn renyou_suffix_gate(&self, index: usize) -> bool {
        let tokens = self.tokens;
        let token = &tokens[index];
        let next = tokens.get(index + 1);
        if is_renyou_host_of_noun(token, next) {
            return true;
        }
        let Some(suffix) = renyou_suffix(token, next) else {
            return false;
        };
        match suffix {
            RenyouSuffix::Sama => {
                !index.checked_sub(1).and_then(|i| tokens.get(i)).is_some_and(|prev| prev.is(pos::NOUN))
            }
            RenyouSuffix::Shidai => {
                shidai_is_as_soon_as(tokens.get(index + 2))
                    && self.dictionary.is_some_and(|dict| renyou_noun_entry(dict, token).is_none())
            }
            RenyouSuffix::Role => {
                !index.checked_sub(1).and_then(|i| tokens.get(i)).is_some_and(|prev| {
                    prev.is(pos::CASE_PARTICLE)
                        && matches!(prev.surface.as_ref(), "を" | "に" | "へ")
                })
            }
            _ => true,
        }
    }

    fn renyou_suffix_head(&self, site: &HeadSite, head: &mut Head) {
        let (tokens, index) = (self.tokens, site.index);
        let renyou_suffix_gate = self.renyou_suffix_gate(index);
        if head.rule_id.is_none()
            && let Some(dictionary) = self.dictionary
            && (renyou_noun_entry(dictionary, &tokens[index]).is_some() || renyou_suffix_gate)
            && let Some(next_token) = tokens.get(index + 1)
            && !self.origins.gap_before(index + 1)
            && is_renyou_noun_next_token(next_token)
            && (renyou_suffix_gate || !prev_blocks_renyou_noun(tokens, site.result, index))
        {
            head.rule_id = Some(SegRule::RenyouNoun);
        }
    }

    fn honorific_prefix_renyou_head(&self, site: &HeadSite, head: &mut Head) {
        let (tokens, origins, index) = (self.tokens, self.origins, site.index);
        if head.rule_id.is_none()
            && let Some(dictionary) = self.dictionary
            && tokens[index].is_go_prefix()
            && let Some(verb) = tokens.get(index + 1)
            && verb.surface.as_ref() != "帰り"
            && !verb.is_lemma(pos::VERB, "付き合う")
            && let Some(next_token) = tokens.get(index + 2)
            && origins.run_is_joined(index..index + 3)
            && is_renyou_noun_next_token(next_token)
            && (is_renyou_host_of_noun(verb, Some(next_token))
                || renyou_suffix(verb, Some(next_token)).is_some_and(|suffix| {
                    !matches!(suffix, RenyouSuffix::Sama | RenyouSuffix::Shidai)
                })
                || (renyou_noun_entry(dictionary, verb).is_some()
                    && next_token.is(pos::NOUN_COMMON)
                    && !next_token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
                    && next_token.surface.chars().any(|c| !('\u{3040}'..='\u{309F}').contains(&c))))
        {
            head.rule_id = Some(SegRule::RenyouNoun);
        }
    }

    fn renyou_in_context_head(&self, site: &HeadSite, head: &mut Head) {
        if head.rule_id.is_none()
            && let Some(dictionary) = self.dictionary
            && renyou_noun_in_context(dictionary, self.tokens, site.index)
            && !self.origins.gap_before(site.index + 1)
        {
            head.rule_id = Some(SegRule::RenyouNoun);
        }
    }

    fn dashi_tail_head(&self, site: &HeadSite, head: &mut Head) {
        let (tokens, index) = (self.tokens, site.index);
        if head.rule_id == Some(SegRule::RenyouNoun)
            && self.dictionary.is_some_and(|dict| renyou_noun_entry(dict, &tokens[index]).is_some())
            && tokens.get(index + 1).is_some_and(|dashi| {
                dashi.is_lemma(pos::NOUN, "出し") && dashi.surface.as_ref() == "だし"
            })
            && tokens.get(index + 2).is_none_or(is_punctuation)
        {
            head.content_end = index + 2;
        }
    }

    fn grow_content(&self, content: &mut Content) -> bool {
        let before = content.end;
        let grew = self.grow_content_step(content);
        if grew {
            self.trace_growth(content, before);
        }
        grew
    }

    fn trace_growth(&self, content: &Content, before: usize) {
        pattern_trace::record(|record| {
            let grown = &self.tokens[before..content.end];
            let absorbed: Vec<&str> = grown.iter().map(|token| token.surface.as_ref()).collect();
            record
                .phase(Phase::Merge)
                .event("content_grown")
                .interval("g", content.start, content.end)
                .interval("absorbed", before, content.end)
                .text("tokens", &absorbed.join(" "))
                .text("rule", content.rule_id.map_or("-", <&str>::from))
                .display("dict_started", content.dict_started)
                .result(Outcome::Adopted);
        });
    }

    fn grow_content_step(&self, content: &mut Content) -> bool {
        let (tokens, origins) = (self.tokens, self.origins);
        if content.end >= tokens.len() || origins.gap_before(content.end) {
            return false;
        }
        let previous = &tokens[content.end - 1];
        let next = &tokens[content.end];
        if self.absorbs_number_run(content, previous, next) {
            return true;
        }
        let pair = self.pair_merges(content, previous, next);
        if self.absorbs_sugiru(content, previous, next) {
            return true;
        }
        if content.dict_started {
            return self.grow_dict_started(content, &pair, previous, next);
        }
        match pair.plain_merge() {
            PlainMerge::Rule(rule) => content.rule_id = Some(rule),
            PlainMerge::PrefixOnly => {}
            PlainMerge::Stop => return false,
        }
        content.end += 1;
        true
    }

    fn absorbs_number_run(&self, content: &mut Content, previous: &Token, next: &Token) -> bool {
        let (tokens, origins) = (self.tokens, self.origins);
        let absorbs_separator = is_arabic_digit_token(previous)
            && is_number_separator_symbol(next)
            && !origins.gap_before(content.end + 1)
            && tokens
                .get(content.end + 1)
                .is_some_and(is_arabic_digit_token);
        let absorbs_numeral_comma = !absorbs_separator
            && numeral_comma_before_counter(tokens, content.start, content.end)
            && !origins.gap_before(content.end + 1);
        if absorbs_separator || absorbs_numeral_comma {
            content.end += 2;
            content.rule_id = Some(SegRule::NumberRun);
            return true;
        }
        false
    }

    fn absorbs_sugiru(&self, content: &mut Content, previous: &Token, next: &Token) -> bool {
        let (tokens, origins) = (self.tokens, self.origins);
        let after = tokens.get(content.end + 1);
        if !content.dict_started
            && merges_nai_sugiru(previous, next, after)
            && !origins.gap_before(content.end + 1)
        {
            content.rule_id = Some(SegRule::CompoundVerb);
            content.end += 2;
            return true;
        }
        if !content.dict_started
            && merges_easy_hard_sugiru(previous, next, after)
            && !origins.gap_before(content.end + 1)
        {
            content.rule_id = Some(SegRule::CompoundVerb);
            content.end += 2;
            return true;
        }
        false
    }

    fn grow_dict_started(
        &self,
        content: &mut Content,
        pair: &PairMerges,
        previous: &Token,
        next: &Token,
    ) -> bool {
        if let Some(rule) = pair.dict_started_rule() {
            content.rule_id = Some(rule);
            content.dict_started = false;
            content.end += 1;
            return true;
        }
        if !self.dict_compound_continues(content, pair, previous, next) {
            return false;
        }
        content.end += 1;
        true
    }

    fn dict_compound_continues(
        &self,
        content: &Content,
        pair: &PairMerges,
        previous: &Token,
        next: &Token,
    ) -> bool {
        let tokens = self.tokens;
        pair.compound_noun
            || pair.prefix
            || pair.adj_noun_pair
            || pair.teki_pair
            || pair.derived_pair
            || pair.latin_run
            || pair.latin_suffix
            || next.is(pos::SUFFIX_NOMINAL)
            || (content.rule_id == Some(SegRule::RenyouNoun)
                && previous.is(pos::VERB)
                && (renyou_suffix(previous, Some(next)).is_some()
                    || is_renyou_host_of_noun(previous, Some(next))
                    || (tokens[content.start].is_go_prefix()
                        && is_renyou_noun_next_token(next))))
    }

    fn pair_merges(&self, content: &Content, previous: &Token, next: &Token) -> PairMerges {
        let (tokens, origins, dictionary) = (self.tokens, self.origins, self.dictionary);
        let single_token_content = content.end == content.start + 1;
        let merges_derived_pair = merges_derived(previous, next)
            || (is_voice_derived_prefix(tokens, content.end - 1)
                && !origins.gap_before(content.end + 1));
        let merges_moushiwake = single_token_content
            && ((is_moushiwake_noun(previous) && next.is_nai_or_exist_predicate())
                || merges_nai_idiom(previous, next));
        let suru_verb_next = next.is_suru_verb() || is_nasaru_verb(next);
        let dekiru_next = is_dekiru_verb(next);
        let suru_host = (suru_verb_next || dekiru_next)
            && (is_suru_host(previous)
                || ends_in_suru_verb_noun(&tokens[content.start..content.end]));
        PairMerges {
            compound_noun: self.pair_compound_noun(content, previous, next),
            prefix: previous.is(pos::PREFIX) && starts_content(next),
            suru_verb: suru_verb_next
                && (suru_host
                    || is_numeral_counter_suru_host(tokens, content.start, content.end - 1)),
            suru_dekiru: suru_host && dekiru_next,
            compound_verb_pair: self.pair_compound_verb(content, previous, next),
            honorific_verb_pair: merges_honorific_verb(
                tokens,
                content.start,
                previous,
                next,
                dictionary,
            ),
            adj_noun_pair: merges_adj_noun(previous, next),
            teki_pair: merges_teki(previous, next),
            derived_pair: merges_derived_pair,
            latin_run: is_latin_letter_token(previous) && is_latin_letter_token(next),
            latin_suffix: is_latin_letter_token(previous)
                && (next.is(pos::NOUN) || next.is(pos::SUFFIX_NOMINAL)),
            moushiwake: merges_moushiwake,
        }
    }

    fn pair_compound_noun(&self, content: &Content, previous: &Token, next: &Token) -> bool {
        let tokens = self.tokens;
        let formal_noun_before_suru = content.end == content.start + 1
            && semantic_class::has_sym(previous.surface.sym(), SemClass::KotoMonoSurface)
            && is_suru_capable_noun(next)
            && tokens.get(content.end + 1).is_some_and(Token::is_suru_verb);
        let sa_after_easy_hard = content.end == content.start + 1
            && content.start > 0
            && previous.is_surface(pos::SUFFIX_NOMINAL, "さ")
            && is_easy_hard_stem(&tokens[content.start - 1]);
        let degree_noun_closes = content.end > content.start + 1
            && previous.is_surface(pos::SUFFIX_NOMINAL, "さ")
            && tokens[content.end - 2].is(pos::ADJECTIVE)
            && next.is(pos::NOUN)
            && !next.is(pos::NOUN_NUMERAL)
            && !next.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE);
        let pronoun_numeral_head =
            previous.is(pos::PRONOUN) && starts_approximate_numeral(tokens, content.end - 1);
        let quantity_tomo_closes_noun = ends_quantity_tomo(&tokens[content.start..content.end])
            && !next.is(pos::NOUN_NUMERAL);
        let humbled_pronoun_head = is_humbled_by_me(tokens, content.end - 1);
        let apology_begins = is_moushiwake_noun(next)
            && tokens.get(content.end + 1).is_some_and(Token::is_nai_or_exist_predicate);
        let pronoun_host_noun = previous.is(pos::PRONOUN)
            && next.is(pos::NOUN)
            && semantic_class::has_exact_lemma(next, SemClass::PronounHostNoun);
        let adverbial_before_na_adjective = previous.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
            && next.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
            && tokens.get(content.end + 1).is_some_and(Token::is_plain_adnominal_da);
        let alone_together = (is_futari_token(next)
            || semantic_class::has_sym(next.lemma.sym(), SemClass::HitoriLemma))
            && tokens.get(content.end + 1).is_some_and(|kiri| kiri.is_lemma(pos::ADVERBIAL_PARTICLE, "きり"));
        ((previous.is(pos::NOUN) || previous.is(pos::SUFFIX_NOMINAL))
            && !alone_together
            && !formal_noun_before_suru
            && !sa_after_easy_hard
            && !degree_noun_closes
            && !quantity_tomo_closes_noun
            && !previous.is_tame_noun()
            && !closes_on_modified_mama(tokens, content)
            && !(next.is(pos::NOUN) && closes_on_sahen_timing(tokens, content))
            && !is_kana_ippai_noun(next)
            && !adverbial_before_na_adjective
            && !apology_begins
            && (next.is(pos::NOUN) || next.is(pos::SUFFIX_NOMINAL)))
            || ((previous.is(pos::PRONOUN) || previous.is(pos::ADJECTIVAL_NOUN))
                && next.is(pos::SUFFIX_NOMINAL))
            || pronoun_numeral_head
            || pronoun_host_noun
            || humbled_pronoun_head
    }

    fn pair_compound_verb(&self, content: &Content, previous: &Token, next: &Token) -> bool {
        let tokens = self.tokens;
        let position = CompoundPosition {
            te_kuru: tokens.get(content.end + 1).is_some_and(|te| te.is_te_de())
                && tokens.get(content.end + 2).is_some_and(|kuru| kuru.lemma.as_ref() == "来る"),
            after_wo: content.end == content.start + 1
                && content.start > 0
                && tokens[content.start - 1].is_surface(pos::CASE_PARTICLE, "を"),
            after_sahen_noun: content.end == content.start + 2
                && is_suru_capable_noun(&tokens[content.start]),
            nominal_sugi_after_tte: (previous.is(pos::ADJECTIVAL_NOUN) || previous.is(pos::NOUN))
                && content.end == content.start + 1
                && content.start > 0
                && tokens[content.start - 1].is_surface(pos::ADVERBIAL_PARTICLE, "って"),
            after_tsuki_quantity: tsuki_after_quantity(tokens, content.end - 1, self.origins),
        };
        let closes_ni_yori = previous.lemma_untagged() == "因る"
            && content.start > 0
            && tokens[content.start - 1].is_ni_case_or_copula();
        !closes_ni_yori
            && next.is(pos::VERB_NON_INDEPENDENT)
            && (merges_compound_verb(self.dictionary, previous, next, &position)
                || self.joined_shaped_sugiru(content, next))
    }

    fn joined_shaped_sugiru(&self, content: &Content, next: &Token) -> bool {
        next.is_sugi_aux_verb()
            && self.dictionary.is_some_and(|dictionary| {
                joined_shaped_tail_start(dictionary, &self.tokens[content.start..content.end]).is_some()
            })
    }

    fn scan_function(&self, content: &Content) -> FunctionScan {
        let mut scan = FunctionScan {
            end: content.end,
            used_copula_aux: false,
            used_adj_negative: false,
        };
        while let Some(step) = self.function_step(content, scan.end) {
            match step {
                FunctionStep::Advance(len) => scan.end += len,
                FunctionStep::CopulaAux => {
                    scan.used_copula_aux = true;
                    scan.end += 1;
                }
                FunctionStep::AdjNegative => {
                    scan.used_adj_negative = true;
                    scan.end += 1;
                }
            }
        }
        scan
    }

    fn function_step(&self, content: &Content, function_end: usize) -> Option<FunctionStep> {
        let (tokens, origins) = (self.tokens, self.origins);
        if function_end >= tokens.len() {
            return None;
        }
        if origins.gap_before(function_end)
            && !is_spaced_latin_nominal_function(tokens, content.end, function_end)
        {
            return None;
        }
        let candidate = &tokens[function_end];
        if starts_rashii_without_noun(tokens, function_end) || starts_looks_good_after_te(tokens, function_end) {
            return None;
        }
        if is_function_word(candidate) {
            return Some(FunctionStep::Advance(1));
        }
        if function_end > content.start {
            return self.auxiliary_step(content, function_end);
        }
        None
    }

    fn heads_negated_compound_at(&self, at: usize) -> bool {
        self.dictionary.is_some_and(|dictionary| {
            heads_negated_compound(self.tokens, at, self.origins, dictionary)
        })
    }

    fn auxiliary_step(&self, content: &Content, function_end: usize) -> Option<FunctionStep> {
        let (tokens, origins) = (self.tokens, self.origins);
        let candidate = &tokens[function_end];
        let previous = &tokens[function_end - 1];
        if previous.is_te_de()
            && joins_after_te(candidate)
            && !self.heads_negated_compound_at(function_end)
            && !precedes_ppanashi(tokens, function_end)
            && !splits_te_yokunai(tokens, function_end)
            && !is_compound_particle_te_before_adjective(
                tokens,
                content.start,
                content.end,
                function_end,
            )
        {
            return Some(FunctionStep::Advance(1));
        }
        if joins_focused_auxiliary(tokens, function_end) {
            return Some(FunctionStep::Advance(1));
        }
        if function_end > content.end
            && is_v2_after_voice(&tokens[content.end - 1], previous, candidate)
        {
            return Some(FunctionStep::Advance(1));
        }
        if is_auxiliary_verb_like(candidate)
            && is_copula_aux_context(tokens, function_end)
            && !splits_de_iru(tokens, content.end, function_end)
            && !splits_de_miru(tokens, content.end, function_end)
            && !splits_de_yoi(tokens, content.end, function_end)
            && !splits_de_aux_verb(tokens, content.end, function_end)
            && !splits_de_wa_aux(tokens, function_end)
            && !splits_ppanashi_copula(tokens, function_end)
            && !splits_lead_de_yoi(tokens, function_end)
            && !splits_ari_eru(tokens, function_end)
        {
            return Some(FunctionStep::CopulaAux);
        }
        if previous.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
            && candidate.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
            && candidate.surface.as_ref() == "し"
            && tokens
                .get(function_end + 1)
                .is_some_and(|te| te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て"))
            && tokens.get(function_end + 2).is_none_or(|after| after.is(pos::SUPPLEMENTARY_SYMBOL))
            && !tokens[content.start].is(pos::AUX_VERB)
            && !origins.gap_before(function_end + 1)
        {
            return Some(FunctionStep::Advance(2));
        }
        let mo_between = function_end >= content.start + 2
            && previous.is_surface(pos::BINDING_PARTICLE, "も")
            && is_adjective_negative_after_renyou(&tokens[function_end - 2], candidate);
        if is_adjective_negative_after_renyou(previous, candidate) || mo_between {
            return Some(FunctionStep::AdjNegative);
        }
        None
    }

    fn bunsetsu_from(&self, content: &Content, function: &FunctionScan) -> Bunsetsu {
        let tokens = self.tokens;
        let content_span = NormalizedSpan::new(content.start, content.end);
        let function_span = NormalizedSpan::new(content.end, function.end);
        let span = NormalizedSpan::new(content.start, function.end);
        let (kind, rule_id) = self.kind_and_rule(content.rule_id, &content_span, &function_span, function);
        let content_kind = kind;
        let (kind, rule_id) = self.dearu_beki_override(kind, rule_id, &content_span, &function_span);
        let fixed = content.fixed.filter(|_| rule_id == SegRule::FixedPredicate);
        let merged_from = match rule_id {
            SegRule::FixedPredicate => fixed.map(|fixed_kind| {
                fixed_predicate_originals(tokens, &span, &function_span, fixed_kind)
            }),
            SegRule::HonorificNiNaru => Some(honorific_ni_naru_originals(&span)),
            _ => None,
        };
        let construction =
            segmenter_record(tokens, &span, &content_span, &function_span, kind, rule_id, fixed);
        Bunsetsu {
            span,
            content: content_span,
            function: function_span,
            kind,
            content_kind,
            rule_id,
            merged_from,
            construction,
            frame_match: None,
            absorbs: None,
            accepted: content.accepted,
        }
    }

    fn kind_and_rule(
        &self,
        rule_id: Option<SegRule>,
        content_span: &NormalizedSpan,
        function_span: &NormalizedSpan,
        function: &FunctionScan,
    ) -> (BunsetsuKind, SegRule) {
        let tokens = self.tokens;
        if let Some(rule) = rule_id.filter(|rule| is_predicate_segment_rule(*rule)) {
            return (BunsetsuKind::Predicate, rule);
        }
        if rule_id == Some(SegRule::DictCompound)
            && self.is_adverb_tte_before_sa_reru(content_span, function_span)
        {
            return (BunsetsuKind::Adverbial, SegRule::DictCompound);
        }
        if rule_id.is_none() && routes_adverb_quote(tokens, content_span) {
            return (BunsetsuKind::Nominal, SegRule::AdverbQuote);
        }
        if self.is_nominal_rule(rule_id, content_span) {
            return (BunsetsuKind::Nominal, rule_id.expect("checked by the condition above"));
        }
        let classify_token = tokens[content_span.start..content_span.end]
            .iter()
            .find(|token| !token.is(pos::PREFIX));
        let (kind, default_rule_id) = classify_kind(classify_token);
        let function_rule_id = function
            .used_copula_aux
            .then_some(SegRule::CopulaAux)
            .or(function.used_adj_negative.then_some(SegRule::AdjNegative));
        (kind, rule_id.or(function_rule_id).unwrap_or(default_rule_id))
    }

    fn is_adverb_tte_before_sa_reru(
        &self,
        content_span: &NormalizedSpan,
        function_span: &NormalizedSpan,
    ) -> bool {
        let tokens = self.tokens;
        tokens[content_span.start..content_span.end]
            .iter()
            .all(|token| token.is(pos::ADVERB))
            && matches!(
                &tokens[function_span.start..function_span.end],
                [tte] if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
            )
            && tokens.get(function_span.end).is_some_and(|token| {
                token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") && token.form == CForm::IRREALIS_SA
            })
            && tokens
                .get(function_span.end + 1)
                .is_some_and(|token| token.is_lemma(pos::AUX_VERB, "れる"))
    }

    fn is_nominal_rule(&self, rule_id: Option<SegRule>, content_span: &NormalizedSpan) -> bool {
        let tokens = self.tokens;
        rule_id == Some(SegRule::DictCompound)
            || rule_id == Some(SegRule::AdjNoun)
            || (!content_span.is_empty()
                && tokens[content_span.start].is(pos::ADJECTIVE)
                && tokens[content_span.start].form.is(JaForm::Stem)
                && tokens
                    .get(content_span.start + 1)
                    .is_some_and(|sa| sa.is_surface(pos::SUFFIX_NOMINAL, "さ"))
                && content_span.end > content_span.start + 2
                && tokens[content_span.start + 2].is(pos::NOUN_NUMERAL))
            || rule_id == Some(SegRule::RenyouNoun)
            || rule_id == Some(SegRule::TekiNominal)
            || rule_id == Some(SegRule::DerivedNominal)
    }

    fn dearu_beki_override(
        &self,
        kind: BunsetsuKind,
        rule_id: SegRule,
        content_span: &NormalizedSpan,
        function_span: &NormalizedSpan,
    ) -> (BunsetsuKind, SegRule) {
        if kind == BunsetsuKind::Nominal
            && !content_span.is_empty()
            && begins_with_dearu_beki(span_tokens(self.tokens, function_span))
        {
            (BunsetsuKind::Predicate, SegRule::DearuBeki)
        } else {
            (kind, rule_id)
        }
    }
}

impl PairMerges {
    fn dict_started_rule(&self) -> Option<SegRule> {
        first_rule(&[
            (self.suru_verb, SegRule::SuruVerb),
            (self.suru_dekiru, SegRule::SuruDekiru),
            (self.compound_verb_pair, SegRule::CompoundVerb),
            (self.honorific_verb_pair, SegRule::HonorificVerb),
        ])
    }

    fn plain_merge(&self) -> PlainMerge {
        let rule = first_rule(&[
            (self.compound_noun, SegRule::CompoundNoun),
            (self.suru_verb, SegRule::SuruVerb),
            (self.suru_dekiru, SegRule::SuruDekiru),
            (self.compound_verb_pair, SegRule::CompoundVerb),
            (self.honorific_verb_pair, SegRule::HonorificVerb),
            (self.adj_noun_pair, SegRule::AdjNoun),
            (self.teki_pair, SegRule::TekiNominal),
            (self.derived_pair, SegRule::DerivedNominal),
            (self.moushiwake, SegRule::Moushiwake),
            (self.latin_run || self.latin_suffix, SegRule::LatinRun),
        ]);
        match rule {
            Some(rule) => PlainMerge::Rule(rule),
            None if self.prefix => PlainMerge::PrefixOnly,
            None => PlainMerge::Stop,
        }
    }
}
