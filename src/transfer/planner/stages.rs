use super::fixed_phrase::FixedPhraseCall;
use super::independent::IndependentCall;
use super::nominal::NominalCall;
use super::predicate::{ChainEmit, EmitFlow, PredicateCall};
use super::retry::{BunsetsuCall, RetryCall};
use super::*;
use crate::transfer::stage_counts;
use jk_trans_rules_ir::generate_schema::PhraseRun;

trait StageResult {
    const MISS: Self;

    fn is_hit(&self) -> bool;
}

impl StageResult for bool {
    const MISS: bool = false;

    fn is_hit(&self) -> bool {
        *self
    }
}

impl<T> StageResult for Option<T> {
    const MISS: Self = None;

    fn is_hit(&self) -> bool {
        self.is_some()
    }
}

macro_rules! first_hit {
    ($planner:ident $args:tt: $($member:ident $(($($extra:expr),+))?),+ $(,)?) => {'stage: {
        $(
            let result = first_hit!(@call $planner $member $args ($($($extra),+)?));
            let hit = StageResult::is_hit(&result);
            stage_counts::record(
                stage_counts::PLANNER_MEMBER,
                || stringify!($member).to_string(),
                hit,
            );
            if hit {
                break 'stage result;
            }
        )+
        StageResult::MISS
    }};
    (@call $planner:ident $member:ident ($($arg:expr),+) ($($extra:expr),*)) => {
        $planner.$member($($arg),+ $(, $extra)*)
    };
}

macro_rules! thread_emit {
    ($planner:ident($call:expr), $emit:ident: $($member:ident),+ $(,)?) => {{
        $(
            let flow = $planner.$member($call, $emit);
            stage_counts::record(
                stage_counts::PLANNER_MEMBER,
                || stringify!($member).to_string(),
                flow.is_break(),
            );
            let $emit = flow?;
        )+
        EmitFlow::Continue($emit)
    }};
}

impl TransferPlanner<'_> {
    pub(super) fn bunsetsu_stage(&mut self, call: &mut BunsetsuCall<'_>) -> bool {
        first_hit!(self (call):
            bunsetsu_fixed_phrase, bunsetsu_nominal, bunsetsu_predicate,
            bunsetsu_adverbial, bunsetsu_independent,
        )
    }

    pub(super) fn fixed_phrase_stage(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        first_hit!(self (call):
            run_fixed_phrase_table(PhraseRun::Mizushirazu), try_nante_koto_nai, try_doushita,
            fixed_reading_phrase_stage,
            run_fixed_phrase_table(PhraseRun::KitaiGreeting),
            try_da_to_condition, try_da_to_suru_absorbed,
            run_fixed_phrase_table(PhraseRun::DaToStutter),
            try_korean_surname, try_interjection_to, try_same_noun_de,
            run_fixed_phrase_table(PhraseRun::TokoroDe),
            run_fixed_phrase_table(PhraseRun::NakuIdiom),
            run_fixed_phrase_table(PhraseRun::CommaIdioms),
            try_nominal_tsuu_no_topic,
            run_fixed_phrase_table(PhraseRun::WonderKotoDe),
            try_interjection_tte_quote,
        )
    }

    pub(super) fn fixed_reading_phrase_stage(&mut self, call: &mut FixedPhraseCall<'_>) -> bool {
        first_hit!(self (call):
            run_fixed_phrase_table(PhraseRun::DouiuKoto),
            run_fixed_phrase_table(PhraseRun::InterjectionNa),
            run_fixed_phrase_table(PhraseRun::IdiomTail),
            run_fixed_phrase_table(PhraseRun::TekiNa),
            run_fixed_phrase_table(PhraseRun::IkuraNaniDemo),
            run_fixed_phrase_table(PhraseRun::NegativeAdverb),
            run_fixed_phrase_table(PhraseRun::OkitaiIiKo),
            run_fixed_phrase_table(PhraseRun::ShittaKoto),
            run_fixed_phrase_table(PhraseRun::Nanchara),
            run_fixed_phrase_table(PhraseRun::NaniIdiom),
        )
    }

    pub(super) fn nominal_fixed_stage(&mut self, call: &mut NominalCall<'_>) -> Option<Dispatched> {
        first_hit!(self (call):
            try_gaman_follow, try_gaman_noun_copula, try_sonna_koto, try_de_mo_nee_fixed,
        )
    }

    pub(super) fn nominal_chain_stage(
        &mut self,
        call: &mut NominalCall<'_>,
        chain: &mut NominalChainMatch,
    ) -> Option<Dispatched> {
        first_hit!(self (call, chain):
            apply_head_roles, drop_keizoku_after_zutto, try_merge_progressive_into_adverb,
            tokoro_to_degree, replace_muda_stem, complement_before_koshita,
            apply_doushi_toka_toori, try_absorb_koto_head, try_koto_role, adjust_pair_particles,
            apply_time_topic_adverbial, append_vocative_honorific, prefix_hou_comparative,
            try_merge_hou, fix_mae_readings, try_lex_role, try_merge_toori, try_join_as_is_to_noun,
            try_absorb_kind_head, apply_tame_role,
            adnominalize_orphan_copula, try_mono_de_na, try_join_previous,
        )
    }

    pub(super) fn independent_stage(&mut self, call: &mut IndependentCall<'_>) -> bool {
        first_hit!(self (call):
            try_ne_drop_after_interjection, try_interjection_tte, try_shikashinagara,
            try_de_nai_to, try_onaji_kurai, try_mata_na, try_de_ne_before_comma,
            try_orphan_tteba, try_filler_desu_ne, try_orphan_deshou, try_orphan_rashii_word,
            try_orphan_rashiku, try_orphan_conjunction, try_orphan_rashiku_nai,
            try_orphan_rashii_chain, try_orphan_copula_negative, try_independent_head_janai,
            try_orphan_de_wa_aru, try_gapped_conditional, try_detached_explanation,
            try_orphan_comma, try_hazu_demonstrative, try_stutter_de_desu,
            try_orphan_polite_tail, try_symbol_copula, try_closing_bracket_to_iu,
            try_closing_bracket_compound, try_bracket_resemblance, try_closing_bracket_josa, try_demonstrative_iu, try_sore_ni_shitemo,
            try_dict_phrase,
        )
    }

    pub(super) fn retry_stage(&mut self, call: &mut RetryCall<'_>) -> bool {
        first_hit!(self (call):
            retry_lone_ja_nominal_stage, retry_without_sa_filler, retry_as_sentence_final,
            retry_without_final_particle, retry_te_split, retry_vacant_slot_split,
            retry_trailing_particle_run, retry_general_tail_cut, delegate_past_copula,
            retry_general_tail_cut_dirty, retry_keeping_composed_head,
        )
    }

    pub(super) fn chain_adjustments(&mut self, call: &PredicateCall<'_>, emit: &mut ChainEmit) {
        self.promote_shifted_argument(call, emit);
        self.presume_after_counterfactual(call, emit);
        self.soften_ii_after_da_to(call, emit);
        self.drop_past_before_hou(call, emit);
        self.prefix_comparative_after_hou(call, emit);
        self.absorb_degree_adverb_into_excess(call, emit);
        self.mark_absent_adverbial(call, emit);
        self.attribute_manner_before_suru(call, emit);
        self.negate_after_nan_tomo(call, emit);
        self.ask_what_in_question(call, emit);
        self.analyze_negation_after_degree_adverb(call, emit);
        self.note_chain_unknowns(call, emit);
        self.apply_suru_passive_role(call, emit);
        self.honor_humble_dative(call, emit);
        self.honor_subject_title(call, emit);
        self.soften_direction_after_instrumental(call, emit);
        self.prohibit_cessation_request(call, emit);
    }

    pub(super) fn chain_placements(
        &mut self,
        call: &mut PredicateCall<'_>,
        emit: Box<ChainEmit>,
    ) -> EmitFlow {
        thread_emit!(self(call), emit:
            place_sou_iwarete_idiom, place_nominal_copula_head, place_dou_natteiru,
            place_collocation, place_drop_previous_merge, adopt_comma_desu_ending,
        )
    }

    pub(super) fn consume_stage(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        first_hit!(self (tokens, index):
            consume_mata_ha, consume_degree_particle, consume_numeral,
            consume_kana_tail, consume_stutter_start, consume_stutter_filler,
            consume_punctuation, consume_honorific_prefix,
        )
    }

    pub(super) fn unknown_tail_stage(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        first_hit!(self (tokens, index):
            tail_orphan_no, tail_you_ni, plan_question_ka, plan_comma_ka, tail_te_chain,
            tail_polite_main, plan_copula_residue, plan_nominal_tail, plan_fallback_tail,
            plan_predicate_tail, tail_polite_copula, tail_note_late_candidate, tail_polite_late,
        )
    }
}
