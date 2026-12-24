use crate::rules_data::baked_rules_data;
use crate::transfer::layers::{StemLayers, respect_apart, shows_respect};
use crate::token::{ctype, pos};
use crate::ja_form::{CForm, JaForm};
use crate::conjugate::{
    AuxLayer, Humble, INSUFFICIENT_PREFIX, KNOW_LEMMA, LexVia, NegKind, PassiveForm, PredKind,
    PredOp, ProgressiveStandIn, Stem,
};
use crate::dictionary::{Dictionary, EntryRef};
use crate::layer::{CausativeForm, Join, Layer, LayerOp, Necessity, NecessityForm, TeAuxKind};
use crate::transfer::necessity::{self, necessity_layer, necessity_layer_at, necessity_layer_by_pair};
use crate::gloss_shape::{self, GlossShape};
use crate::transfer::bunsetsu::{
    Bunsetsu, BunsetsuKind, SegRule,
};
use crate::transfer::construction::{
    ConstructionMatch, ConstructionOp, FixedCopula, FixedKind, KamoHead, KamoPrefix, KamoTail,
    kamo_shape, kamo_tail_ending,
};
use crate::transfer::grammar::nominal_chain::{
    is_merged_sahen_suffix,
    DeMoRole, DouKaSuruRole, KiIdiom, dou_ka_suru_event_function, honorific_row_host,
    interpret_honorific_copula,
    interpret_ja_tail_after_head,
    join_nominal_words, join_nominal_words_with_head, kamo_head_base, ki_idiom_of_predicate, ppanashi_text, rewrite_de_aru,
    shaped_adjective_stem, translate_content_words, ShapedAdjective,
};
use crate::transfer::grammar::{
    darou_to_connective, IkaForm, KikareruReading, MoodSite, NextVerbSkip, ThoughtFollow, WonderIdiom, classify_thought_follow, conj_tail_head,
    final_particle_mood, finalize_connective, is_ikeru_or_naru, is_short_deshou, mood_token_before,
    nakya_nakucha_len,
    finalize_at_utterance_end,
    obligation2_trigger_len, obligation_trigger_len, prohibition_trigger_len,
    reminder_tail_complete, wonder_idiom,
};
use crate::transfer::inflection::{
    Inflection, NegatedTeiru, NegationEntry, Polarity, TeiruNegReading,
    Tense, negate_stem_layered, negate_text_stem, quotative_declarative_plain, realize_adnominal,
};
use crate::transfer::lexicon::{
    JoinedCompound, accept_content_entry, is_e_row_ichidan_lemma, is_compound_verb_aux_lemma,
    is_gated_compound_aux_lemma, is_move_verb,
    is_moushiwake_noun, joined_compound_verb_match, is_suru_capable_noun, peek_content_word,
    realize_content_word, orth_base_entry, ContentRow, content_word_row,
};
use crate::semantic_class::{self, SemClass};
use crate::transfer::ir::{self, AuxMood, CopulaBody, FinalShade, FrameEnding, Particle, QuoteMood, Rel};
use crate::transfer::grammar::adverbial_frame::{YouNiQuote, adverbial_particle_ending};
use crate::transfer::fail_reason::{FailReason, note as note_fail, token_label};
use crate::transfer::node_state::FailureType;
use crate::Token;
use crate::to_role;
use crate::transfer::ability::{self, ability_layer, ability_layer_at};
use crate::transfer::desire::{self, desire_layer, desire_layer_at};
use crate::transfer::conjecture::{appearance_sou_layer, conjecture_layer_at, seems_layer};
use crate::transfer::benefactive::{self, benefactive_layer};

pub mod adnominal;
pub mod alt;
pub mod asked_statement;
pub mod aspect;
pub mod chain_end;
pub mod chain_loop;
pub mod closing;
pub mod construction_frame;
pub mod dake_tail;
pub mod ending;
pub mod evidential;
pub mod finish;
pub mod first_token;
pub mod head_copula;
pub mod head_janai;
pub mod head_nominal;
pub mod interp;
pub mod ka_closing;
pub mod modal;
pub mod mood;
pub mod nominal_head;
pub mod nominalizer;
pub mod ops_check;
pub mod passive_lexical;
pub mod pattern;
pub mod permission;
mod site;
pub mod promise;
pub mod quote;
pub mod role;
pub mod select_stem;
pub mod special;
pub mod stage_hooks;
pub mod stage_hooks_l5c;
pub mod stage_hooks_l5d;
pub mod state;
pub mod state_adnominal;
pub mod stem;
pub mod tail;
pub mod tail_prep;
pub mod tame;
pub mod te_aux;
pub mod transition;
pub mod voice;

pub use transition::Matcher;

use self::{
    adnominal::*, alt::*, aspect::*, chain_end::*, chain_loop::*, finish::*, head_copula::*, head_nominal::*,
    modal::*, passive_lexical::*, promise::*, select_stem::*, special::*, state::*, tail::*, tail_prep::*,
    transition::*, voice::*,
};
pub use self::{
    closing::*, ending::*, mood::*, nominal_head::*, nominalizer::*, pattern::*, quote::*, stem::*,
    te_aux::*,
};
pub use crate::transfer::grammar::tail::darou::{DarouSite, darou_noun_tail};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ArgumentShift {
    #[default]
    Unchanged,
    AgentToSubject,
    ObjectToSubject { particle_token: usize },
    ObjectToSource { particle_token: usize },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PredicateChainMatch {
    pub stem: Stem,
    pub inflection: Inflection,
    pub rule_id: &'static str,
    pub argument_shift: ArgumentShift,
    pub unknown: Vec<String>,
    pub read_roles: Vec<(usize, ReadRole)>,
}

pub const HEAD_NOMINAL_JA_TAIL_RULE: &str = "chain.head_nominal_ja_tail";

impl PredicateChainMatch {
    pub fn unrecorded(
        stem: Stem,
        inflection: Inflection,
        rule_id: &'static str,
        unknown: Vec<String>,
    ) -> Self {
        let argument_shift = ArgumentShift::Unchanged;
        Self { stem, inflection, rule_id, argument_shift, unknown, read_roles: Vec::new() }
    }

    pub fn absorbs(&self) -> Option<jk_trans_rules_ir::table_ir::fixed::Absorption> {
        use jk_trans_rules_ir::table_ir::fixed::{Absorption, OpId};
        use crate::transfer::scope::Op;
        self.inflection.wonder_absorbs_question().then(|| Absorption {
            consumed: OpId(Op::Q as u8),
            replacement: OpId(Op::Wonder as u8),
        })
    }

    pub fn nominal_copula_head(&self) -> Option<crate::transfer::grammar::nominal_chain::NominalChainMatch> {
        use crate::transfer::grammar::nominal_chain::{ChainEffect, NominalChainMatch, NominalTail, NominalWord};
        (self.stem.outer_op() == Some(PredOp::NominalCopulaHead)).then(|| NominalChainMatch {
            model_kept_genitive: false,
            spoken_drops_genitive: false,
            effect: ChainEffect::Plain,
            words: vec![NominalWord::plain(self.stem.text.clone(), HEAD_NOMINAL_JA_TAIL_RULE)],
            particles: Vec::new(),
            tail: NominalTail::Copula(self.inflection.clone()),
            rule_id: HEAD_NOMINAL_JA_TAIL_RULE,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadRole {
    Explanation,
    Nominalized,
    Only,
    Consumed,
}

pub fn interpret_predicate_chain(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    interpret_predicate_chain_with(tokens, bunsetsu, dictionary, ctx, chain_trace, None, None)
}

pub fn interpret_collocation_chain(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
    phrase_stem: &Stem,
) -> Option<PredicateChainMatch> {
    let phrase_ctx = crate::transfer::grammar::NeighborContext { phrase_stem: true, ..ctx.clone() };
    let mut matched = interpret_predicate_chain_with(
        tokens,
        bunsetsu,
        dictionary,
        &phrase_ctx,
        chain_trace,
        None,
        Some(phrase_stem),
    )?;
    let uses_voice_phrase = ctx
        .collocation_voice
        .and_then(|found| found.stem())
        .is_some_and(|voiced| matched.stem.descends_from(&voiced));
    if !matched.stem.descends_from(phrase_stem) && !uses_voice_phrase {
        return None;
    }
    if phrase_stem.kind == PredKind::Descriptive
        && matched.inflection.is_plain_adnominal()
        && matched.inflection.tense == Tense::Past
        && matches!(bunsetsu.function(tokens), [only] if only.lemma.as_ref() == "た")
    {
        matched.inflection.tense = Tense::NonPast;
    }
    Some(matched)
}

pub fn interpret_suffix_adjective_chain(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
    phrase_stem: &Stem,
) -> Option<PredicateChainMatch> {
    let phrase_ctx = crate::transfer::grammar::NeighborContext { phrase_stem: true, ..ctx.clone() };
    interpret_predicate_chain_with(
        tokens,
        bunsetsu,
        dictionary,
        &phrase_ctx,
        chain_trace,
        None,
        Some(phrase_stem),
    )
}

fn interpret_predicate_chain_with(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    mut chain_trace: Option<&mut Vec<String>>,
    adj_stem: Option<&Stem>,
    phrase_stem: Option<&Stem>,
) -> Option<PredicateChainMatch> {
    let absorbed;
    let (tokens, bunsetsu) = if bunsetsu.own_op() == Some(ConstructionOp::HonorificNiNaru)
        && bunsetsu.function.start < bunsetsu.function.end
        && let Some(reru) = tokens.get(bunsetsu.function.start)
    {
        let mut virtual_tokens = tokens.to_vec();
        virtual_tokens[bunsetsu.content.end - 1].form = reru.form;
        virtual_tokens.remove(bunsetsu.function.start);
        let mut virtual_bunsetsu = bunsetsu.clone();
        virtual_bunsetsu.function =
            crate::transfer::NormalizedSpan::new(bunsetsu.function.start, bunsetsu.function.end - 1);
        virtual_bunsetsu.span = crate::transfer::NormalizedSpan::new(bunsetsu.span.start, bunsetsu.span.end - 1);
        virtual_bunsetsu.drop_merged_pieces();
        absorbed = (virtual_tokens, virtual_bunsetsu);
        (absorbed.0.as_slice(), &absorbed.1)
    } else {
        (tokens, bunsetsu)
    };
    let matched = interpret_predicate_chain_core(
        tokens,
        bunsetsu,
        dictionary,
        ctx,
        chain_trace.as_deref_mut(),
        adj_stem,
        phrase_stem,
    );
    if let Some(mut found) = matched {
        to_role::settle(tokens, bunsetsu, &mut found);
        return Some(found);
    }
    let (virtual_tokens, virtual_bunsetsu) =
        rewrite_de_aru(tokens, bunsetsu, bunsetsu.function.start)?;
    let mut found = interpret_predicate_chain_core(
        &virtual_tokens,
        &virtual_bunsetsu,
        dictionary,
        ctx,
        chain_trace,
        adj_stem,
        phrase_stem,
    )?;
    to_role::settle(&virtual_tokens, &virtual_bunsetsu, &mut found);
    Some(found)
}

fn interpret_predicate_chain_core(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    mut chain_trace: Option<&mut Vec<String>>,
    adj_stem: Option<&Stem>,
    phrase_stem: Option<&Stem>,
) -> Option<PredicateChainMatch> {
    if let Some(result) = interpret_predicate_rule(
        tokens,
        bunsetsu,
        dictionary,
        ctx,
        chain_trace.as_deref_mut(),
        phrase_stem,
    ) {
        return result;
    }

    let fixed_record = fixed_predicate_record(bunsetsu);
    let fixed_content: Vec<Token>;
    let content_tokens: &[Token] = if let Some((kind, copula)) = fixed_record {
        fixed_content = fixed_predicate_content(bunsetsu.content(tokens), kind, copula);
        &fixed_content
    } else {
        bunsetsu.content(tokens)
    };
    if let Some(result) =
        interpret_predicate_special(tokens, bunsetsu, dictionary, ctx, content_tokens)
    {
        return result;
    }
    let has_honorific_prefix = content_tokens
        .first()
        .is_some_and(|token| token.is_go_prefix())
        && !content_tokens.get(1).is_some_and(|token| token.is(pos::ADJECTIVE));
    if let Some(result) = interpret_honorific_no_you(
        bunsetsu,
        bunsetsu.function(tokens),
        dictionary,
        ctx,
        content_tokens,
        chain_trace.as_deref_mut(),
    ) {
        return result;
    }
    let mut unknown = Vec::new();
    let head = PredicateHead { tokens, bunsetsu, dictionary, ctx, content_tokens, adj_stem, phrase_stem };
    let Some(PredicateStem {
        stem,
        short_causative_passive,
        long_causative,
        ki_idiom,
        has_godan_potential_base,
        head_is_potential_like,
        head_single_token,
        de_mo_role,
    }) = select_predicate_stem(head, &mut unknown)
    else {
        note_fail(FailureType::NoLexeme, || FailReason::Lexical);
        return None;
    };
    let previous_ga_is_wake = ctx
        .prev.previous_nominal_ga_content_last_token
        .is_some_and(|token| token.is_lemma(pos::NOUN, "訳"));

    let short_agent_active =
        short_causative_passive.as_ref().is_some_and(|short| short.agent_active);
    let tail = prepare_tail(&head, fixed_record, short_causative_passive.as_ref(), ki_idiom, stem);
    let function_tokens = tail.function.tokens();
    let is_suru_bunsetsu = is_suru_head(&head);
    let chain_stems =
        lexical_chain_stems(&head, function_tokens, &tail.stem, has_honorific_prefix, is_suru_bunsetsu);
    let function_start = function_start_of(bunsetsu, function_tokens);
    let chain_input = ChainInput {
        tokens: function_tokens,
        ctx,
        dictionary,
        content: tail.chain_content().unwrap_or(content_tokens),
        honored_verb: stem::honored_verb_of_ni_naru(content_tokens).map(std::borrow::Cow::into_owned),
        head_is_potential_like,
        has_honorific_prefix,
        head_single_token,
        is_suru_bunsetsu: is_suru_bunsetsu && !tail.stem.has_source_lemma_suffix("する"),
        content_ends_in_suru: is_suru_bunsetsu,
        previous_ga_is_wake,
        has_godan_potential_base,
        passive_lexical_stem: chain_stems.passive_lexical_stem,
        te_aru_passive_stem: chain_stems.te_aru_passive_stem,
        sino_verbal_passive_stem: chain_stems.sino_verbal_passive_stem,
        move_verb_stem: chain_stems.move_verb_stem,
        long_causative,
        tail_negated_teiru: tail
            .facts
            .progressive_negation
            .and_then(|class| negated_teiru_reading(class, content_tokens, &ctx.before, NegationEntry::Tail)),
        perfect_negation_at: tail.facts.perfect_negation_at,
        construction: bunsetsu.construction.as_ref().filter(|_| function_start.is_some()),
        frame_match: bunsetsu.frame_match.as_deref().filter(|_| function_start.is_some()),
        function_start: function_start.unwrap_or(bunsetsu.function.start),
        after_token: tokens.get(bunsetsu.function.end),
        merged: bunsetsu.merged_from.is_some(),
    };
    let mut argument_shift = ArgumentShift::Unchanged;
    let mut read_roles = Vec::new();
    let (stem, inflection) = parse_predicate_tail(
        PredicateTailParse {
            stem: &tail.stem,
            unadjusted_stem: &tail.unadjusted_stem,
            input: &chain_input,
            content_tokens,
            sugi: tail.sugi.as_ref(),
        },
        chain_trace,
        &mut read_roles,
        &mut argument_shift,
    )?;
    let stem = stem.with_owner(|| head.lexical_index());
    let finish = PredicateFinish {
        ctx,
        content_tokens,
        function_tokens,
        tail: tail.facts,
        tail_negated_teiru: chain_input.tail_negated_teiru,
        ki_idiom,
        de_mo_role,
        argument_shift: match short_agent_active {
            true => ArgumentShift::AgentToSubject,
            false => argument_shift,
        },
    };
    Some(finish_predicate_match(finish, stem, inflection, unknown, read_roles))
}

struct PredicateTailParse<'a> {
    stem: &'a Stem,
    unadjusted_stem: &'a Stem,
    input: &'a ChainInput<'a>,
    content_tokens: &'a [Token],
    sugi: Option<&'a SugiRewrite<'a>>,
}

fn parse_predicate_tail(
    parse: PredicateTailParse<'_>,
    mut chain_trace: Option<&mut Vec<String>>,
    read_roles: &mut Vec<(usize, ReadRole)>,
    argument_shift: &mut ArgumentShift,
) -> Option<(Stem, Inflection)> {
    let PredicateTailParse { stem, unadjusted_stem, input, content_tokens, sugi } = parse;
    let mut parsed = volitional_go_to_do_chain(
        stem,
        input,
        chain_trace.as_deref_mut(),
        read_roles,
        argument_shift,
    );
    if parsed.is_none() {
        parsed = parse_function_chain_reading(
            stem,
            input,
            chain_trace.as_deref_mut(),
            read_roles,
            argument_shift,
        );
    }
    if parsed.is_none()
        && let Some(sugi) = sugi
    {
        let original = ChainInput {
            tokens: sugi.original.tokens(),
            content: content_tokens,
            perfect_negation_at: None,
            ..input.clone()
        };
        *argument_shift = ArgumentShift::Unchanged;
        parsed = parse_function_chain_reading(
            unadjusted_stem,
            &original,
            chain_trace,
            read_roles,
            argument_shift,
        );
    }
    parsed
}

fn interpret_predicate_rule(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
    phrase_stem: Option<&Stem>,
) -> Option<Option<PredicateChainMatch>> {
    if bunsetsu.construction.as_ref().is_some_and(|matched| matched.has_op(ConstructionOp::CopulaEru)) {
        return Some(interpret_copula_eru(tokens, bunsetsu, dictionary, ctx, chain_trace));
    }
    if matches!(bunsetsu.own_op(), Some(ConstructionOp::HearsaySou)) {
        return Some(interpret_hearsay_sou_nominal(
            tokens, bunsetsu, dictionary, ctx, chain_trace,
        ));
    }
    if bunsetsu.content.is_empty() {
        return Some(None);
    }
    if bunsetsu.rule_id == SegRule::FrameNominal {
        return Some(interpret_frame_nominal(tokens, bunsetsu, dictionary, ctx, chain_trace));
    }
    match bunsetsu.own_op() {
        Some(ConstructionOp::PermissionDe { .. }) => {
            return Some(interpret_permission_de_nominal(
                tokens, bunsetsu, dictionary, ctx, chain_trace,
            ));
        }
        Some(ConstructionOp::ObligationNominal { .. }) => {
            return Some(interpret_obligation_nominal(
                tokens, bunsetsu, dictionary, ctx, chain_trace,
            ));
        }
        Some(ConstructionOp::DearuBeki) => {
            return Some(interpret_dearu_beki(tokens, bunsetsu, dictionary, ctx, chain_trace));
        }
        Some(ConstructionOp::ChigaiNai { .. }) => {
            return Some(interpret_chigai_nai(tokens, bunsetsu, dictionary, ctx, chain_trace));
        }
        _ => {}
    }
    if matches!(
        bunsetsu.rule_id,
        SegRule::AdjNaru | SegRule::ShapedNaru | SegRule::SuffixNaru
    ) {
        return Some(interpret_adj_naru(tokens, bunsetsu, dictionary, ctx, chain_trace));
    }
    if bunsetsu.rule_id == SegRule::PpanashiNiSuru {
        return Some(interpret_ppanashi_ni_suru(tokens, bunsetsu, dictionary, ctx, chain_trace));
    }
    if matches!(
        bunsetsu.rule_id,
        SegRule::AdjAri | SegRule::AdjMieru | SegRule::SuffixNaku
    ) {
        return Some(interpret_adj_follow(tokens, bunsetsu, dictionary, ctx, chain_trace));
    }
    if bunsetsu.construction.as_ref().is_some_and(|record| record.tokoro_da().is_some()) {
        return Some(interpret_tokoro_da(
            tokens, bunsetsu, dictionary, ctx, chain_trace, phrase_stem,
        ));
    }
    None
}

fn interpret_predicate_special(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    content_tokens: &[Token],
) -> Option<Option<PredicateChainMatch>> {
    if let [taisuru] = content_tokens
        && taisuru.lemma.as_ref() == "対する"
        && taisuru.form.is_plain(JaForm::Adnominal)
        && bunsetsu.function.is_empty()
        && ctx.next.head_is_nominal
        && ctx.previous_content_last_token.is_some_and(|before| before.is_ni_case_or_copula())
    {
        return Some(Some(PredicateChainMatch::unrecorded(
            Stem::new("대하", PredKind::Descriptive),
            Inflection::plain(FrameEnding::ADNOMINAL, "chain.ni_taisuru"),
            "chain.ni_taisuru",
            Vec::new(),
        )));
    }
    if let [only] = content_tokens
        && only.lemma_untagged() == "出来る"
        && let [dake] = &tokens[bunsetsu.content.end..bunsetsu.function.end]
        && dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
    {
        return Some(Some(PredicateChainMatch::unrecorded(
            Stem::regular("가능한 한", PredKind::Descriptive).with_closed(),
            Inflection::plain(FrameEnding::ADVERBIAL, "chain.dekiru_dake"),
            "chain.dekiru_dake",
            Vec::new(),
        )));
    }
    if let Some((stem, inflection)) =
        interpret_honorific_copula(tokens, bunsetsu, dictionary, ctx.next.quote_next())
    {
        return Some(Some(PredicateChainMatch::unrecorded(
            stem,
            inflection,
            "chain.honorific_copula",
            Vec::new(),
        )));
    }
    if let [prefix, verb] = content_tokens
        && prefix.is_go_prefix()
        && verb.is(pos::VERB)
        && verb.form.is_stem_continuative()
        && let [particle_no] =&tokens[bunsetsu.content.end..bunsetsu.function.end]
        && particle_no.is_surface(pos::CASE_PARTICLE, "の")
        && ctx.next.next_is_nominal()
        && ctx.next.content_first_token.is_some()
        && !ctx
            .next
            .content_first_token
            .is_some_and(|token| token.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様"))
        && let Some(stem) = honorific_renyou_stem(dictionary, prefix, verb)
    {
        let (head_ending, head_rule) = adnominal_kind_before(ctx.next.content_first_token);
        let inflection = if head_ending == FrameEnding::ADNOMINAL_PROSPECTIVE {
            Inflection::plain(head_ending, head_rule)
        } else {
            Inflection::plain(FrameEnding::ADNOMINAL, "chain.honorific_no_adnominal")
                .with_surface_tense(Tense::Past, true)
        };
        return Some(Some(PredicateChainMatch::unrecorded(
            stem,
            inflection,
            "chain.honorific_no_adnominal",
            Vec::new(),
        )));
    }
    None
}

fn interpret_honorific_no_you(
    bunsetsu: &Bunsetsu,
    function: &[Token],
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    content_tokens: &[Token],
    chain_trace: Option<&mut Vec<String>>,
) -> Option<Option<PredicateChainMatch>> {
    if let [prefix, verb] = content_tokens
        && prefix.is_go_prefix()
        && verb.is(pos::VERB)
        && verb.form.is_stem_continuative()
        && let [particle_no, you, rest @ ..] = function
        && particle_no.is_surface(pos::CASE_PARTICLE, "の")
        && you.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
        && !rest.is_empty()
        && let Some((honorific, past)) = honorific_no_you_host(dictionary, content_tokens, verb)
    {
        let layer = seems_layer(Join::Adnominal { past });
        let stem = Stem::layered_regular(&honorific, layer).inherit_source(&honorific);
        let input = nominal_host_input(bunsetsu, rest, content_tokens, None, ctx, dictionary);
        return Some(parse_function_chain(&stem, &input, chain_trace).map(|(final_stem, inflection)| {
            PredicateChainMatch::unrecorded(
                final_stem,
                inflection,
                "chain.honorific_no_you",
                Vec::new(),
            )
        }));
    }
    None
}

fn honorific_no_you_host(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    verb: &Token,
) -> Option<(Stem, bool)> {
    match honorific_row_host(content_tokens) {
        Some(host) => {
            let past = host.clause_tense() == Tense::Past;
            Some((host.stem, past))
        }
        None => honorific_si_base_stem(dictionary, verb).map(|stem| (stem, true)),
    }
}

fn synthetic_token(surface: &str, lemma: &str, pos: crate::token::Pos) -> Token {
    Token { surface: surface.into(), lemma: lemma.into(), pos, ..Token::default() }
}

pub fn chain_groups() -> impl Iterator<Item = (&'static str, &'static str)> {
    baked_rules_data().chain_groups.iter().copied()
}

fn parse_function_chain(
    stem: &Stem,
    input: &ChainInput<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<(Stem, Inflection)> {
    parse_function_chain_carrying(stem, input, chain_trace, &mut ArgumentShift::Unchanged)
}

fn parse_function_chain_carrying(
    stem: &Stem,
    input: &ChainInput<'_>,
    chain_trace: Option<&mut Vec<String>>,
    argument_shift: &mut ArgumentShift,
) -> Option<(Stem, Inflection)> {
    parse_function_chain_reading(stem, input, chain_trace, &mut Vec::new(), argument_shift)
}

fn parse_function_chain_reading(
    stem: &Stem,
    input: &ChainInput<'_>,
    chain_trace: Option<&mut Vec<String>>,
    reads: &mut Vec<(usize, ReadRole)>,
    argument_shift: &mut ArgumentShift,
) -> Option<(Stem, Inflection)> {
    let (mut final_stem, mut inflection) =
        parse_function_chain_steps(stem, input, chain_trace, reads, argument_shift)?;
    retarget_before_no_reason(&mut inflection, input);
    retarget_tame_head(&final_stem, &mut inflection, input);
    if relates_nouns(&final_stem, &inflection, input) {
        final_stem = Stem::regular(final_stem.text.clone(), PredKind::Descriptive).derived_from(&final_stem);
    }
    if stem.is_excess() {
        final_stem.mark_excess();
    }
    if final_stem.source.is_none() {
        final_stem.source = stem.source.clone();
    }
    Some((final_stem, inflection))
}

fn note_partial_state(state: &ChainState, input: &ChainInput<'_>) {
    crate::transfer::fail_reason::note_partial(|| crate::transfer::fail_reason::Partial {
        stem: state.stem.clone(),
        polarity: state.polarity,
        tense: state.tense.effective(),
        polite: state.polite,
        cursor: state.cursor,
        rest: input
            .tokens
            .get(state.cursor..)
            .unwrap_or_default()
            .iter()
            .map(|token| token.surface.to_string())
            .collect(),
    });
}

fn parse_function_chain_steps(
    stem: &Stem,
    input: &ChainInput<'_>,
    chain_trace: Option<&mut Vec<String>>,
    reads: &mut Vec<(usize, ReadRole)>,
    argument_shift: &mut ArgumentShift,
) -> Option<(Stem, Inflection)> {
    reads.clear();
    let ttara_ok = input.ctx.next.is_final()
        || input.ctx.next.is_final_or_comma()
        || input
            .next_first()
            .zip(input.content.last())
            .is_some_and(|(next, head)| next.lemma == head.lemma);
    let mut chain_trace = chain_trace;
    if let Some((tail, tail_len)) =
        insistent_tail_from(
            input.tokens,
            input.closes_comma_or_bracket(),
            ttara_ok,
        )
        && let Some(result) = parse_insistent_chain(
            stem,
            input,
            tail,
            tail_len,
            chain_trace.as_deref_mut(),
            argument_shift,
        )
    {
        return Some(result);
    }
    let traced = chain_trace.as_deref_mut();
    if let Some(result) = quote_particle_chain(stem, input, traced, argument_shift) {
        return Some(result);
    }
    if input.tokens.is_empty() {
        let bare = bare_function_ending(stem, input);
        if bare.is_none() {
            note_fail(FailureType::UnsupportedGrammar, || FailReason::Unfinished {
                cursor: 0,
                last: "(bare)".to_owned(),
            });
            crate::transfer::fail_reason::note_partial(|| crate::transfer::fail_reason::Partial {
                stem: stem.clone(),
                polarity: Polarity::Affirmative,
                tense: Tense::NonPast,
                polite: false,
                cursor: 0,
                rest: Vec::new(),
            });
        }
        return bare;
    }

    let sou_idiom = matches!(input.content, [say] if say.lemma.as_ref() == "言う")
        && matches!(
            input.tokens,
            [passive, te, miru, conditional]
                if passive.is_lemma(pos::AUX_VERB, "れる")
                    && te.is_te_de()
                    && miru.lemma.as_ref() == "見る"
                    && semantic_class::has_sym(conditional.surface.sym(), SemClass::BaToConditionSurface)
        );
    let state = ChainState {
        cursor: if sou_idiom { 3 } else { 0 },
        stem: if sou_idiom {
            Stem::regular("그러고 보".to_string(), PredKind::Action).with_idiom()
        } else {
            stem.clone()
        },
        polarity: if input
            .content
            .last()
            .is_some_and(|t| t.mark.retag == Some(crate::token::RetagMark::EmbeddedNegation))
        {
            Polarity::Negative
        } else {
            Polarity::Affirmative
        },
        tense: TenseSlot::new(Tense::NonPast),
        polite: input.starts_polite(),
        rule_id: "chain.predicate",
        last: ChainTag::Other,
        allow_bare_copula: false,
        allow_hearsay_copula: false,
        head_is_potential_like: input.head_is_potential_like,
        argument_shift: *argument_shift,
        negated_teiru: input.tail_negated_teiru,
        past_folded_into_adnominal: false,
        source_benefactive: false,
        you_ni_quote: None,
        head: head_before(input, if sou_idiom { 3 } else { 0 }),
        head_form: head_form_before(input, if sou_idiom { 3 } else { 0 }),
    };
    let mut trace = ChainTrace(chain_trace);
    if sou_idiom {
        trace.note(input.tokens, 0, 3, "SouIdiom");
    }
    if input.ctx.chain_alt && trace.0.is_some() {
        return run_with_alternatives(state, input, trace, reads, argument_shift);
    }
    let mut ctl = AltCtl { argument_shift: *argument_shift, ..AltCtl::default() };
    let result = run_chain_loop(state, input, trace, &mut ctl);
    *reads = ctl.reads;
    *argument_shift = ctl.argument_shift;
    result
}
