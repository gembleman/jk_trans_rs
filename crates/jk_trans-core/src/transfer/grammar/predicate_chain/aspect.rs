use crate::token::{CType, ctype, pos};
use super::*;
use crate::teiru_aspect::{self, PassiveVerdict};

pub mod casual_tail;
pub mod progressive;
pub mod step;
pub mod te_auxiliary;
pub mod te_demand;

pub use casual_tail::normalize_casual_tail;
pub use progressive::{
    CarriedLets, ProgressiveFacts, adnominal_end as progressive_adnominal_end,
    has_speech_head as progressive_has_speech_head,
    honorific_ora_passive, is_naru_plain_stem, is_naru_result_state, is_oro_volitional,
    is_progressive_drop, is_sahen_potential, is_volitional_verb, passive_resultative_is,
    perfect_negation_proposal, potential_base_or_same, progressive_carried, progressive_facts,
    sahen_resultative_stem, stative_descriptive_stem,
};
pub use te_auxiliary::{
    TeAuxRead, benefactive_demand_proposal, causee_ni_before, demand_imperative_stem,
    kure_plain_question_proposal,
};

fn contracted_progressive_modifier_continues(input: &ChainInput<'_>) -> bool {
    if input.adnominal_head_first().is_some() {
        return true;
    }
    if input.ctx.next.kind() != Some(BunsetsuKind::Predicate) {
        return false;
    }
    let Some(next_content) = input.next_first() else {
        return false;
    };
    if !next_content.is(pos::ADJECTIVE) || !next_content.form.is_plain(JaForm::Adnominal) {
        return false;
    }
    input.ctx.next.next_next_kind == Some(BunsetsuKind::Nominal)
        || input
            .next_function_first()
            .is_some_and(|token| token.is(pos::PARTICLE) && token.surface.as_ref() == "の")
}

const BECOME_PASSIVE_STEM: &str = "되";

fn is_standalone_become_passive(input: &ChainInput<'_>) -> bool {
    input
        .ctx
        .suru_passive
        .is_some_and(|role| role.stem == BECOME_PASSIVE_STEM && !role.attach)
}

const INTRANSITIVE_PASSIVE_ENDINGS: [char; 8] = ['되', '지', '이', '히', '리', '기', '붙', '녹'];

fn ends_as_intransitive(stem: &Stem) -> bool {
    let word = stem.text.rsplit(' ').next().unwrap_or_default();
    word.ends_with(INTRANSITIVE_PASSIVE_ENDINGS)
        || crate::verb_government::korean_stem_never_takes_object(word)
}

fn resultative_passive_join(state: &ChainState, input: &ChainInput<'_>) -> Option<Join> {
    if state.stem.kind != PredKind::Action {
        return None;
    }
    if state.stem.outer_is_passive_doe()
        && (is_sahen_resultative_content(input.content) || is_standalone_become_passive(input))
    {
        return Some(Join::Text);
    }
    let listed = match teiru_aspect::passive_verdict(input.content) {
        Some(PassiveVerdict::Resultative) => ends_as_intransitive(&state.stem),
        Some(PassiveVerdict::Progressive) => false,
        None => {
            is_passive_result_state_content(input.content)
                || (is_passive_result_compound_content(input.content)
                    && ends_as_intransitive(&state.stem))
        }
    };
    if !listed
        || state.stem.outer_passive_form().is_none()
        || state.stem.outer_is_passive_ge_doe()
        || state.stem.outer_is_passive_bada()
    {
        return None;
    }
    Some(if state.stem.outer_is_passive_doe() { Join::Text } else { Join::A })
}

struct ContractedTeHost {
    verb_lemma: &'static str,
    verb_head: &'static str,
    verb_type: Option<&'static str>,
}

fn contracted_te_host(token: &Token) -> Option<ContractedTeHost> {
    if !token.is(pos::AUX_VERB) {
        return None;
    }
    match token.lemma.as_ref() {
        "てく" => Some(ContractedTeHost { verb_lemma: "行く", verb_head: "い", verb_type: None }),
        "てらっしゃる" => {
            Some(ContractedTeHost { verb_lemma: "いらっしゃる", verb_head: "い", verb_type: None })
        }
        "たる" if token.conjugation_type.is(ctype::SHIMO_ICHIDAN_RA) => {
            Some(ContractedTeHost { verb_lemma: "遣る", verb_head: "や", verb_type: Some("五段-ラ行") })
        }
        _ => None,
    }
}

const TE_HEADS: (&str, &str) = ("て", "で");
const TARU_HEADS: (&str, &str) = ("た", "だ");

fn quoted_by_te<'t>(mut after: impl Iterator<Item = &'t Token>) -> bool {
    let (Some(te), Some(verb)) = (after.next(), after.next()) else {
        return false;
    };
    (te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") || te.is_tte_quote())
        && (verb.is_say_verb() || verb.is_lemma(pos::VERB, "行く"))
}

fn contracted_te_surface(token: &Token, follows_content: bool) -> Option<(&'static str, &str)> {
    let kansai_taru = token.lemma.as_ref() == "たる";
    let (voiceless, voiced) = if kansai_taru { TARU_HEADS } else { TE_HEADS };
    let surface = token.surface.as_ref();
    let unvoiced = surface.strip_prefix(voiceless).map(|rest| (TE_HEADS.0, rest));
    if !(kansai_taru || follows_content) {
        return unvoiced;
    }
    unvoiced.or_else(|| surface.strip_prefix(voiced).map(|rest| (TE_HEADS.1, rest)))
}

pub fn expand_contracted_te(function: &[Token], following: &[Token]) -> Option<Vec<Token>> {
    if !function.iter().any(|token| contracted_te_host(token).is_some()) {
        return None;
    }
    if let [te_ka, nai] = function
        && te_ka.surface.as_ref() == "てか"
        && nai.is_lemma(pos::AUX_VERB, "ない")
    {
        return None;
    }
    let mut expanded = Vec::with_capacity(function.len() + 1);
    for (index, token) in function.iter().enumerate() {
        let Some(host) = contracted_te_host(token) else {
            expanded.push(token.clone());
            continue;
        };
        let Some((te_surface, rest)) = contracted_te_surface(token, index == 0 && !quoted_by_te(function[1..].iter().chain(following))) else {
            expanded.push(token.clone());
            continue;
        };
        expanded.push(casual_tail::te_token(te_surface));
        expanded.push(Token {
            surface: format!("{}{rest}", host.verb_head).into(),
            lemma: host.verb_lemma.into(),
            pos: pos!("動詞-非自立可能"),
            conjugation_type: host.verb_type.map_or(token.conjugation_type, CType::of),
            form: token.form,
            ..Token::default()
        });
    }
    Some(expanded)
}

pub fn is_kudasai_mase(token: &Token) -> bool {
    token.is_masu()
        && ((token.surface.as_ref() == "ませ" && token.form.is(JaForm::Imperative))
            || (token.surface.as_ref() == "まし" && token.form.is_plain(JaForm::Continuative)))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FusionHost {
    AfterTe,
    ContractedTe,
    Standalone,
}

pub fn godan_contracted_oku(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "とく") && token.conjugation_type.is(ctype::GODAN_KA)
}

fn is_conditional_fusion(fused: &Token, next: Option<&Token>) -> bool {
    fused.form.fuses_ba()
        || (fused.form == CForm::CONTINUATIVE_FUSION && next.is_some_and(|q| q.is(pos::ADJECTIVE)))
}

fn is_contracted_te_auxiliary(token: &Token) -> bool {
    token.lemma.as_str().starts_with(['て', 'で', 'と', 'ど', 'ち', 'じ'])
}

fn is_potential_chau(token: &Token) -> bool {
    token.conjugation_type.is(ctype::SHIMO_ICHIDAN) && semantic_class::has_sym(token.lemma.sym(), SemClass::ChauContracted)
}

fn fusion_host(fused: &Token, before: Option<&Token>) -> Option<FusionHost> {
    if fused.is_lemma(pos::AUX_VERB, "てく") {
        return Some(FusionHost::ContractedTe);
    }
    if fused.is(pos::VERB) {
        return before.is_some_and(Token::is_te_de).then_some(FusionHost::AfterTe);
    }
    let conjugates_like_ichidan = fused.conjugation_type.is(ctype::AUX_RERU)
        || fused.conjugation_type.is(ctype::AUX_TAI)
        || fused.conjugation_type.is(ctype::SHIMO_ICHIDAN);
    let dialect_honorific = semantic_class::has_exact_lemma(fused, SemClass::YorasuTorasuLemma);
    let contracted =
        is_contracted_te_auxiliary(fused) && !is_potential_chau(fused) && !dialect_honorific;
    (fused.is(pos::AUX_VERB) && (conjugates_like_ichidan || dialect_honorific) && !contracted)
        .then_some(FusionHost::Standalone)
}

fn conditional_row(kana: char) -> Option<char> {
    match kana {
        'き' => Some('け'),
        'ぎ' => Some('げ'),
        'し' => Some('せ'),
        'ち' => Some('て'),
        'に' => Some('ね'),
        'ひ' => Some('へ'),
        'び' => Some('べ'),
        'み' => Some('め'),
        'り' => Some('れ'),
        _ => None,
    }
}

fn unfused_conditional(fused: &Token, host: FusionHost) -> Option<Token> {
    let surface = fused.surface.as_ref();
    let body = surface.strip_suffix("ゃあ").or_else(|| surface.strip_suffix('ゃ'))?;
    let body = if host == FusionHost::ContractedTe { body.strip_prefix('て')? } else { body };
    let mut kana: Vec<char> = body.chars().collect();
    let last = kana.pop()?;
    kana.push(conditional_row(last)?);
    if fused.conjugation_type.is(ctype::AUX_TAI) {
        kana.push('れ');
    }
    let leading: &[char] = if host == FusionHost::ContractedTe { &['い'] } else { &[] };
    let unfused_surface: String = leading.iter().copied().chain(kana).collect();
    Some(Token {
        surface: unfused_surface.into(),
        lemma: if host == FusionHost::ContractedTe { "行く".into() } else { fused.lemma.clone() },
        pos: if host == FusionHost::Standalone { fused.pos } else { pos!("動詞-非自立可能") },
        conjugation_type: fused.conjugation_type,
        form: CForm::CONDITIONAL_GENERAL,
        ..Token::default()
    })
}

fn is_fused_topic_remainder(token: &Token) -> bool {
    token.is_lemma(pos::BINDING_PARTICLE, "は") && token.surface.as_ref() == "ゃ"
}

pub fn te_quote_is_reason(
    input: &ChainInput<'_>,
    previous_token: Option<&Token>,
    after_function: bool,
    say_follows: bool,
) -> bool {
    let adjective = after_function
        && previous_token
            .is_some_and(|t| t.surface.ends_with('く') && (t.is(pos::ADJECTIVE) || t.is(pos::SUFFIX_ADJECTIVAL)));
    let passive = previous_token
        .is_some_and(|t| t.is_passive_aux());
    let host = passive
        || input.content.iter().any(|t| t.lemma.as_ref() == "混乱")
        || input.content.last().is_some_and(|t| {
            t.is(pos::VERB)
                && semantic_class::has_sym(t.lemma.sym(), SemClass::PcTeQuoteIsReason)
        });
    adjective || (host && say_follows)
}

pub fn request_te(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let token = &input.tokens[state.cursor];
    if token.is_te_de() && input.ctx.next.is_final() {
        let rest = &input.tokens[state.cursor + 1..];
        let rest = match rest {
            [na, no]
                if na.is(pos::AUX_VERB)
                    && na.surface.as_ref() == "な"
                    && no.is(pos::PARTICLE)
                    && no.surface.as_ref() == "の"
                    && !input
                        .content
                        .last()
                        .is_some_and(|v| v.is(pos::VERB) && semantic_class::has_sym(v.lemma.sym(), SemClass::PcRequestTe)) =>
            {
                &rest[2..]
            }
            _ => rest,
        };
        if only_request_trailing(rest) {
            let label = role::bare_end_site(input, role::REQUEST_SITES)?;
            return Some(Proposal::Done(
                state.stem.clone(),
                state
                    .inflection(role::plain_ending(label.role)?, label.rule_id)
                    .with_role(label.inflection_role),
                vec![Note::new(state.cursor, input.tokens.len(), label.note)],
            ));
        }
    }
    None
}
