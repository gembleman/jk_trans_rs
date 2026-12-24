use crate::semantic_class::{self, SemClass};
use crate::conjugate::PredKind;
use crate::transfer::grammar::nominal_chain::likens_to_range;
use crate::transfer::lexicon::is_kanji_char;
use crate::token::{is_sugi_shape_noun, pos, CopulaForm, PosClass};
use crate::ja_form::JaForm;
use crate::transfer::rule_log::SpanSite;
use super::*;

pub fn nominal_hearsay_sou_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    let copula = span_tokens(tokens, hearsay_copula_span(first)?);
    let is_da = |token: &Token| token.is_copula(CopulaForm::Plain);
    let hostless = first.kind == BunsetsuKind::Independent;
    let accepted = match copula {
        [only] => is_da(only),
        _ if negated_copula_len(copula) == Some(copula.len()) => {
            !hostless && !span_tokens(tokens, &first.content).last().is_some_and(Token::is_formal_noun)
        }
        [datt, ta] if datt.is_copula(CopulaForm::PlainPast) => {
            ta.is_ta_aux()
                && (ta.form.is(JaForm::Terminal) || ta.form.is(JaForm::Adnominal))
        }
        [na, no, da] => {
            na.is_da_aux()
                && na.surface.as_ref() == "な"
                && no.is_explanatory_no()
                && is_da(da)
        }
        [no, da] => hostless && no.is_explanatory_no() && is_da(da),
        _ => false,
    };
    if !accepted || (hostless && !at_sentence_start_or_after_symbol(tokens, first.span.start)) {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    only_token(tokens, &second.content)?
        .is_lemma(pos::NOUN_AUX_STEM, "そう-伝聞")
        .then_some(2)
}

pub fn negated_copula_len(tail: &[Token]) -> Option<usize> {
    let denies = |nai: &Token| {
        nai.is_nai_adjective()
            && (nai.form.is(JaForm::Terminal) || nai.form.is(JaForm::Adnominal))
    };
    match tail {
        [ja, nai, ..] if ja.is_da_aux() && denies(nai) => Some(2),
        [de, wa, nai, ..]
            if de.is_de_copula_or_case()
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                && denies(nai) =>
        {
            Some(3)
        }
        _ => None,
    }
}

fn hearsay_copula_span(first: &Bunsetsu) -> Option<&NormalizedSpan> {
    if first.kind != BunsetsuKind::Independent {
        return Some(&first.function);
    }
    (first.rule_id == SegRule::OrphanFunction).then_some(&first.span)
}

fn at_sentence_start_or_after_symbol(tokens: &[Token], at: usize) -> bool {
    at == 0 || is_mark_punctuation(&tokens[at - 1])
}

fn is_resemblance_you(token: &Token) -> bool {
    token.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
}

fn permission_lead_and_de<'a>(
    tokens: &'a [Token],
    function: &NormalizedSpan,
) -> Option<(PermissionLead, &'a Token)> {
    match span_tokens(tokens, function) {
        [only] => Some((PermissionLead::Bare, only)),
        [_, only] => Some((permission_lead(tokens, function.start)?, only)),
        [no, you, only] if no.is_no_case_particle() && is_resemblance_you(you) => {
            Some((PermissionLead::Resemblance, only))
        }
        _ => None,
    }
}

pub fn nominal_permission_de_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    if first.content.is_empty() || first.rule_id == SegRule::DemonstrativeNo {
        return None;
    }
    let first_content = span_tokens(tokens, &first.content);
    let shaped_by_suffix =
        first_content.last().is_some_and(|token| token.is(pos::SUFFIX_ADJECTIVAL_NOUN));
    if first_content.iter().any(|token| token.lemma.as_ref() == "通り")
        || first_content.last().is_some_and(|token| token.lemma.as_ref() == "侭")
        || (first_content.last().is_some_and(|token| token.lemma.as_ref() == "放し")
            && first_content.iter().any(|token| token.is(pos::AUX_VERB)))
    {
        return None;
    }
    if at > 0 {
        let prev = &segments[at - 1];
        if prev.span.end == first.span.start && prev.kind == BunsetsuKind::Independent {
            let prev_content = span_tokens(tokens, &prev.content);
            if let [only] = prev_content
                && only.is(pos::ADNOMINAL)
                && only.is_deictic_adnominal_surface()
            {
                return None;
            }
        }
    }
    let (lead, only) = permission_lead_and_de(tokens, &first.function)?;
    let is_de_particle = only.is_surface(pos::CASE_PARTICLE, "で");
    let is_de_copula = only.is_de_copula();
    if !(is_de_particle || is_de_copula) {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    second
        .content(tokens)
        .first()
        .filter(|token| !(shaped_by_suffix && token.form.is(JaForm::Adnominal)))
        .is_some_and(|token| {
            (token.has_permission_lemma()
                && (!lead.needs_clause_end() || token.form.function.ends_clause()))
                || closes_conditional_permission(tokens, second.content.start)
        })
        .then_some(2)
}

pub fn nominal_obligation_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    if first.content.is_empty() {
        return None;
    }
    let [de, trigger @ ..] = span_tokens(tokens, &first.function) else {
        return None;
    };
    if !(de.is_da_aux() && semantic_class::has_sym(de.surface.sym(), SemClass::DeJaSurface)) {
        return None;
    }
    let whole_trigger = Some(trigger.len());
    if obligation_trigger_len(trigger, Some(de)) != whole_trigger
        && obligation2_trigger_len(trigger, Some(de)) != whole_trigger
    {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    let [nara] = second.content(tokens) else {
        return None;
    };
    ((nara.lemma.as_ref() == "成る"
        || is_ikeru_or_naru(nara, IkaForm::Accept)
        || is_retagged_ikenai(nara))
        && second
            .function(tokens)
            .first()
            .is_some_and(|token| {
                token.is(pos::AUX_VERB) && (is_negation_lemma(token) || token.is_masu())
            }))
    .then_some(2)
}

pub fn chigai_nai_merge_len(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> Option<usize> {
    let first = &segments[at];
    if at == 0 || !first.function.is_empty() || first.content.is_empty() {
        return None;
    }
    let before = tokens.get(segments[at - 1].span.end.checked_sub(1)?)?;
    let chigai = only_token(tokens, &first.content)?;
    let is_chigai = chigai.is_lemma(pos::NOUN_COMMON_GENERAL, "違い")
        || chigai.is_lemma(pos::NOUN_SURU_CAPABLE, "相違");
    if !before.is_ni_case_or_copula() || !is_chigai {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    let head = only_token(tokens, &second.content)?;
    (head.is_nai_adjective()
        || (head.is_lemma(pos::VERB_NON_INDEPENDENT, "有る") && head.surface.as_ref() == "あり"))
    .then_some(2)
}

pub fn sugi_nominal_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    if !span_tokens(tokens, &first.function).is_empty() {
        return None;
    }
    let first_content = span_tokens(tokens, &first.content);
    if !sugi_nominal_host(first_content) {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Independent)?;
    let sugi = only_token(tokens, &second.content)?;
    if !sugi.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "過ぎ") {
        return None;
    }
    let legacy_host = matches!(
        first_content,
        [only] if (only.is(pos::VERB) && only.form.is_stem_continuative())
            || (only.is(pos::ADJECTIVE) && only.form.is_plain(JaForm::Stem))
            || only.is(pos::ADJECTIVAL_NOUN)
            || only.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
    ) || matches!(
        first_content,
        [noun, shi] if noun.is(pos::NOUN)
            && shi.is(pos::VERB)
            && shi.lemma.as_ref() == "為る"
            && shi.form.is_plain(JaForm::Continuative)
    );
    let typed_desu = span_tokens(tokens, &second.function)
        .first()
        .is_some_and(|token| {
            token.is_copula(CopulaForm::Polite)
                && token.form.is(JaForm::Terminal)
        });
    (legacy_host || typed_desu).then_some(2)
}

fn sugi_nominal_host(content: &[Token]) -> bool {
    if matches!(
        content,
        [noun, shi] if noun.is(pos::NOUN)
            && shi.is(pos::VERB)
            && shi.lemma.as_ref() == "為る"
            && shi.form.is_plain(JaForm::Continuative)
    ) {
        return true;
    }
    if let [only] = content {
        return (only.is(pos::VERB) && only.form.is_stem_continuative())
            || (only.is(pos::ADJECTIVE) && only.form.is_plain(JaForm::Stem))
            || only.is(pos::ADJECTIVAL_NOUN)
            || is_sugi_shape_noun(only)
            || is_sugi_negative_stem(only);
    }
    content.len() <= 4
        && content.last().is_some_and(is_sugi_shape_noun)
        && content[..content.len() - 1]
            .iter()
            .all(|token| token.is(pos::NOUN_COMMON))
}

fn is_sugi_negative_stem(token: &Token) -> bool {
    (token.is_nai())
        && token.form.is_plain(JaForm::Stem)
}

const HADA_ADJECTIVE_STEM_SUFFIX: &str = "하";

fn is_hada_root_noun(dictionary: &Dictionary, head: &Token) -> bool {
    head.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
        && peek_content_word(dictionary, head)
            .zip(adjective_naru_stem(dictionary, std::slice::from_ref(head), true))
            .is_some_and(|(noun, stem)| {
                stem.text.strip_suffix(HADA_ADJECTIVE_STEM_SUFFIX) == Some(noun.korean)
            })
}

pub fn adj_naru_rule(
    tokens: &[Token],
    first: &Bunsetsu,
    second: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<SegRule> {
    if second.kind != BunsetsuKind::Predicate || first.merged_from.is_some() {
        return None;
    }
    let (follow, excess_tail) = match span_tokens(tokens, &second.content) {
        [only] => (only, false),
        [head, sugi] if sugi.is_sugi_aux_verb() => (head, true),
        _ => return None,
    };
    if !follow.is(pos::VERB) {
        return None;
    }
    let follow_kind = match follow.lemma.as_ref() {
        "成る" => SegRule::AdjNaru,
        "有る" if matches!(
            span_tokens(tokens, &second.function),
            [mase, n, ..] if mase.is_masu() && n.is_lemma(pos::AUX_VERB, "ず")
        ) =>
        {
            SegRule::AdjAri
        }
        "有る" if matches!(
            span_tokens(tokens, &second.function),
            [tai, ..] if tai.is_lemma(pos::AUX_VERB, "たい")
        ) =>
        {
            SegRule::AdjNaru
        }
        "見える" => SegRule::AdjMieru,
        "無くなる" => SegRule::SuffixNaku,
        _ => return None,
    };
    if excess_tail && follow_kind != SegRule::AdjNaru {
        return None;
    }
    if first.kind == BunsetsuKind::Nominal
        && let Some(suffix) = only_token(tokens, &first.function)
        && suffix.is(pos::SUFFIX_ADJECTIVAL)
        && suffix.form.is_plain(JaForm::Continuative)
    {
        let rule = if follow_kind == SegRule::AdjNaru { SegRule::SuffixNaru } else { follow_kind };
        return suffix_adjective_stem(dictionary, span_tokens(tokens, &first.content), suffix)
            .map(|_| rule);
    }
    if follow_kind == SegRule::SuffixNaku {
        return None;
    }
    let head = only_token(tokens, &first.content)?;
    let rule = match first.kind {
        BunsetsuKind::Predicate => {
            if !first.function.is_empty()
                || !head.is(pos::ADJECTIVE)
                || !head.form.is_plain(JaForm::Continuative)
                || !head.surface.ends_with('く')
                || head.lemma_untagged() == "無い"
                || semantic_class::has_sym(head.surface.sym(), SemClass::UmakuAdverbSurface)
                || (follow_kind == SegRule::AdjMieru && head.lemma.as_ref() == "良い")
            {
                return None;
            }
            follow_kind
        }
        _ if follow_kind != SegRule::AdjNaru => return None,
        BunsetsuKind::Nominal => {
            if !(head.is(pos::ADJECTIVAL_NOUN_LIKE) || is_hada_root_noun(dictionary, head))
                || head.is_deictic_adnominal_surface()
            {
                return None;
            }
            let ni = only_token(tokens, &first.function)?;
            if !(ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI) {
                return None;
            }
            SegRule::ShapedNaru
        }
        _ => return None,
    };
    adjective_naru_stem(dictionary, span_tokens(tokens, &first.content), rule == SegRule::ShapedNaru)
        .filter(|stem| rule == SegRule::AdjNaru || stem.kind != PredKind::Action)
        .map(|_| rule)
}

fn follow_inner(
    span: &NormalizedSpan,
    first: &Bunsetsu,
    second: &Bunsetsu,
) -> Option<Box<ConstructionMatch>> {
    let first_inheritable = first
        .construction
        .as_ref()
        .is_some_and(|record| record.find(&|matched| matched.is_inheritable()).is_some());
    match &second.construction {
        Some(record) if !first_inheritable => Some(Box::new(record.clone())),
        _ => inherit_construction(span, &[first, second]).map(Box::new),
    }
}

fn adj_follow_op(
    rule_id: SegRule,
    first_kind: BunsetsuKind,
    second_rule: SegRule,
) -> ConstructionOp {
    let suffix_or_adj = match first_kind {
        BunsetsuKind::Nominal => AdjSource::Suffix,
        _ => AdjSource::Adjective,
    };
    let (source, follow) = match rule_id {
        SegRule::AdjNaru => (AdjSource::Adjective, AdjFollowKind::Naru),
        SegRule::ShapedNaru => (AdjSource::Shaped, AdjFollowKind::Naru),
        SegRule::SuffixNaru => (AdjSource::Suffix, AdjFollowKind::Naru),
        SegRule::AdjAri => (suffix_or_adj, AdjFollowKind::Ari),
        SegRule::AdjMieru => (suffix_or_adj, AdjFollowKind::Mieru),
        _ => (AdjSource::Suffix, AdjFollowKind::NakuNaru),
    };
    ConstructionOp::AdjFollow { source, follow, second_rule }
}

struct AdjFollowMerge {
    op: ConstructionOp,
    rule_id: SegRule,
}

fn adj_follow_merge(
    tokens: &[Token],
    first: &Bunsetsu,
    second: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<AdjFollowMerge> {
    if let Some(rule_id) = adj_naru_rule(tokens, first, second, dictionary) {
        let op = adj_follow_op(rule_id, first.kind, second.rule_id);
        return Some(AdjFollowMerge { op, rule_id });
    }
    let form = ppanashi_ni_suru_form(tokens, first, second, dictionary)?;
    let op = ConstructionOp::PpanashiNiSuru { form, second_rule: second.rule_id };
    Some(AdjFollowMerge { op, rule_id: SegRule::PpanashiNiSuru })
}

fn merge_adj_follow(first: Bunsetsu, second: Bunsetsu, follow: AdjFollowMerge) -> Bunsetsu {
    let accepted = first.accepted_in(&first.content, CarrySite::AdjFollow);
    let span = NormalizedSpan::new(first.span.start, second.span.end);
    let construction = Some(ConstructionMatch {
        len: 2,
        tail: second.content.clone(),
        op: follow.op,
        inner: follow_inner(&span, &first, &second),
    });
    Bunsetsu {
        span,
        content: first.content.clone(),
        function: NormalizedSpan::new(first.content.end, second.span.end),
        kind: BunsetsuKind::Predicate,
        content_kind: BunsetsuKind::Predicate,
        rule_id: follow.rule_id,
        merged_from: Some(vec![first, second]),
        construction,
        frame_match: None,
        absorbs: None,
        accepted,
    }
}

pub fn follow_over_first_piece(
    tokens: &[Token],
    segment: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<Vec<Bunsetsu>> {
    if !segment.construction.as_ref().is_some_and(ConstructionMatch::is_predicate_follow) {
        return None;
    }
    let Some([first, second]) = segment.merged_from.as_deref() else {
        return None;
    };
    let Some([head, rest @ ..]) = second.merged_from.as_deref() else {
        return None;
    };
    let follow = adj_follow_merge(tokens, first, head, dictionary)?;
    let mut pieces = vec![merge_adj_follow(first.clone(), head.clone(), follow)];
    pieces.extend(rest.iter().cloned());
    Some(pieces)
}

fn adj_naru_pass_applies(
    tokens: &[Token],
    segments: &[Bunsetsu],
    origins: Origins,
    dictionary: &Dictionary,
) -> bool {
    segments.windows(2).any(|pair| {
        let [first, segment] = pair else {
            return false;
        };
        !origins.gap_before(first.span.end)
            && (adj_follow_merge(tokens, first, segment, dictionary).is_some()
                || suffix_noun_applies(tokens, first, segment, dictionary))
    })
}

pub fn merge_adj_naru(
    tokens: &[Token],
    segments: Vec<Bunsetsu>,
    origins: Origins,
    dictionary: &Dictionary,
) -> Vec<Bunsetsu> {
    if !adj_naru_pass_applies(tokens, &segments, origins, dictionary) {
        return segments;
    }
    let mut result: Vec<Bunsetsu> = Vec::with_capacity(segments.len());
    for segment in segments {
        if let Some(first) = result.last()
            && !origins.gap_before(first.span.end)
            && let Some(follow) = adj_follow_merge(tokens, first, &segment, dictionary)
        {
            let first = result.pop().expect("last() was Some");
            result.push(merge_adj_follow(first, segment, follow));
            continue;
        }
        if let Some(first) = result.last()
            && !origins.gap_before(first.span.end)
            && suffix_noun_applies(tokens, first, &segment, dictionary)
        {
            let first = result.pop().expect("last() was Some");
            let span = NormalizedSpan::new(first.span.start, segment.span.end);
            let construction = Some(ConstructionMatch {
                len: 2,
                tail: first.function.clone(),
                op: ConstructionOp::SuffixNoun,
                inner: inherit_construction(&span, &[&first, &segment]).map(Box::new),
            });
            let content = NormalizedSpan::new(first.content.start, segment.content.end);
            let accepted = first.accepted_in(&content, CarrySite::SuffixNoun);
            result.push(Bunsetsu {
                span,
                content,
                function: segment.function.clone(),
                kind: BunsetsuKind::Nominal,
                content_kind: BunsetsuKind::Nominal,
                rule_id: SegRule::SuffixNoun,
                merged_from: Some(vec![first, segment]),
                construction,
                frame_match: None,
                absorbs: None,
                accepted,
            });
            continue;
        }
        result.push(segment);
    }
    result
}

pub fn ppanashi_ni_suru_form(
    tokens: &[Token],
    first: &Bunsetsu,
    second: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<PpanashiForm> {
    if !matches!(first.own_op(), Some(ConstructionOp::Derived(_)))
        || first.merged_from.is_some()
        || second.kind != BunsetsuKind::Predicate
        || second.merged_from.is_some()
    {
        return None;
    }
    let ni = only_token(tokens, &first.function)?;
    let suru = only_token(tokens, &second.content)?;
    if !(ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI && suru.is_suru_verb()) {
        return None;
    }
    let content = span_tokens(tokens, &first.content);
    let (_, form) =
        ppanashi_text(dictionary, content, first.accepted.as_ref(), SpanSite::UNLOCATED)?;
    form.is_transitive_chae().then_some(form)
}

pub fn suffix_noun_applies(
    tokens: &[Token],
    first: &Bunsetsu,
    second: &Bunsetsu,
    dictionary: &Dictionary,
) -> bool {
    if first.merged_from.is_some() || second.kind != BunsetsuKind::Nominal || second.merged_from.is_some() {
        return false;
    }
    let (voice, suffix) = match span_tokens(tokens, &first.function) {
        [suffix] => (None, suffix),
        [voice, suffix] if is_voice_renyou_aux(voice) => (Some(voice), suffix),
        _ => return false,
    };
    let Some(sa) = only_token(tokens, &second.content) else {
        return false;
    };
    let easy_hard = first.kind == BunsetsuKind::Predicate && is_easy_hard_stem(suffix);
    let negation = first.kind == BunsetsuKind::Predicate && is_negation_stem(suffix);
    let rashii = voice.is_none()
        && first.kind == BunsetsuKind::Nominal
        && suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい")
        && suffix.form.is(JaForm::Stem);
    (easy_hard || negation || rashii)
        && sa.is_surface(pos::SUFFIX_NOMINAL, "さ")
        && suffix_noun_korean(
            dictionary,
            &tokens[first.content.start..first.function.end - 1],
            suffix,
        )
        .is_some()
}

fn is_negation_stem(token: &Token) -> bool {
    token.is_nai() && token.form.is_plain(JaForm::Stem)
}

fn is_voice_renyou_aux(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        && token.has_voice_lemma()
        && token.form.is_plain(JaForm::Continuative)
}

pub fn adj_elongation_merge_len(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> Option<usize> {
    let first = &segments[at];
    if !first.function.is_empty() || first.content.is_empty() {
        return None;
    }
    let head = &tokens[first.content.end - 1];
    if !head.is(pos::ADJECTIVE) {
        return None;
    }
    let is_stem = head.form.is(JaForm::Stem);
    let ends_with_i = (head.form.is(JaForm::Adnominal)
        || head.form.is(JaForm::Terminal))
        && head.surface.ends_with('い');
    if !(is_stem || ends_with_i) {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    let elongation = only_token(tokens, &second.content)?;
    if !crate::transfer::construction::is_adj_elongation_token(elongation) {
        return None;
    }
    let plain_i = elongation.surface.chars().all(|c| c == 'い');
    if ends_with_i
        && plain_i
        && span_tokens(tokens, &second.function).is_empty()
        && segments
            .get(at + 2)
            .is_some_and(|after| after.kind == BunsetsuKind::Nominal && !after.content.is_empty())
    {
        return None;
    }
    Some(2)
}

pub fn demonstrative_you_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    let first_content = span_tokens(tokens, &first.content);
    let [demonstrative] = first_content else {
        return None;
    };
    if !(demonstrative.is(pos::ADNOMINAL)
        && semantic_class::has_exact_lemma(demonstrative, SemClass::DemonstrativeAdnominalLemma))
    {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    if !only_token(tokens, &second.content)?.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様") {
        return None;
    }
    let second_function = span_tokens(tokens, &second.function);
    let is_na_or_ni = match second_function {
        [only] => {
            only.is_da_aux()
                && (only.form.is_plain(JaForm::Adnominal) || only.form == CForm::CONTINUATIVE_NI)
        }
        [ni, particle] => {
            ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI && particle.is_soft_final_particle()
        }
        _ => false,
    };
    is_na_or_ni.then_some(2)
}

pub fn demonstrative_iu_korean(token: &Token) -> Option<&'static str> {
    Demonstrative::from_iu_token(token).map(Demonstrative::iu_korean)
}

pub fn demonstrative_iu_end(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> Option<usize> {
    let first = &segments[at];
    let [adverb] = span_tokens(tokens, &first.content) else {
        return None;
    };
    if !first.function.is_empty() || !adverb.is(pos::ADVERB) || demonstrative_iu_korean(adverb).is_none()
    {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Predicate)?;
    let verb = only_token(tokens, &second.content)?;
    if !(verb.is(pos::VERB) && verb.lemma.as_ref() == "言う") {
        return None;
    }
    let function_start = second.function.start;
    match verb.form {
        CForm::ADNOMINAL_GENERAL => Some(function_start),
        CForm::CONTINUATIVE_SOKUONBIN => {
            let ta = tokens.get(function_start).filter(|_| function_start < second.function.end)?;
            (ta.is_ta_aux() && ta.form.is_plain(JaForm::Adnominal))
                .then_some(function_start + 1)
        }
        _ => None,
    }
}

pub fn demonstrative_iu_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let end = demonstrative_iu_end(tokens, segments, at)?;
    if end != segments[at + 1].span.end {
        return None;
    }
    if segments.get(at + 2).is_some() && comma_then_nominal(tokens, segments, at + 2) {
        return Some(2);
    }
    let next = tokens[end..].iter().find(|token| !token.is_vacant())?;
    let noun_like = ((next.is(pos::NOUN) || next.is(pos::PRONOUN) || next.is(pos::PREFIX) || next.is(pos::ADJECTIVAL_NOUN))
        && !next.is(pos::NOUN_AUX_STEM)
        && !next.is(pos::ADJECTIVAL_NOUN_AUX_STEM))
        || (next.is(pos::ADJECTIVE_GENERAL) && next.form.is_plain(JaForm::Adnominal));
    let opens_modifier = next.is(IU_MODIFIER_OPENERS) && is_kana_iu(tokens, segments, at);
    (noun_like || opens_modifier).then_some(2)
}

const IU_MODIFIER_OPENERS: PosClass = pos::VERB
    .union(pos::ADJECTIVE)
    .union(pos::ADVERB)
    .union(pos::ADNOMINAL)
    .union(pos::INTERJECTION);

fn is_kana_iu(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    only_token(tokens, &segments[at + 1].content)
        .is_some_and(|verb| !verb.surface.chars().any(is_kanji_char))
}

pub fn demonstrative_iu_no_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let end = demonstrative_iu_end(tokens, segments, at)?;
    let next = tokens.get(end)?;
    let genitive_as_nominalizer = next.is_surface(pos::CASE_PARTICLE, "の")
        && tokens
            .get(end + 1)
            .is_none_or(|after| {
                after.is(pos::SUPPLEMENTARY_SYMBOL)
                    || after.is(pos::PARTICLE)
                    || after.is(pos::AUX_VERB)
                    || slotted_bars(after, BoundaryPurpose::PhraseEnd)
            });
    (next.is(pos::NOMINALIZING_PARTICLE) || genitive_as_nominalizer).then_some(2)
}

pub fn demonstrative_adnominal_no_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    let demonstrative = only_token(tokens, &first.content)?;
    if !(demonstrative.is(pos::ADNOMINAL) && demonstrative_iu_korean(demonstrative).is_some()) {
        return None;
    }
    span_tokens(tokens, &first.function)
        .first()
        .is_some_and(|token| token.is(pos::NOMINALIZING_PARTICLE))
        .then_some(1)
}

pub fn resemblance_no_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    let first_function = span_tokens(tokens, &first.function);
    if !matches!(first_function, [only] if only.is_no_case_particle()) {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    is_resemblance_you(only_token(tokens, &second.content)?).then_some(2)
}

pub fn resemblance_mitai_merge_len(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
) -> Option<usize> {
    let first = &segments[at];
    let first_function = span_tokens(tokens, &first.function);
    let ranged = first_function.len() == 1 && likens_to_range(tokens, first.function.end);
    if !first_function.is_empty() && !ranged {
        return None;
    }
    let first_content = span_tokens(tokens, &first.content);
    if let [only] = first_content
        && (only.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
            || semantic_class::has_sym(only.lemma.sym(), SemClass::GuessedMeasureWord))
    {
        return None;
    }
    let second = seg_at(segments, at + 1, BunsetsuKind::Nominal)?;
    only_token(tokens, &second.content)?
        .is_mitai_stem()
        .then_some(2)
}

pub fn demonstrative_you_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = demonstrative_you_merge_len(tokens, segments, at)?;
    let demonstrative =
        Demonstrative::from_you_lemma(only_token(tokens, &segments[at].content)?.lemma.as_ref())?;
    let adnominal = span_tokens(tokens, &segments[at + 1].function).first()?.form.is_plain(JaForm::Adnominal);
    let tail = NormalizedSpan::new(segments[at].span.start, segments[at + 1].span.end);
    let op = ConstructionOp::DemonstrativeYou { demonstrative, adnominal };
    Some(FoundMerge::own(len, tail, op))
}

pub fn demonstrative_iu_no_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = demonstrative_iu_no_merge_len(tokens, segments, at)?;
    demonstrative_no_match(tokens, &segments[at], len)
}

pub fn demonstrative_adnominal_no_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = demonstrative_adnominal_no_merge_len(tokens, segments, at)?;
    demonstrative_no_match(tokens, &segments[at], len)
}

fn demonstrative_no_match(
    tokens: &[Token],
    first: &Bunsetsu,
    len: usize,
) -> Option<FoundMerge> {
    let demonstrative = Demonstrative::from_iu_token(tokens.get(first.content.start)?)?;
    let tail = NormalizedSpan::new(first.content.start, first.content.start + 1);
    let op = ConstructionOp::DemonstrativeNo { demonstrative };
    Some(FoundMerge::own(len, tail, op))
}

pub fn resemblance_no_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = resemblance_no_merge_len(tokens, segments, at)?;
    let tail = NormalizedSpan::new(segments[at].function.start, segments[at + 1].content.end);
    let op = ConstructionOp::Resemblance { kind: ResemblanceKind::NoYou };
    Some(FoundMerge::own(len, tail, op))
}

pub fn resemblance_mitai_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = resemblance_mitai_merge_len(tokens, segments, at)?;
    let op = ConstructionOp::Resemblance { kind: ResemblanceKind::Mitai };
    Some(FoundMerge::own(len, segments[at + 1].content.clone(), op))
}

pub fn nominal_hearsay_sou_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = nominal_hearsay_sou_merge_len(tokens, segments, at)?;
    let copula_start = hearsay_copula_span(&segments[at])?.start;
    let tail = NormalizedSpan::new(copula_start, segments[at + 1].content.end);
    Some(FoundMerge::own(len, tail, ConstructionOp::HearsaySou))
}

pub fn nominal_permission_de_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = nominal_permission_de_merge_len(tokens, segments, at)?;
    let (first, second) = (&segments[at], &segments[at + 1]);
    let head = &tokens[second.content.start];
    let verb = if head.is(pos::ADJECTIVE) { PermissionVerb::Yoi } else { PermissionVerb::Kamau };
    let (lead, _) = permission_lead_and_de(tokens, &first.function)?;
    let tail = NormalizedSpan::new(first.function.end - 1, second.content.start + 1);
    let op = ConstructionOp::PermissionDe { verb, lead };
    Some(FoundMerge::own(len, tail, op))
}

pub fn nominal_obligation_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = nominal_obligation_merge_len(tokens, segments, at)?;
    let second = &segments[at + 1];
    let polite_masen = tokens[second.function.start].is_masu();
    let tail = NormalizedSpan::new(second.content.start, second.function.start + 1);
    let op = ConstructionOp::ObligationNominal { polite_masen };
    Some(FoundMerge::own(len, tail, op))
}

pub fn chigai_nai_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = chigai_nai_merge_len(tokens, segments, at)?;
    let second = &segments[at + 1];
    let ari = tokens[second.content.start].surface.as_ref() == "あり";
    let op = ConstructionOp::ChigaiNai { ari };
    Some(FoundMerge::own(len, second.content.clone(), op))
}

pub fn is_tari_light_verb(tokens: &[Token], index: usize) -> bool {
    index >= 2
        && tokens[index].is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        && tokens[index - 1].is_surface(pos::CASE_PARTICLE, "と")
        && tokens[index - 2].is(pos::ADJECTIVAL_NOUN_TARI)
}

pub fn sugi_nominal_merge_match(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    _: Origins,
) -> Option<FoundMerge> {
    let len = sugi_nominal_merge_len(tokens, segments, at)?;
    let (first, second) = (&segments[at], &segments[at + 1]);
    let verb_origin = span_tokens(tokens, &first.content).iter().any(|token| token.is(pos::VERB))
        && !is_tari_light_verb(tokens, first.content.start);
    let op = ConstructionOp::SugiNominal { verb_origin };
    Some(FoundMerge::own(len, second.content.clone(), op))
}

pub fn merge_crosses_gap(
    segments: &[Bunsetsu],
    at: usize,
    span_count: usize,
    origins: Origins,
) -> bool {
    (at..at + span_count - 1).any(|index| origins.gap_before(segments[index].span.end))
}

pub fn is_toiu_iu_head(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .content(tokens)
        .last()
        .is_some_and(|token| token.lemma.as_ref() == "言う")
        && segment
            .content
            .start
            .checked_sub(1)
            .and_then(|index| tokens.get(index))
            .is_some_and(|token| {
                token.is(pos::PARTICLE) && semantic_class::has_sym(token.surface.sym(), SemClass::ToTteSurface)
            })
}

pub fn seg_at(segments: &[Bunsetsu], index: usize, kind: BunsetsuKind) -> Option<&Bunsetsu> {
    segments.get(index).filter(|segment| segment.kind == kind)
}

pub fn only_token<'t>(tokens: &'t [Token], span: &NormalizedSpan) -> Option<&'t Token> {
    match span_tokens(tokens, span) {
        [only] => Some(only),
        _ => None,
    }
}
