use crate::token::{joined_surface, pos};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::semantic_class::{self, SemClass};
use crate::transfer::context::punct::{is_comma_surface, is_sentence_end_surface};

#[derive(Clone, Copy)]
struct MarkRun {
    index: usize,
    len: usize,
    single_comma: bool,
}

struct BrokenTail {
    run: MarkRun,
    start: usize,
    end: usize,
    text: String,
    stretched: bool,
    host_ok: bool,
    start_ok: bool,
    extra_ok: bool,
    wide_raw: bool,
    new_ja_host: bool,
}

impl BrokenTail {
    fn plain_shape(&self) -> bool {
        self.host_ok && self.start_ok
    }

    fn tail_len(&self) -> usize {
        self.end - self.start
    }
}

struct MergedTail {
    word_follows: bool,
    keep_marks: bool,
    noun_janai_tail: bool,
    datta_tail: bool,
}

pub fn merge_broken_copula_marks(tokens: &mut SlottedTokens, document: &NormalizedDocument, dictionary: &Dictionary) {
    let mut index = 1;
    let mut run_end = 0;
    while index + 1 < tokens.len() {
        let Some(run) = mark_run_at(tokens, document, index, &mut run_end) else {
            index += 1;
            continue;
        };
        let Some(tail) = analyze_broken_tail(tokens, document, dictionary, run) else {
            index += 1;
            continue;
        };
        if consume_split_tail(tokens, &tail) {
            index = tail.end;
        } else {
            index = merge_broken_tail(tokens, document, dictionary, &tail);
        }
        run_end = 0;
    }
}

fn is_run_mark(token: &Token) -> bool {
    token.is(pos::COMMA) && is_comma_surface(token.surface.as_ref()) || is_break_mark_token(token)
}

fn mark_run_at(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    index: usize,
    run_end: &mut usize,
) -> Option<MarkRun> {
    let comma = &tokens[index];
    if !is_run_mark(comma) {
        return None;
    }
    if *run_end <= index {
        let candidates_end = (tokens.len() - 1).max(index + 1);
        *run_end = tokens.joined_run_end(document, index, candidates_end, is_run_mark);
    }
    let len = *run_end - index;
    let single_comma = len == 1 && !is_break_mark_token(comma);
    Some(MarkRun { index, len, single_comma })
}

fn is_nominal_form(host: &Token) -> bool {
    (host.is(pos::VERB) || host.is(pos::ADJECTIVE) || host.is(pos::AUX_VERB))
        && (host.form.is(JaForm::Continuative) || host.form.is(JaForm::Stem))
        && host.form != CForm::CONTINUATIVE_FUSION
}

fn is_word_host(host: &Token) -> bool {
    host.is(pos::VERB)
        || host.is(pos::ADJECTIVE)
        || host.is(pos::ADJECTIVAL_NOUN)
        || host.is(pos::SUFFIX_ADJECTIVAL_NOUN)
        || (host.is(pos::AUX_VERB)
            && (!host.has_da_or_desu_lemma() || host.surface.as_ref() == "じゃ"))
        || (host.is(pos::CASE_PARTICLE) && host.surface.as_ref() == "じゃ")
        || is_sou_adverb(host)
}

fn particle_host_accepts_tail(tokens: &SlottedTokens, run: MarkRun) -> bool {
    let MarkRun { index, single_comma, .. } = run;
    match tokens[index - 1].surface.as_ref() {
        "も" => {
            index >= 3
                && tokens[index - 2].surface.as_ref() == "か"
                && is_predicate_word(&tokens[index - 3])
        }
        "の" => !single_comma && index >= 2 && is_predicate_word(&tokens[index - 2]),
        _ => false,
    }
}

fn host_accepts_tail(tokens: &SlottedTokens, run: MarkRun) -> bool {
    let host = &tokens[run.index - 1];
    !host.is_vacant()
        && !is_nominal_form(host)
        && (is_word_host(host)
            || (host.is(pos::PARTICLE) && particle_host_accepts_tail(tokens, run)))
}

fn is_broken_tail_piece(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        || token.is(pos::PARTICLE)
        || (token.is(pos::ADJECTIVE)
            && semantic_class::has_untagged(&token.lemma, SemClass::NonexistenceAdjective))
}

fn is_stretch_token(token: &Token) -> bool {
    !token.is_vacant() && token.surface.chars().all(is_stretch_char)
}

fn broken_tail_end(tokens: &SlottedTokens, document: &NormalizedDocument, start: usize) -> usize {
    let mut end = start;
    loop {
        end = tokens.joined_run_end(document, end - 1, tokens.len(), is_broken_tail_piece);
        if end > start + 1
            && tokens[end - 1].surface.as_ref() == "も"
            && tokens[end - 2].surface.as_ref() == "か"
            && tokens.get(end).is_some_and(|shire| shire.is(pos::VERB) && shire.lemma.as_ref() == "知れる")
            && !tokens.gap_before(document, end)
        {
            end += 1;
            continue;
        }
        return end;
    }
}

fn broken_tail_text(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    start: usize,
    end: usize,
) -> (String, bool) {
    let tail_raw = joined_surface(&tokens[start..end]);
    let tail_text: String = tail_raw.trim_end_matches(is_stretch_char).to_owned();
    let stretched = tail_text.len() != tail_raw.len()
        || tokens
            .get(end)
            .is_some_and(|next| !tokens.gap_before(document, end) && is_stretch_token(next));
    (tail_text, stretched)
}

fn extra_context_ok(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    index: usize,
    start: usize,
    end: usize,
    tail_text: &str,
) -> bool {
    !tokens.gap_before(document, index)
        && !tokens.gap_before(document, start)
        && !tokens[end..]
            .iter()
            .find(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
            .is_some_and(|after| {
                (tail_text == "な"
                    && semantic_class::has_sym(after.surface.sym(), SemClass::RepairIKuSurface))
                    || ((after.is(pos::PARTICLE) || after.is(pos::AUX_VERB))
                        && !(semantic_class::has(tail_text, SemClass::ParticleBakariSurface)
                            && semantic_class::has_sym(
                                after.surface.sym(),
                                SemClass::NaDaSurface,
                            )))
            })
        && !tokens.get(end).is_some_and(|mark| {
            matches!(mark.surface.as_ref(), "〜" | "ー")
                && tokens[end..]
                    .iter()
                    .find(|token| !is_stretch_token(token))
                    .is_some_and(|word| !word.is(pos::SUPPLEMENTARY_SYMBOL))
        })
}

fn is_noun_like_before_ja(token: &Token) -> bool {
    token.is(pos::NOUN) || token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::PRONOUN)
}

fn closed_predicate_before_ja(token: &Token) -> bool {
    is_predicate_word(token) && token.form.is(JaForm::Terminal)
}

fn degree_particle_after_predicate(particle: &Token, before: &Token) -> bool {
    particle.is(pos::ADVERBIAL_PARTICLE)
        && particle.surface.as_ref() == "ほど"
        && is_predicate_word(before)
        && before.form.is(JaForm::Adnominal)
}

fn tail_start_ok(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    index: usize,
    host_is_ja: bool,
    tail_text: &str,
) -> bool {
    let host = &tokens[index - 1];
    !tail_text.is_empty()
        && if host_is_ja {
            janai_broken_tail_ok(tail_text) && index >= 2
                && !tokens.gap_before(document, index - 1)
                && (is_noun_like_before_ja(&tokens[index - 2])
                    || closed_predicate_before_ja(&tokens[index - 2])
                    || (index >= 3 && degree_particle_after_predicate(&tokens[index - 2], &tokens[index - 3]))
                    || is_sou_adverb(&tokens[index - 2])
                    || (tokens[index - 2].is(pos::ADVERBIAL_PARTICLE)
                        && tokens[index - 2].surface.as_ref() == "なんか"
                        && index >= 3
                        && is_noun_like_before_ja(&tokens[index - 3])))
        } else {
            semantic_class::has(tail_text, SemClass::RepairPoliteTailText)
                || tail_text.starts_with("んじゃな")
                || tail_text.starts_with("だけじゃな")
                || (tail_text == "ですから" && !host.is(pos::PARTICLE))
        }
}

fn negative_host(tokens: &SlottedTokens, run: MarkRun, tail_text: &str) -> bool {
    let MarkRun { index, single_comma, .. } = run;
    let host = &tokens[index - 1];
    !single_comma
        && (host.is(pos::ADJECTIVE) || host.is(pos::AUX_VERB))
        && semantic_class::has_untagged(&host.lemma, SemClass::NegationUntagged)
        && tail_text.starts_with("です")
        && (!semantic_class::has_untagged(&host.lemma, SemClass::NonexistenceAdjective)
            || (index >= 2
                && (semantic_class::has_sym(
                    tokens[index - 2].surface.sym(),
                    SemClass::RepairJaDewaSurface)
                    || (tokens[index - 2].surface.as_ref() == "は"
                        && index >= 3
                        && tokens[index - 3].surface.as_ref() == "で"))))
        && !(index >= 2
            && tokens[index - 2].is(pos::NOUN)
            && semantic_class::has_exact_lemma(&tokens[index - 2], SemClass::RepairMottaiLemma))
}

fn analyze_broken_tail(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    run: MarkRun,
) -> Option<BrokenTail> {
    let MarkRun { index, len, .. } = run;
    let host = &tokens[index - 1];
    let host_ok = host_accepts_tail(tokens, run);
    let start = index + len;
    let end = broken_tail_end(tokens, document, start);
    let (text, stretched) = broken_tail_text(tokens, document, start, end);
    let orig_extra = broken_tail_extra_ok(tokens, index, len, end, &text, stretched, dictionary);
    let wide_raw = !orig_extra && broken_tail_wide_ok(tokens, index, len, end, &text, stretched);
    let extra_ok = (orig_extra || wide_raw) && extra_context_ok(tokens, document, index, start, end, &text);
    let host_is_ja = host.surface.as_ref() == "じゃ";
    let degree_host = index >= 3 && degree_particle_after_predicate(&tokens[index - 2], &tokens[index - 3]);
    let new_ja_host = host_is_ja
        && index >= 2
        && !degree_host
        && (tokens[index - 2].is(pos::ADVERB) || tokens[index - 2].is(pos::ADVERBIAL_PARTICLE));
    let start_ok = tail_start_ok(tokens, document, index, host_is_ja, &text);
    let negative_host = negative_host(tokens, run, &text);
    if !((host_ok && start_ok) || extra_ok)
        || negative_host
        || host.surface.as_ref() == "ん"
        || tokens.gap_before(document, index)
        || tokens.gap_before(document, start)
    {
        return None;
    }
    let tail = BrokenTail { run, start, end, text, stretched, host_ok, start_ok, extra_ok, wide_raw, new_ja_host };
    if head_rejects_tail(tokens, dictionary, &tail) || trailing_rejects_tail(tokens, &tail) {
        return None;
    }
    Some(tail)
}

fn head_rejects_tail(tokens: &SlottedTokens, dictionary: &Dictionary, tail: &BrokenTail) -> bool {
    let index = tail.run.index;
    let mut head_at = index - 1;
    while head_at > 0
        && (tokens[head_at].is(pos::AUX_VERB)
            || tokens[head_at].is(pos::VERB_NON_INDEPENDENT)
            || tokens[head_at].is(pos::ADJECTIVE_NON_INDEPENDENT)
            || tokens[head_at].is(pos::SUFFIX)
            || tokens[head_at].is(pos::CONJUNCTIVE_PARTICLE))
    {
        head_at -= 1;
    }
    if tail.text == "た"
        && tokens[head_at].is(pos::SUPPLEMENTARY_SYMBOL)
        && head_at + 1 < index
        && (tokens[head_at + 1].is(pos::VERB) || tokens[head_at + 1].is(pos::ADJECTIVE))
    {
        head_at += 1;
    }
    let head = &tokens[head_at];
    let head_known = !(head.is(pos::VERB) || head.is(pos::ADJECTIVE) || head.is(pos::ADJECTIVAL_NOUN))
        || lexicon::peek_content_word(dictionary, head).is_some();
    let masu_join = tail.extra_ok && masu_tail_text(&tail.text);
    let wide_fragment_ok = tail.wide_raw
        && head.is(pos::SUPPLEMENTARY_SYMBOL)
        && !head.is(pos::COMMA)
        && tokens[head_at + 1..index]
            .iter()
            .find(|token| token.is(pos::VERB) || token.is(pos::ADJECTIVE))
            .is_some_and(|token| lexicon::peek_content_word(dictionary, token).is_some());
    !head_known
        || (!tail.plain_shape() && !masu_join && !wide_fragment_ok && head.is(pos::SUPPLEMENTARY_SYMBOL))
}

fn trailing_rejects_tail(tokens: &SlottedTokens, tail: &BrokenTail) -> bool {
    let end = tail.end;
    tokens.get(end).is_some_and(|next| !next.is(pos::SUPPLEMENTARY_SYMBOL))
        || (tokens.get(end).is_some_and(|next| next.is(pos::COMMA))
            && tokens.get(end + 1).is_some_and(|after| after.is(pos::PARTICLE) || after.is(pos::AUX_VERB))
            && !tokens[end - 1].is(pos::FINAL_PARTICLE)
            && !(semantic_class::has(tail.text.as_str(), SemClass::ParticleBakariSurface)
                && tokens
                    .get(end + 1)
                    .is_some_and(|after| {
                        semantic_class::has_sym(after.surface.sym(), SemClass::NaDaSurface)
                    })))
}

#[derive(Clone, Copy)]
enum PoliteSplit {
    KaraClause,
    Ending,
}

fn consume_split_tail(tokens: &mut SlottedTokens, tail: &BrokenTail) -> bool {
    if !tail.run.single_comma || final_particle_follows(tokens, tail.end) {
        return false;
    }
    let index = tail.run.index;
    let tail_text = tail.text.as_str();
    if let Some(split) = polite_split(tokens, tail) {
        retag_split_host(tokens, index, tail_text, split);
        return true;
    }
    if !nonpolite_split_tail(tokens, index, tail_text) {
        return false;
    }
    retag_sou_interjection(tokens, index);
    true
}

fn final_particle_follows(tokens: &[Token], end: usize) -> bool {
    tokens[end..]
        .iter()
        .find(|token| !is_break_mark_token(token) && !token.is_vacant())
        .is_some_and(|after| after.is(pos::FINAL_PARTICLE))
}

fn polite_split(tokens: &[Token], tail: &BrokenTail) -> Option<PoliteSplit> {
    let index = tail.run.index;
    let tail_text = tail.text.as_str();
    if !host_fits_split_tail(tokens, index, tail_text) || !polite_split_tail(tail_text) {
        return None;
    }
    let is_kara = semantic_class::has(tail_text, SemClass::RepairDesukaraMasukaraTail);
    if (is_kara || tail_text == "ですし") && is_predicate_word(&tokens[index - 1]) && tail.tail_len() == 2 {
        return Some(PoliteSplit::KaraClause);
    }
    (!is_kara).then_some(PoliteSplit::Ending)
}

fn host_fits_split_tail(tokens: &[Token], index: usize, tail_text: &str) -> bool {
    let host = &tokens[index - 1];
    if tail_text.starts_with('ま') {
        is_masu_renyou_host(host) || is_predicate_te_host(tokens, index)
    } else if tail_text == "でした" {
        is_predicate_word(host) || host.is(pos::NOUN) || host.is(pos::PRONOUN)
    } else {
        true
    }
}

fn is_masu_renyou_host(host: &Token) -> bool {
    (host.is(pos::VERB) || (host.is(pos::AUX_VERB) && !host.has_da_or_desu_lemma()))
        && host.form.is(JaForm::Continuative)
        && host.form != CForm::CONTINUATIVE_FUSION
        && host.lemma.as_ref() != "済む"
}

fn is_predicate_te_host(tokens: &[Token], index: usize) -> bool {
    tokens[index - 1].is_te_de_conjunctive_particle()
        && index >= 2
        && (tokens[index - 2].is(pos::VERB) || tokens[index - 2].is(pos::ADJECTIVE) || tokens[index - 2].is(pos::AUX_VERB))
}

fn retag_sou_interjection(tokens: &mut SlottedTokens, index: usize) {
    if is_sou_adverb(&tokens[index - 1]) {
        tokens[index - 1].pos = pos!("感動詞-一般");
    }
}

fn retag_split_host(tokens: &mut SlottedTokens, index: usize, tail_text: &str, split: PoliteSplit) {
    retag_sou_interjection(tokens, index);
    if matches!(split, PoliteSplit::KaraClause) {
        tokens.rotate_right(index..index + 3, 1);
        tokens[index].pos = pos!("助詞-接続助詞");
        tokens[index].lemma = tokens[index].surface.clone().into();
    } else if masu_tail_text(tail_text) && tokens[index - 1].is_te_de_conjunctive_particle() {
        let host = &mut tokens[index - 1];
        host.pos = pos!("助動詞");
        host.lemma = "てる".into();
        host.conjugation_type = ctype!("下一段-タ行");
        host.form = CForm::CONTINUATIVE_GENERAL;
    }
}

fn merge_broken_tail(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    tail: &BrokenTail,
) -> usize {
    let MarkRun { index, len, .. } = tail.run;
    let rot_end = tokens.joined_run_end(document, tail.end - 1, tokens.len(), is_stretch_token);
    let n_stretch = rot_end - tail.end;
    tokens.rotate_left(index..rot_end, len);
    let nai_follows = tokens[index].is(pos::ADJECTIVE);
    retag_rotated_particle(tokens, dictionary, tail);
    retag_te_host(tokens, tail, n_stretch);
    retag_ja_host(tokens, index, nai_follows);
    let merged = classify_merged_tail(tokens, tail, rot_end);
    if merged.noun_janai_tail {
        retag_noun_janai(tokens, index);
    }
    let wide_tail = tail.extra_ok && tail.wide_raw && !tail.plain_shape();
    retag_wide_tail(tokens, tail, wide_tail);
    let drop_marks = marks_dropped(tokens, tail, &merged, wide_tail, rot_end);
    vacate_run_marks(tokens, tail, rot_end, drop_marks);
    rot_end
}

fn retag_rotated_particle(tokens: &mut SlottedTokens, dictionary: &Dictionary, tail: &BrokenTail) {
    let index = tail.run.index;
    let tail_text = tail.text.as_str();
    if tail_text == "て" && tokens[index].is(pos::PARTICLE) && !tokens[index].is(pos::CONJUNCTIVE_PARTICLE) {
        tokens[index].pos = pos!("助詞-接続助詞");
        tokens[index].lemma = "て".into();
    }
    if tokens[index - 1].is(pos::ADVERB)
        && tokens[index].is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(&tokens[index], SemClass::DesuDaLemma)
        && dictionary.lookup(tokens[index - 1].surface.as_ref(), "形状詞").is_some()
    {
        tokens[index - 1].pos = pos!("形状詞-一般");
    }
    let verbal_host = tokens[index - 1].is(pos::VERB)
        || tokens[index - 1].is(pos::ADJECTIVE)
        || tokens[index - 1].is(pos::AUX_VERB);
    if verbal_host
        && semantic_class::has(tail_text, SemClass::RepairNoNaNaaTail)
        && !tokens[index].is(pos::FINAL_PARTICLE)
        && semantic_class::has(
            tokens[index].surface.as_ref().trim_end_matches(is_stretch_char),
            SemClass::RepairNoNaNaaTail,
        )
    {
        tokens[index].pos = pos!("助詞-終助詞");
        tokens[index].lemma = tail_text.into();
    }
    if verbal_host && tail_text == "から" && tokens[index].is(pos::CASE_PARTICLE) {
        tokens[index].pos = pos!("助詞-接続助詞");
    }
}

fn retag_te_host(tokens: &mut SlottedTokens, tail: &BrokenTail, n_stretch: usize) {
    let index = tail.run.index;
    let tail_text = tail.text.as_str();
    if tokens[index - 1].is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(tokens[index - 1].surface.sym(), SemClass::TeDeSurface)
        && semantic_class::has(tail_text, SemClass::RepairTeHostTail)
    {
        let ru = tail_text == "る";
        let host = &mut tokens[index - 1];
        host.pos = pos!("助動詞");
        host.lemma = "てる".into();
        host.conjugation_type = ctype!("下一段-タ行");
        host.form = if ru { CForm::TERMINAL_GENERAL } else { CForm::CONTINUATIVE_GENERAL };
        if ru {
            host.surface = format!("{}る", host.surface).into();
            tokens.vacate_mark_moved_into(index, index - 1);
            for at in index + tail.tail_len()..index + tail.tail_len() + n_stretch {
                if !tokens[at].surface.chars().all(|c| "ぁぃぅぇぉ".contains(c)) {
                    break;
                }
                tokens.vacate_mark_moved_into(at, index - 1);
            }
        }
    }
}

fn retag_ja_host(tokens: &mut SlottedTokens, index: usize, nai_follows: bool) {
    let ja = &mut tokens[index - 1];
    if ja.surface.as_ref() == "の" && ja.is(pos::FINAL_PARTICLE) {
        ja.pos = pos!("助詞-準体助詞");
    }
    if nai_follows
        && ja.surface.as_ref() == "じゃ"
        && (ja.is_lemma(pos::AUX_VERB, "じゃ") || ja.is_lemma(pos::CASE_PARTICLE, "で"))
    {
        ja.pos = pos!("助動詞");
        ja.lemma = "だ".into();
        ja.conjugation_type = ctype!("助動詞-ダ");
        ja.form = CForm::CONTINUATIVE_FUSION;
    }
}

fn classify_merged_tail(tokens: &SlottedTokens, tail: &BrokenTail, rot_end: usize) -> MergedTail {
    let index = tail.run.index;
    let word_follows = tokens
        .get(rot_end)
        .is_some_and(|next| {
            !next.is(pos::SUPPLEMENTARY_SYMBOL)
                && !next.is_slot()
                && next.surface.chars().any(char::is_alphanumeric)
        });
    let keep_marks = !tail.stretched
        && (semantic_class::has(tail.text.as_str(), SemClass::RepairKaraKedoTail)
            || semantic_class::has(tail.text.as_str(), SemClass::RepairDakeTail))
        && (tokens[index].is(pos::PARTICLE) || tokens[index].is(pos::AUX_VERB))
        && (tokens[index - 1].is(pos::VERB) || tokens[index - 1].is(pos::ADJECTIVE) || tokens[index - 1].is(pos::AUX_VERB))
        && tail.extra_ok
        && !tail.plain_shape();
    let noun_janai_tail = tail.extra_ok
        && !tail.plain_shape()
        && tail.text.starts_with("じゃない")
        && tokens[index].surface.as_ref() == "じゃ"
        && tokens[index + 1].is(pos::ADJECTIVE);
    let datta_tail = tail.extra_ok
        && !tail.plain_shape()
        && !tail.stretched
        && is_datta_tail(tokens, index)
        && tail.tail_len() > 2;
    MergedTail { word_follows, keep_marks, noun_janai_tail, datta_tail }
}

fn retag_noun_janai(tokens: &mut SlottedTokens, index: usize) {
    let ja = &mut tokens[index];
    ja.pos = pos!("助動詞");
    ja.lemma = "だ".into();
    ja.conjugation_type = ctype!("助動詞-ダ");
    ja.form = CForm::CONTINUATIVE_FUSION;
}

fn retag_wide_tail(tokens: &mut SlottedTokens, tail: &BrokenTail, wide_tail: bool) {
    let index = tail.run.index;
    if wide_tail
        && tokens[index].is(pos::CASE_PARTICLE)
        && (tokens[index - 1].is(pos::VERB) || tokens[index - 1].is(pos::ADJECTIVE) || tokens[index - 1].is(pos::AUX_VERB))
    {
        if tail.text.starts_with('の') && tokens[index].surface.as_ref() == "の" {
            tokens[index].pos = pos!("助詞-準体助詞");
        } else if tail.text == "が" {
            tokens[index].pos = pos!("助詞-接続助詞");
        }
    }
}

fn marks_dropped(
    tokens: &SlottedTokens,
    tail: &BrokenTail,
    merged: &MergedTail,
    wide_tail: bool,
    rot_end: usize,
) -> bool {
    let single_comma = tail.run.single_comma;
    let datta_comma_before_stop = merged.datta_tail
        && single_comma
        && tokens.get(rot_end).is_some_and(|next| {
            is_sentence_end_surface(next.surface.as_ref())
        });
    let noni_tail = tail.text == "なのに";
    let wide_comma_before_stop = wide_tail
        && single_comma
        && (tokens.get(rot_end).is_some_and(|next| {
            is_sentence_end_surface(next.surface.as_ref())
                || (noni_tail && matches!(next.surface.as_ref(), "…" | "‥" | "―" | "─"))
        }) || (noni_tail && tokens.get(rot_end).is_none()));
    let keep_marks = merged.keep_marks || wide_tail;
    let noni_double_marks = noni_tail && wide_tail && tokens.get(rot_end).is_some_and(is_break_mark_token);
    datta_comma_before_stop
        || wide_comma_before_stop
        || noni_double_marks
        || (!tail.new_ja_host
            && !keep_marks
            && !merged.noun_janai_tail
            && !merged.datta_tail
            && ((single_comma && !merged.word_follows) || tokens.get(rot_end).is_some_and(is_break_mark_token)))
}

fn vacate_run_marks(tokens: &mut SlottedTokens, tail: &BrokenTail, rot_end: usize, drop_marks: bool) {
    let run_len = tail.run.len;
    if tail.new_ja_host {
        for at in rot_end - run_len..rot_end {
            let mark = &mut tokens[at];
            mark.kana = mark.surface.arc();
            mark.mark.before_neg = true;
            tokens.vacate_mark_moved_unclaimed(at);
        }
    }
    if drop_marks {
        for at in rot_end - run_len..rot_end {
            tag_dropped_mark(&mut tokens[at], DROP_MERGE_TAIL);
            tokens.vacate_mark_moved_unclaimed(at);
        }
    }
}
