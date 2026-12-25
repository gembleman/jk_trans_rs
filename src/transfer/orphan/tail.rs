use jk_trans_rules_ir::char_class::is_feeling_mark;
use jk_trans_text::kanji_char::is_unified_kanji;
use crate::transfer::context::punct::feeling_mark_ends_at;
use crate::token::{CopulaForm, ctype, joined_surface, pos};
use crate::ja_form::JaForm;
use crate::transfer::token_origins::SlottedOwned;
use super::*;
use crate::transfer::plan::PolitePlacement;
use crate::analysis::korean_name;
use crate::transfer::context::punct::TILDE_MARKS;
use crate::transfer::context::punct::{is_comma_surface, is_question_surface, is_tilde_surface};
use crate::transfer::table_eval;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval::static_tables::{
    BakariJosaRowIn, FILLER_DESU_NE_REF, FillerDesuNeRowIn, ORPHAN_BAKARI_JOSA_REF, ORPHAN_POLITE_TAIL_REF,
    ORPHAN_STUTTER_DESU_REF, PoliteTailRowIn, StutterDesuRow, StutterDesuRowIn,
};
use jk_trans_rules_ir::generate_schema::{
    FillerDesuNeCond, OrphanSiteCond, PoliteFlags, PoliteTailCond,
};
use jk_trans_rules_ir::table_ir::fixed::Realization;
use jk_trans_rules_ir::table_ref::col;

expect_column!(StutterDesuRow::TEXT: col::Text<col::Whole>);

pub(in crate::transfer) enum OrphanComma {
    JosaAbsorbingIu(&'static str, &'static str),
    Word(&'static str),
    Urge(&'static str),
    Copula(&'static str, &'static str),
    CopulaRegister(&'static str, &'static str, (&'static str, &'static str)),
    StopCopula(&'static str, &'static str),
    Josa(&'static str, &'static str),
    WordAbsorbing(&'static str, usize),
}

const JOSA_ABSORBING_IU_SLOTTED: usize = 1;

const QUOTE_JOSA: &str = "라고";

const HEARSAY_STANDALONE: &str = "그렇대";

fn is_ka_particle(token: &Token) -> bool {
    token.is(pos::PARTICLE) && token.surface.as_ref() == "か"
}

pub(in crate::transfer) fn is_iu_ka_tail(tail: &[Token]) -> bool {
    let Some((copula, particles)) = tail.split_first() else {
        return true;
    };
    copula.is_da_aux()
        && copula.form.is(JaForm::Terminal)
        && particles.iter().all(|particle| particle.is(pos::FINAL_PARTICLE))
}

pub(in crate::transfer) fn say_ka_closes_sentence(tokens: &[Token], say_at: usize) -> bool {
    let (Some(say), Some(ka)) = (tokens.get(say_at), tokens.get(say_at + 1)) else {
        return false;
    };
    if !say.is_say_verb() || !is_ka_particle(ka) {
        return false;
    }
    let rest = &tokens[say_at + 2..];
    let (tail, after) = rest.split_at(rest.iter().position(is_punctuation).unwrap_or(rest.len()));
    if !tail.is_empty() {
        return is_iu_ka_tail(tail);
    }
    let period = after.iter().position(|token| token.is(pos::PERIOD));
    after[..period.unwrap_or(after.len())].iter().all(is_punctuation)
}

impl OrphanComma {
    pub(in crate::transfer) fn quote_josa() -> Self {
        Self::Josa(QUOTE_JOSA, QUOTE_JOSA)
    }

    pub(in crate::transfer) fn slotted_absorbed(&self) -> usize {
        match self {
            Self::WordAbsorbing(_, slotted) => *slotted,
            Self::JosaAbsorbingIu(..) => JOSA_ABSORBING_IU_SLOTTED,
            Self::Word(_)
            | Self::Urge(_)
            | Self::Copula(..)
            | Self::CopulaRegister(..)
            | Self::StopCopula(..)
            | Self::Josa(..) => 0,
        }
    }
}

pub(in crate::transfer) const MIN_TAIL_RUN: usize = 2;

pub(in crate::transfer) fn is_tail_run_word(surface: &str) -> bool {
    semantic_class::has(surface, SemClass::TailRunWord)
}

pub(in crate::transfer) fn is_tail_particle_surface(surface: &str) -> bool {
    semantic_class::has(surface, SemClass::TailParticleSurface)
}

pub(in crate::transfer) fn is_droppable_orphan_tail(tail: &[Token]) -> bool {
    let Some(first) = tail.first() else {
        return false;
    };
    if tail.len() < MIN_TAIL_RUN {
        return is_tail_particle_surface(first.surface.as_ref());
    }
    tail.iter().all(|token| is_tail_run_word(token.surface.as_ref()))
}

pub(in crate::transfer) fn korean_surname_translation(
    tokens: &[Token],
    segment: &Bunsetsu,
    origins: Origins,
) -> Option<(&'static str, usize, bool)> {
    let start = segment.span.start;
    let surname = tokens.get(start)?;
    let korean = korean_name::joined_surname(surname)?;
    if surname.surface.as_ref() == "イ"
        && !(surname.is(pos::SYMBOL) || surname.is(pos::NOUN_PROPER_PERSON_SURNAME))
    {
        return None;
    }
    let is_katakana_name = |token: &Token| {
        token.is(pos::NOUN)
            && token.surface.chars().all(|c| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー'))
    };
    let dot = tokens.get(start + 1);
    let name = tokens.get(start + 2);
    if dot.is_some_and(|dot| dot.is(pos::SUPPLEMENTARY_SYMBOL) && matches!(dot.surface.as_ref(), "・" | "·"))
        && name.is_some_and(is_katakana_name)
        && !origins.gap_before(start + 1)
        && !origins.gap_before(start + 2)
    {
        return Some((korean, start + 2, true));
    }
    let only_i = surname.surface.as_ref() == "イ" && surname.is(pos::SYMBOL);
    let hanja_noun = tokens.get(start + 1).is_some_and(|next| {
        next.is(pos::NOUN) && next.surface.chars().any(is_unified_kanji)
    });
    (only_i && hanja_noun && !origins.gap_before(start + 1))
        .then_some((korean, start + 1, false))
}

fn with_only_particle(
    origins: Origins,
    tokens: &[Token],
    (korean, with_only): (&'static str, &'static str),
    end: usize,
) -> (&'static str, usize) {
    let after_blanks = origins.skip_cue(tokens, end, TokenCue::Vacant);
    if tokens.get(after_blanks).is_some_and(|dake| dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")) {
        return (with_only, after_blanks + 1);
    }
    (korean, end)
}

const CHOTTO_STRETCHED: (&str, &str) = ("조~금", "조~금만");

pub(in crate::transfer) fn interjection_to_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<(&'static str, usize)> {
    if segment.kind == BunsetsuKind::Adverbial
        && let [head] = segment.content(tokens)
        && head.is(pos::ADVERB)
    {
        match head.surface.as_ref() {
            "ずっと_延ばし" => {
                let text = grammar::nominal_chain::comparative_much_adverb_text(tokens, segment)
                    .unwrap_or("계~속");
                return Some((text, segment.span.end));
            }
            "もっと_延ばし" => return Some(("더~", segment.span.end)),
            "ちょっと_延ばし" => {
                let end = segment.span.end;
                return Some(with_only_particle(origins, tokens, CHOTTO_STRETCHED, end));
            }
            _ => {}
        }
    }
    if segment.kind == BunsetsuKind::Adverbial
        && let [head] = segment.content(tokens)
        && head.is(pos::ADVERB)
        && head.surface.as_ref() == "ちょ"
        && let Some(window) = tokens.get(segment.span.end..segment.span.end + 3)
        && window[0].surface.as_ref() == "ー"
        && window[1].surface.as_ref() == "っ"
        && window[2].is_surface(pos::CASE_PARTICLE, "と")
    {
        return Some(with_only_particle(origins, tokens, CHOTTO_STRETCHED, segment.span.end + 3));
    }
    if segment.kind != BunsetsuKind::Independent
        || segment.rule_id != SegRule::Independent
        || segment.content.is_empty()
    {
        return None;
    }
    let content = segment.content(tokens);
    let [head] = content else {
        return None;
    };
    let after = segment.content.end;
    let is_to =
        |token: Option<&Token>| token.is_some_and(|to| to.is_surface(pos::CASE_PARTICLE, "と"));
    let (korean, end) = if head.is(pos::CONJUNCTION)
        && head.surface.as_ref() == "さて"
        && is_to(tokens.get(after))
    {
        ("그럼", after + 1)
    } else if head.is(pos::INTERJECTION)
        && semantic_class::has_sym(head.surface.sym(), SemClass::OrphanInterjASurface)
        && is_to(tokens.get(after))
        && tokens.get(after + 1).is_some_and(|iu| iu.is_say_verb())
    {
        ("앗 하고", after + 1)
    } else if head.is(pos::INTERJECTION)
        && head.surface.chars().all(|c| matches!(c, 'え' | 'ぇ'))
    {
        let mut cursor = after;
        let mut wave = false;
        while tokens.get(cursor).is_some_and(|symbol| {
            symbol.is(pos::SUPPLEMENTARY_SYMBOL)
                && is_elongation_surface(&symbol.surface)
        }) {
            wave |= is_tilde_surface(tokens[cursor].surface.as_ref());
            cursor += 1;
        }
        if !is_to(tokens.get(cursor)) {
            return None;
        }
        (if wave { "음~" } else { "음" }, cursor + 1)
    } else if head.is_lemma(pos::INTERJECTION, "えーと")
        && head.surface.ends_with('と')
        && head.surface.chars().any(|c| TILDE_MARKS.contains(&c))
        && head.surface.chars().all(|c| {
            matches!(c, 'え' | 'ぇ' | 'ー' | 'っ' | '~' | '〜' | 'と')
        })
    {
        ("음~", after)
    } else {
        return None;
    };
    (segment.span.end <= end).then_some((korean, end))
}

pub(in crate::transfer) fn is_sentence_stop_punct(token: &Token) -> bool {
    token.is(pos::PERIOD)
        || (token.is(pos::SUPPLEMENTARY_SYMBOL)
            && is_ellipsis_run(&token.surface))
}

pub(in crate::transfer) fn is_sentence_stop_at(
    origins: Origins,
    tokens: &[Token],
    index: usize,
) -> bool {
    !origins.token_cue(tokens, index, TokenCue::Vacant) && is_sentence_stop_punct(&tokens[index])
}

pub(in crate::transfer) fn orphan_tteba_translation(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let is_tte = |token: &Token| {
        token.is_tte_quote()
    };
    match bunsetsu::span_tokens(tokens, &segment.span) {
        [tte, ba] if is_tte(tte) && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") => Some("라니까"),
        [copula, tte, ba]
            if is_tte(tte)
                && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
                && copula.is(pos::AUX_VERB)
                && copula.has_bare_copula_spelling() =>
        {
            Some(if copula.has_desu_lemma() { "라니까요" } else { "라니까" })
        }
        _ => None,
    }
}

pub(in crate::transfer) fn orphan_tte_na_translation(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let [tte, na] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return None;
    };
    if !(tte.is_tte_quote())
        || !(na.is(pos::FINAL_PARTICLE)
            && semantic_class::has_sym(na.surface.sym(), SemClass::NaVariantSurface))
    {
        return None;
    }
    let previous = segment.span.start.checked_sub(1).map(|index| &tokens[index])?;
    (is_punctuation(previous)
        && !is_closing_bracket_punct(&previous.surface)
        && tokens.get(segment.span.end).is_none_or(is_punctuation))
    .then_some("라고 말이야")
}

pub(in crate::transfer) fn orphan_deshou_translation(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let is_deshou = |token: &Token| token.is_copula_conjecture();
    let plain = |token: &Token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::OrphanDeshouPlainSurface)
    };
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let korean = match span {
        [one] if is_deshou(one) => {
            if plain(one) { "그렇지" } else { "그렇죠" }
        }
        [a, b] if is_deshou(a) && is_deshou(b) && a.surface == b.surface => {
            if plain(a) { "그렇지 그렇지" } else { "그렇죠 그렇죠" }
        }
        _ => return None,
    };
    if !tokens.get(segment.span.end).is_none_or(is_punctuation) {
        return None;
    }
    let start = segment.span.start;
    let ok = match start.checked_sub(1).map(|before| &tokens[before]) {
        None => true,
        Some(previous) if previous.is(pos::INTERJECTION) => true,
        Some(previous) if previous.is(pos::COMMA) => {
            start >= 2 && tokens[start - 2].is(pos::INTERJECTION)
        }
        Some(previous) => previous.is_sentence_end_mark(),
    };
    ok.then_some(korean)
}

#[derive(Clone, Copy)]
enum DarouRegister {
    Plain,
    Polite,
}

impl DarouRegister {
    fn pick(self, plain: &'static str, honorific: &'static str) -> &'static str {
        match self {
            Self::Plain => plain,
            Self::Polite => honorific,
        }
    }
}

pub(in crate::transfer) fn orphan_darou_widened(
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<&'static str> {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    if let Some(korean) = orphan_nan_darou(tokens, segment, span)
        .or_else(|| orphan_explanation_darou(tokens, segment, span))
    {
        return Some(korean);
    }
    let [head, tail @ ..] = span else {
        return None;
    };
    let register = darou_head_register(head)?;
    let start = segment.span.start;
    if !tokens.get(segment.span.end).is_none_or(is_punctuation)
        || !leaves_darou_stranded(tokens, start)
    {
        return None;
    }
    if real_interrogative_before(tokens, start) {
        return wondering_darou_reading(tail, register);
    }
    let exclaim = tokens.get(segment.span.end).is_some_and(|next| {
        next.is_question_or_exclaim_mark()
    });
    plain_darou_reading(tail, register, exclaim)
}

fn orphan_nan_darou(tokens: &[Token], segment: &Bunsetsu, span: &[Token]) -> Option<&'static str> {
    let [na, no, darou, rest @ ..] = span else {
        return None;
    };
    let light_final = |t: &Token| {
        t.is(pos::FINAL_PARTICLE)
            && semantic_class::has_exact_lemma(t, SemClass::OrphanNeNaKaLemma)
    };
    let shaped = na.is_da_aux()
        && na.surface.as_ref() == "な"
        && no.is_surface(pos::NOMINALIZING_PARTICLE, "ん")
        && darou.is_copula_volitional()
        && matches!(rest, [] | [_])
        && rest.iter().all(light_final);
    if !shaped || !tokens.get(segment.span.end).is_none_or(is_punctuation) {
        return None;
    }
    let after_break = segment.span.start.checked_sub(1)
        .is_none_or(|before| is_non_closing_punct(&tokens[before]));
    after_break.then_some(if darou.has_desu_lemma() { "뭘까요" } else { "뭘까" })
}

fn darou_head_register(head: &Token) -> Option<DarouRegister> {
    let base = head.surface.trim_end_matches(['ー', 'っ', 'ッ', 'お', 'ぉ']);
    if head.is_desu_volitional() && semantic_class::has(base, SemClass::DeshouBase) {
        let polite = base == "でしょう";
        return Some(if polite { DarouRegister::Polite } else { DarouRegister::Plain });
    }
    let casual = head.is_da_aux()
        && head.form.is(JaForm::Volitional)
        && semantic_class::has(base, SemClass::DarouBase);
    casual.then_some(DarouRegister::Plain)
}

fn leaves_darou_stranded(tokens: &[Token], start: usize) -> bool {
    let Some(previous) = start.checked_sub(1).map(|before| &tokens[before]) else {
        return true;
    };
    let stretch = previous.surface.chars().all(|c| is_stretch_char(c) || is_feeling_mark(c));
    if !is_non_closing_punct(previous) || stretch {
        return false;
    }
    let host = tokens[..start]
        .iter()
        .rev()
        .find(|token| !is_punctuation(token) && token.surface.as_ref() != ".");
    !host.is_some_and(|host| host.is_noun_or_pronoun() || host.is(pos::ADJECTIVAL_NOUN))
}

fn is_plain_final(token: &Token, lemma: &str) -> bool {
    token.is(pos::FINAL_PARTICLE) && token.lemma.as_ref() == lemma && !token.has_wave_dash()
}

fn are_light_finals(finals: &[Token]) -> bool {
    finals.iter().all(|token| {
        token.is(pos::FINAL_PARTICLE)
            && semantic_class::has_exact_lemma(token, SemClass::LightFinalParticle)
    })
}

fn wondering_darou_reading(tail: &[Token], register: DarouRegister) -> Option<&'static str> {
    match tail {
        [] => Some(register.pick("걸까", "걸까요")),
        [ka] if is_plain_final(ka, "か") => Some(register.pick("걸까", "걸까요")),
        _ => None,
    }
}

fn plain_darou_reading(
    tail: &[Token],
    register: DarouRegister,
    exclaim: bool,
) -> Option<&'static str> {
    match tail {
        [] => Some(register.pick("그렇지", "그렇죠")),
        [x] if is_final_ne_yo_na(x) => {
            Some(register.pick("그렇겠지", "그렇겠죠"))
        }
        [ka, rest @ ..]
            if is_plain_final(ka, "か") && rest.len() <= 1 && are_light_finals(rest) =>
        {
            Some(register.pick("그럴까", "그럴까요"))
        }
        [conj, rest @ ..] if conj.is(pos::CONJUNCTIVE_PARTICLE) && are_light_finals(rest) => {
            conjoined_darou_reading(conj, rest, register, exclaim)
        }
        _ => None,
    }
}

fn conjoined_darou_reading(
    conj: &Token,
    rest: &[Token],
    register: DarouRegister,
    exclaim: bool,
) -> Option<&'static str> {
    match conj.lemma.as_ref() {
        "が" if matches!(rest, [yo] if yo.lemma.as_ref() == "よ") || (exclaim && rest.is_empty()) => {
            Some(register.pick("그렇잖아", "그렇잖아요"))
        }
        "が" | "けれど" => Some("그렇겠지만"),
        "し" => Some("그럴 테고"),
        "から" => Some(register.pick("그럴 테니까", "그럴 테니까요")),
        _ => None,
    }
}

fn is_final_ne_yo_na(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE)
        && semantic_class::has_exact_lemma(token, SemClass::FinalNeYoNa)
        && !token.has_wave_dash()
}

fn orphan_explanation_darou(tokens: &[Token], segment: &Bunsetsu, span: &[Token]) -> Option<&'static str> {
    let (na_prefixed, rest) = match span {
        [na, rest @ ..] if na.is_da_aux() && na.surface.as_ref() == "な" => (true, rest),
        _ => (false, span),
    };
    let [no, darou, tail @ ..] = rest else {
        return None;
    };
    if !(no.is(pos::PARTICLE)
        && semantic_class::has_sym(no.surface.sym(), SemClass::TailNominalizer))
    {
        return None;
    }
    let base = darou.surface.trim_end_matches(['ー', 'っ', 'ッ', 'お', 'ぉ']);
    let polite = darou.is_desu_volitional() && base == "でしょう";
    let valid = darou.form.is(JaForm::Volitional)
        && ((darou.is_desu_aux() && semantic_class::has(base, SemClass::DeshouBase))
            || (darou.is_da_aux() && semantic_class::has(base, SemClass::DarouBase)));
    if !valid || !tokens.get(segment.span.end).is_none_or(is_punctuation) {
        return None;
    }
    let start = segment.span.start;
    let follows_non_pause_word = start.checked_sub(1).map(|before| &tokens[before]).is_some_and(|previous| {
        !previous.surface.chars().all(|c| "、,…‥・.─―—ー〜~!?。”」』)’".contains(c))
            && !feeling_mark_ends_at(tokens, start)
    });
    if follows_non_pause_word {
        return None;
    }
    let light = is_final_ne_yo_na;
    let pick = |plain: &'static str, honorific: &'static str| if polite { honorific } else { plain };
    let wondering = real_interrogative_before(tokens, start);
    let wonder = match (na_prefixed, polite) {
        (true, false) => "그런 걸까",
        (true, true) => "그런 걸까요",
        (false, false) => "걸까",
        (false, true) => "걸까요",
    };
    match tail {
        [] if wondering => Some(wonder),
        [x] if wondering && (is_plain_final(x, "か") || light(x)) => Some(wonder),
        [ka, x] if wondering && is_plain_final(ka, "か") && light(x) => Some(wonder),
        [] | [_] if wondering => None,
        [] if na_prefixed => Some(pick("그런 거겠지", "그런 거겠죠")),
        [] => Some(pick("그렇지", "그렇죠")),
        [x] if light(x) && na_prefixed => Some(pick("그런 거겠지", "그런 거겠죠")),
        [x] if light(x) => Some(pick("그렇겠지", "그렇겠죠")),
        [ka] if is_plain_final(ka, "か") => Some(pick("그런 걸까", "그런 걸까요")),
        [ka, x] if is_plain_final(ka, "か") && light(x) => Some(pick("그런 걸까", "그런 걸까요")),
        _ => None,
    }
}

fn real_interrogative_before(tokens: &[Token], end: usize) -> bool {
    let end = end.min(tokens.len());
    for index in (0..end).rev() {
        let token = &tokens[index];
        if token.is(pos::PERIOD) {
            return false;
        }
        if !crate::transfer::grammar::is_interrogative_word(token) {
            continue;
        }
        let softened = tokens[index + 1..end]
            .iter()
            .take_while(|later| !is_punctuation(later))
            .any(|later| {
                semantic_class::has_sym(later.surface.sym(), SemClass::OrphanDemoMoYoriSurface)
            });
        if !softened {
            return true;
        }
    }
    false
}

pub(in crate::transfer) fn orphan_rashii_translation(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let is_rashii = |token: &Token| {
        token.is_lemma(pos::AUX_VERB, "らしい") && token.is_modern_dictionary_form()
    };
    let korean = match span {
        [one] if is_rashii(one) => "그런 것 같다",
        [one, yo] if is_rashii(one) && yo.is_surface(pos::FINAL_PARTICLE, "よ") => "그렇대",
        _ => return None,
    };
    if !tokens.get(segment.span.end).is_none_or(is_punctuation) {
        return None;
    }
    let ok = match segment.span.start.checked_sub(1).map(|before| &tokens[before]) {
        None => true,
        Some(previous) => {
            previous.is(pos::COMMA) || previous.is_sentence_end_mark()
        }
    };
    ok.then_some(korean)
}

pub(in crate::transfer) fn orphan_rashiku_translation(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let [rashiku] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return None;
    };
    if !(rashiku.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい") && rashiku.form.is_plain(JaForm::Continuative)) {
        return None;
    }
    let becomes = tokens
        .get(segment.span.end)
        .is_some_and(|next| next.is_lemma(pos::VERB_NON_INDEPENDENT, "成る") || next.is_lemma(pos::VERB_GENERAL, "成る"));
    Some(if becomes { "그럴듯하게" } else { "답게" })
}

pub(in crate::transfer) fn orphan_stutter_de_desu(tokens: &[Token], segment: &Bunsetsu) -> Option<&'static str> {
    let start = segment.span.start;
    if start < 2
        || !(tokens[start - 1].is(pos::COMMA)
            && is_comma_surface(tokens[start - 1].surface.as_ref()))
        || !(tokens[start - 2].is_stutter_start() && tokens[start - 2].surface.as_ref() == "で")
        || !tokens.get(segment.span.end).is_none_or(is_punctuation)
    {
        return None;
    }
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    if !span.first().is_some_and(|desu| desu.is_copula(CopulaForm::Polite)) {
        return None;
    }
    let raw = joined_surface(span);
    let text = raw.trim_end_matches(is_stretch_char);
    selected_word(ORPHAN_STUTTER_DESU_REF, &StutterDesuRowIn { text })
}

pub(in crate::transfer) fn question_mark_next(tokens: &[Token], end: usize) -> bool {
    for token in tokens.get(end..).unwrap_or_default() {
        let surface = token.surface.as_ref();
        if is_question_surface(surface) {
            return true;
        }
        if !surface.chars().all(|c| is_stretch_char(c) || "…‥・!".contains(c) || is_feeling_mark(c)) {
            return false;
        }
    }
    false
}

pub(in crate::transfer) fn yo_keeping_host(host: &Token) -> bool {
    (semantic_class::has_untagged(&host.lemma, SemClass::NonexistenceAdjective)
        && (host.is(pos::ADJECTIVE) || host.is(pos::AUX_VERB)))
        || semantic_class::has_sym(host.surface.sym(), SemClass::YoKeepingWh)
}

pub(in crate::transfer) fn orphan_polite_tail(
    slotted: &SlottedOwned,
    compact_segment: &Bunsetsu,
) -> Option<(&'static str, PolitePlacement)> {
    let (tokens, segment) = (&slotted.tokens[..], &slotted.segment(compact_segment));
    let whole = bunsetsu::span_tokens(tokens, &segment.span);
    let nano = matches!(
        whole,
        [na, no, desu, ..] if na.is_da_aux() && na.surface.as_ref() == "な"
            && no.is(pos::PARTICLE) && no.surface.as_ref() == "の"
            && desu.is_copula(CopulaForm::Polite)
    );
    let span = if nano { &whole[2..] } else { whole };
    let first = span.first()?;
    let raw = joined_surface(span);
    let text = raw.trim_end_matches(is_stretch_char);
    let end = segment.span.end;
    let vacant_at = |index: usize| crate::transfer::boundary::slotted_cue(&tokens[index], TokenCue::Vacant);
    if end < tokens.len() && !(is_punctuation(&tokens[end]) || vacant_at(end)) {
        return None;
    }
    let mut at = segment.span.start;
    let mut marks = 0;
    while at > 0
        && tokens[at - 1].is(pos::SUPPLEMENTARY_SYMBOL)
        && (vacant_at(at - 1)
            || is_comma_surface(tokens[at - 1].surface.as_ref())
            || is_break_mark_token(&tokens[at - 1]))
    {
        marks += usize::from(!vacant_at(at - 1));
        at -= 1;
    }
    if marks == 0 || at == 0 || tokens[at - 1].is(pos::SUPPLEMENTARY_SYMBOL) || vacant_at(at - 1) {
        return None;
    }
    let host = &tokens[at - 1];
    let holds = |cond: PoliteTailCond| match cond {
        PoliteTailCond::Nano => nano,
        PoliteTailCond::Question => question_after_segment(tokens, end),
        PoliteTailCond::NounHost => noun_host(first, host),
        PoliteTailCond::AttachHost => attach_host(host),
        PoliteTailCond::FillerAno => host.is(pos::INTERJECTION) && host.surface.starts_with("あの"),
        PoliteTailCond::YoKeepingHost => yo_keeping_host(host),
    };
    let fact = fact_cell(&holds);
    let input = PoliteTailRowIn { text, lead: Some(first), host: Some(host), fact };
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(ORPHAN_POLITE_TAIL_REF, &input) else {
        return None;
    };
    let polite = row.out();
    let placement = match polite.flags {
        PoliteFlags::Host => PolitePlacement::host(
            holds(PoliteTailCond::AttachHost),
            holds(PoliteTailCond::NounHost),
        ),
        PoliteFlags::Attached => PolitePlacement::Attached,
        PoliteFlags::Detached => PolitePlacement::Detached,
        PoliteFlags::Joined => PolitePlacement::Joined,
    };
    Some((polite.text, placement))
}

pub(in crate::transfer) fn filler_desu_ne_translation(
    tokens: &[Token],
    segment: &Bunsetsu,
    origins: Origins,
) -> Option<&'static str> {
    let filler = bunsetsu::span_tokens(tokens, &segment.span).first()?;
    let holds = |cond: FillerDesuNeCond| filler_desu_ne_holds(tokens, segment, &origins, cond);
    let input = FillerDesuNeRowIn { filler: filler.surface.as_ref(), fact: fact_cell(&holds) };
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(FILLER_DESU_NE_REF, &input) else {
        return None;
    };
    let Realization::Word(word) = row.out() else { return None };
    Some(word)
}

fn noun_host(lead: &Token, host: &Token) -> bool {
    let nominalised_verb = lead.is_copula(CopulaForm::Polite)
        && host.is(pos::VERB)
        && host.form.is_plain(JaForm::Continuative);
    host.is(pos::NOUN)
        || host.is(pos::PRONOUN)
        || host.is(pos::SUFFIX_NOMINAL)
        || host.is(pos::SYMBOL_CHARACTER)
        || nominalised_verb
}

fn attach_host(host: &Token) -> bool {
    !(host.is(pos::INTERJECTION) || host.is(pos::ADNOMINAL) || host.is(pos::CONJUNCTION) || host.is(pos::PREFIX))
}

fn question_after_segment(tokens: &[Token], end: usize) -> bool {
    (end..tokens.len())
        .find(|&index| {
            !crate::transfer::boundary::slotted_cue(&tokens[index], TokenCue::Vacant)
                && !tokens[index].surface.chars().all(is_stretch_char)
        })
        .is_some_and(|index| tokens[index].is_question_mark())
}

fn filler_desu_ne_holds(tokens: &[Token], segment: &Bunsetsu, origins: &Origins, cond: FillerDesuNeCond) -> bool {
    match cond {
        FillerDesuNeCond::ShapeAtStart => {
            let [filler, desu, ne] = bunsetsu::span_tokens(tokens, &segment.span) else {
                return false;
            };
            filler.is(pos::INTERJECTION)
                && desu.is_copula(CopulaForm::Polite)
                && ne.is_surface(pos::FINAL_PARTICLE, "ね")
                && !origins.gap_before(segment.span.start + 1)
                && !origins.gap_before(segment.span.start + 2)
                && segment.span.start.checked_sub(1).is_none_or(|prior| {
                    is_punctuation(&tokens[prior]) && !is_closing_bracket_punct(&tokens[prior].surface)
                })
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConditionTense {
    Present,
    Past,
}

impl ConditionTense {
    fn copula_width(self) -> usize {
        match self {
            Self::Present => 1,
            Self::Past => 2,
        }
    }
}

struct ConditionDa {
    at: usize,
    follows_sou: bool,
}

pub(in crate::transfer) fn da_to_condition_phrase(tokens: &[Token], index: usize) -> Option<(&'static str, usize)> {
    let da = condition_da_site(tokens, index)?;
    let tense = condition_tense(tokens, &da)?;
    let to_at = da.at + tense.copula_width();
    let to = tokens.get(to_at)?;
    let suru_at = to_at + 1;
    let suru = tokens.get(suru_at)?;
    if !to.is_enumeration_to() {
        return None;
    }
    if tense == ConditionTense::Present && opens_say_noni(tokens, suru_at) {
        return Some(("그런데도", suru_at + 3 - index));
    }
    if !suru.is_lemma(pos::VERB, "為る") {
        return None;
    }
    let (korean, end) = suru_condition(tokens, suru, suru_at + 1, tense)?;
    Some((korean, end - index))
}

fn condition_da_site(tokens: &[Token], index: usize) -> Option<ConditionDa> {
    let first = tokens.get(index)?;
    if first.is_surface(pos::ADVERB, "そう") {
        return Some(ConditionDa { at: index + 1, follows_sou: true });
    }
    let standalone = index
        .checked_sub(1)
        .map(|before| &tokens[before])
        .is_none_or(|previous| previous.is(pos::INTERJECTION) || is_non_closing_punct(previous));
    standalone.then_some(ConditionDa { at: index, follows_sou: false })
}

fn condition_tense(tokens: &[Token], site: &ConditionDa) -> Option<ConditionTense> {
    let da = tokens.get(site.at)?;
    if site.follows_sou && da.is_copula(CopulaForm::PlainPast) {
        return tokens
            .get(site.at + 1)
            .is_some_and(|ta| ta.is_ta_aux() && ta.surface.as_ref() == "た")
            .then_some(ConditionTense::Past);
    }
    is_orphan_da_terminal(da).then_some(ConditionTense::Present)
}

fn opens_say_noni(tokens: &[Token], say_at: usize) -> bool {
    tokens.get(say_at).is_some_and(|say| say.is_say_verb())
        && tokens.get(say_at + 1).is_some_and(|no| no.surface.as_ref() == "の")
        && tokens.get(say_at + 2).is_some_and(|ni| ni.surface.as_ref() == "に")
}

fn suru_condition(
    tokens: &[Token],
    suru: &Token,
    base: usize,
    tense: ConditionTense,
) -> Option<(&'static str, usize)> {
    let third = tokens.get(base)?;
    let cond = match tense {
        ConditionTense::Past => "그랬다면",
        ConditionTense::Present => "그렇다면",
    };
    match (suru.surface.as_ref(), third.surface.as_ref()) {
        ("し", "たら") if third.is_lemma(pos::AUX_VERB, "たら") => Some((cond, base + 1)),
        ("すれ", "ば") if third.is(pos::CONJUNCTIVE_PARTICLE) => Some((cond, base + 1)),
        ("する", "と") if third.is(pos::PARTICLE) => Some((cond, base + 1)),
        ("し", "て")
            if third.is(pos::CONJUNCTIVE_PARTICLE)
                && tokens.get(base + 1).is_some_and(|mo| mo.is_surface(pos::BINDING_PARTICLE, "も")) =>
        {
            Some(concession_after_temo(tokens, base + 2, tense))
        }
        _ => None,
    }
}

fn concession_after_temo(
    tokens: &[Token],
    after: usize,
    tense: ConditionTense,
) -> (&'static str, usize) {
    let (plain, polite) = match tense {
        ConditionTense::Past => ("그랬다 해도", "그랬다 해도요"),
        ConditionTense::Present => ("그렇다 해도", "그렇다 해도요"),
    };
    if tokens.get(after).is_some_and(|desu| desu.is_copula(CopulaForm::Polite)) {
        let ka = tokens.get(after + 1).is_some_and(|ka| ka.is_surface(pos::FINAL_PARTICLE, "か"));
        if ka || tokens.get(after + 1).is_none_or(is_punctuation) {
            return (polite, after + 1 + usize::from(ka));
        }
    }
    (plain, after)
}

pub(in crate::transfer) fn orphan_da_to_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<OrphanComma> {
    let (da, to, hearsay_final) = match bunsetsu::span_tokens(tokens, &segment.span) {
        [da, to] => (da, to, None),
        [da, to, last] => (da, to, Some(last)),
        _ => return None,
    };
    if !is_orphan_da_terminal(da)
        || !to.is_enumeration_to()
    {
        return None;
    }
    let start = segment.span.start;
    let end = segment.span.end;
    if let Some(previous) = start.checked_sub(1).map(|index| &tokens[index])
        && (!is_punctuation(previous) || is_closing_bracket_punct(&previous.surface))
    {
        return None;
    }
    let next = tokens.get(end);
    let breaks = next.is_none_or(|next| {
        is_punctuation(next) || matches!(next.surface.as_ref(), "ぉ" | "ぅ" | "ぁ" | "っ")
    });
    if let Some(last) = hearsay_final {
        let hearsay = breaks && last.is(pos::FINAL_PARTICLE) && grammar::predicate_chain::is_hearsay_final(last);
        return hearsay.then_some(OrphanComma::Word(HEARSAY_STANDALONE));
    }
    let quote_verb = next.is_some_and(|verb| {
        verb.is(pos::VERB) && semantic_class::has_sym(verb.lemma.sym(), SemClass::QuoteVerbOrphan)
    });
    if !(breaks || quote_verb) {
        return None;
    }
    let after_ellipsis = start.checked_sub(1).is_some_and(|index| {
        !origins.token_cue(tokens, index, TokenCue::Vacant)
            && is_ellipsis_run(&tokens[index].surface)
    });
    Some(if after_ellipsis && breaks {
        OrphanComma::quote_josa()
    } else {
        OrphanComma::Word(QUOTE_JOSA)
    })
}

struct ToSite<'a> {
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    previous: Option<&'a Token>,
    next: Option<&'a Token>,
    next_is_break: bool,
    after_comma: bool,
    at_sentence_start: bool,
    after_open_bracket: bool,
    before_previous: Option<&'a Token>,
}

impl<'a> ToSite<'a> {
    fn new(origins: Origins<'a>, tokens: &'a [Token], segment: &'a Bunsetsu) -> Self {
        let neighbours = Neighbours::around(tokens, &segment.span);
        Self {
            tokens,
            segment,
            previous: neighbours.previous,
            next: neighbours.next,
            next_is_break: neighbours.next_is_punctuation(),
            after_comma: neighbours.after_comma(),
            at_sentence_start: segment.span.start == 0
                || is_sentence_stop_at(origins, tokens, segment.span.start - 1),
            after_open_bracket: neighbours.after_open_bracket(),
            before_previous: neighbours.before_previous,
        }
    }

    fn after_interjection(&self) -> Option<OrphanComma> {
        (self.after_comma
            && self.next_is_break
            && self.before_previous.is_some_and(|interjection| {
                interjection.is(pos::INTERJECTION)
                    && semantic_class::has_sym(
                        interjection.surface.sym(),
                        SemClass::OrphanInterjSevenSurface,
                    )
            }))
        .then_some(OrphanComma::Word("음"))
    }

    fn say_after_opening(&self) -> Option<OrphanComma> {
        let (tokens, end, previous, after_comma) = (self.tokens, self.segment.span.end, self.previous, self.after_comma);
        if (self.at_sentence_start || self.after_open_bracket || after_comma)
            && let Some(iu) = self.next
            && iu.is_say_verb()
            && iu.form.is(JaForm::Terminal)
            && let Some(after_iu) = tokens.get(end + 1)
        {
            let sa = usize::from(
                tokens.get(end + 2).is_some_and(|sa| sa.is_surface(pos::FINAL_PARTICLE, "さ")),
            );
            if is_ka_particle(after_iu)
                && !(after_comma
                    && !tokens[end + 2 + sa..]
                        .iter()
                        .take_while(|rest| !rest.is(pos::PERIOD))
                        .any(|rest| !is_punctuation(rest)))
                && !(after_comma && say_ka_closes_sentence(tokens, end))
            {
                return Some(OrphanComma::WordAbsorbing("그보다", 2 + sa));
            }
            if !after_comma
                && iu.surface.as_ref() == "いう"
                && previous.is_none_or(|previous| {
                    previous.is(pos::BRACKET_OPEN) || matches!(previous.surface.as_ref(), "。" | ".")
                })
                && after_iu.is(pos::PARTICLE)
                && after_iu.surface.as_ref() == "と"
            {
                return Some(OrphanComma::WordAbsorbing("그러니까", 2));
            }
        }
        None
    }

    fn start_say_reading(&self, iu: &Token) -> Option<OrphanComma> {
        let (tokens, end) = (self.tokens, self.segment.span.end);
        let third = tokens.get(end + 1);
        let fourth = tokens.get(end + 2);
        if iu.surface.as_ref() == "いっ"
            && third.is_some_and(|ta| ta.is_ta_aux())
            && fourth
                .is_some_and(|tokoro| tokoro.is(pos::NOUN) && tokoro.lemma.as_ref() == "所")
        {
            return Some(OrphanComma::WordAbsorbing("라는", 2));
        }
        if iu.form.is(JaForm::Terminal)
            && third.is_some_and(|ka| ka.is_surface(pos::FINAL_PARTICLE, "か"))
        {
            return Some(OrphanComma::WordAbsorbing("그보다", 2));
        }
        self.adnominal_say_reading(iu)
    }

    fn adnominal_say_reading(&self, iu: &Token) -> Option<OrphanComma> {
        if !iu.form.is(JaForm::Adnominal) || !iu.conjugation_type.is(ctype::GODAN) {
            return None;
        }
        let (tokens, end) = (self.tokens, self.segment.span.end);
        let is_de = |token: &Token| {
            token.surface.as_ref() == "で"
                && (token.is(pos::CASE_PARTICLE) || token.is_da_aux())
        };
        let named = tokens.get(end + 1)?;
        let reason_noun = named.is(pos::NOUN)
            && semantic_class::has_exact_lemma(named, SemClass::OrphanKotoToku);
        if reason_noun
            && tokens.get(end + 2).is_some_and(is_de)
            && !tokens.get(end + 3).is_some_and(|after| {
                after.is(pos::PARTICLE) || after.is(pos::AUX_VERB) || after.is(pos::VERB)
            })
        {
            return Some(OrphanComma::WordAbsorbing("그래서", 3));
        }
        let names_noun = (!named.is(pos::PARTICLE) && !named.is(pos::AUX_VERB))
            || named.is_surface(pos::NOMINALIZING_PARTICLE, "の");
        names_noun.then_some(OrphanComma::WordAbsorbing("라는", 1))
    }

    fn sentence_start_tte_reading(&self) -> Option<OrphanComma> {
        let follows_break_mark = self.previous.is_some_and(is_break_mark_token);
        let iu = self
            .next
            .filter(|next| self.at_sentence_start && !follows_break_mark && next.is_say_verb())?;
        self.adnominal_say_reading(iu)
    }

    fn sentence_start_reading(&self) -> Option<OrphanComma> {
        if !self.at_sentence_start {
            return None;
        }
        let (tokens, end, next) = (self.tokens, self.segment.span.end, self.next);
        if let Some(iu) = next
            && iu.is_say_verb()
            && let Some(reading) = self.start_say_reading(iu)
        {
            return Some(reading);
        }
        if next.is_some_and(|shi| shi.is_lemma(pos::VERB, "為る") && shi.surface.as_ref() == "し")
            && tokens.get(end + 1).is_some_and(|te| te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て"))
            && self.previous.is_some()
        {
            return Some(OrphanComma::WordAbsorbing("로서", 2));
        }
        if next.is_some_and(|next| next.is(pos::COMMA))
            && self.previous.is_none_or(|previous| previous.surface.as_ref() == "。")
        {
            return Some(OrphanComma::Urge("자"));
        }
        None
    }

    fn quote_to(&self, next_kind: Option<BunsetsuKind>) -> Option<OrphanComma> {
        let previous = self.previous?;
        if !is_punctuation(previous)
            || is_closing_bracket_punct(&previous.surface)
            || is_spoken_sign(previous)
            || is_elongation_surface(&previous.surface)
        {
            return None;
        }
        let long_mark_next = self.next.is_some_and(|next| is_elongation_surface(&next.surface));
        let follows_ok = match next_kind {
            Some(BunsetsuKind::Predicate) => !self.after_comma,
            Some(BunsetsuKind::Nominal | BunsetsuKind::Adverbial) => true,
            _ => false,
        };
        let quote_ok = !long_mark_next && (self.next_is_break || follows_ok);
        if !quote_ok {
            return None;
        }
        Some(if previous.is_question_or_exclaim_mark() {
            OrphanComma::quote_josa()
        } else {
            OrphanComma::Word(QUOTE_JOSA)
        })
    }
}

pub(in crate::transfer) fn orphan_to_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    next_kind: Option<BunsetsuKind>,
) -> Option<OrphanComma> {
    let [to] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return None;
    };
    let site = ToSite::new(origins, tokens, segment);
    if to.is_tte_surface_quote() {
        return site.sentence_start_tte_reading();
    }
    if !to.is_surface(pos::CASE_PARTICLE, "と") {
        return None;
    }
    site.after_interjection()
        .or_else(|| site.say_after_opening())
        .or_else(|| site.sentence_start_reading())
        .or_else(|| site.quote_to(next_kind))
}

pub(in crate::transfer) fn orphan_quote_before_say(
    tokens: &[Token],
    segment: &Bunsetsu,
    next: &grammar::NextContext<'_>,
) -> Option<OrphanComma> {
    let [particle] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return None;
    };
    let say = next.content_first_token?;
    let after_say = next.content_second_token.or(next.function_first_token);
    let quotes_say = (particle.is_quote_particle() || particle.is_tte_surface_quote())
        && say.is_say_verb()
        && !after_say.is_some_and(is_ka_particle);
    quotes_say.then(OrphanComma::quote_josa)
}

pub(in crate::transfer) fn orphan_nado_to_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
    next: &grammar::NextContext<'_>,
) -> Option<OrphanComma> {
    let [nado, to, rest @ ..] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return None;
    };
    if !nado.is_lemma(pos::ADVERBIAL_PARTICLE, "など") || !to.is_surface(pos::CASE_PARTICLE, "と") {
        return None;
    }
    let end = segment.span.end;
    let previous = segment.span.start.checked_sub(1).map(|index| &tokens[index]);
    let at_start = previous.is_none_or(|p| p.is(pos::PERIOD) || p.is(pos::BRACKET_OPEN));
    let attached = previous.is_some_and(|p| {
        is_closing_bracket_punct(&p.surface)
            || is_break_mark_at(origins, tokens, segment.span.start - 1)
    });
    let verb_follows = next.quote.nante_quote() || next.quote.licenses_tte_quote();
    let attach = |with_coda: &'static str, without_coda: &'static str| {
        if attached { OrphanComma::Josa(with_coda, without_coda) } else { OrphanComma::Word(without_coda) }
    };
    match rest {
        [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => Some(attach("이라고는", "라고는")),
        [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => Some(attach("이라고도", "라고도")),
        [] => {
            let iu = tokens.get(end).filter(|t| {
                t.is(pos::VERB)
                    && t.lemma.as_ref() == "言う"
                    && t.form.is(JaForm::Adnominal)
                    && t.conjugation_type.is(ctype::GODAN)
            });
            if iu.is_some() {
                return Some(if attached {
                    OrphanComma::JosaAbsorbingIu("이라는", "라는")
                } else {
                    OrphanComma::WordAbsorbing("라는", 1)
                });
            }
            if verb_follows {
                Some(attach("이라고", "라고"))
            } else if at_start {
                Some(OrphanComma::Word("라며"))
            } else {
                Some(attach("이라는 둥", "라는 둥"))
            }
        }
        _ => None,
    }
}

pub(in crate::transfer) fn orphan_tteka_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<OrphanComma> {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let (tte, ka, sa) = match span {
        [tte, ka] => (tte, ka, None),
        [tte, ka, sa] => (tte, ka, Some(sa)),
        _ => return None,
    };
    if !semantic_class::has_sym(tte.surface.sym(), SemClass::ParticleTteSurface)
        || !(tte.is(pos::AUX_VERB) || tte.is(pos::PARTICLE))
        || !ka.is(pos::PARTICLE)
        || ka.surface.as_ref() != "か"
        || sa.is_some_and(|sa| !sa.is(pos::PARTICLE) || sa.surface.as_ref() != "さ")
    {
        return None;
    }
    let previous = segment.span.start.checked_sub(1);
    previous
        .is_none_or(|index| {
            is_sentence_stop_at(origins, tokens, index)
                || tokens[index].is(pos::COMMA)
                || tokens[index].is(pos::BRACKET_OPEN)
        })
        .then_some(OrphanComma::Word("그보다"))
}

struct KanaSite<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    neighbours: Neighbours<'a>,
    start: usize,
    end: usize,
}

impl KanaSite<'_> {
    fn next_is_comma(&self) -> bool {
        self.neighbours.next.is_some_and(|next| next.is(pos::COMMA))
    }

    fn next_is_break(&self) -> bool {
        self.neighbours.next_is_punctuation()
    }

    fn after_next_is_break(&self) -> bool {
        self.tokens.get(self.end + 1).is_none_or(is_punctuation)
    }
}

pub(in crate::transfer) fn orphan_kana_translation(
    origins: Origins,
    tokens: &[Token],
    segment: &Bunsetsu,
) -> Option<OrphanComma> {
    let [only] = bunsetsu::span_tokens(tokens, &segment.span) else {
        return None;
    };
    let neighbours = Neighbours::around(tokens, &segment.span);
    if neighbours.previous.is_some_and(|previous| !is_non_closing_punct(previous) || is_spoken_sign(previous)) {
        return None;
    }
    let site = KanaSite {
        origins,
        tokens,
        neighbours,
        start: segment.span.start,
        end: segment.span.end,
    };
    if only.surface.as_ref() == "っと" && site.next_is_break() {
        return Some(OrphanComma::Word("음"));
    }
    if only.is_surface(pos::BINDING_PARTICLE, "も") {
        return kana_mo(&site);
    }
    if only.is_lemma(pos::BINDING_PARTICLE, "は") {
        return kana_ha(&site);
    }
    kana_na(only, &site)
}

fn kana_mo(site: &KanaSite<'_>) -> Option<OrphanComma> {
    let next = site.neighbours.next;
    if next.is_some_and(|next| next.surface.as_ref() == "少し") {
        return Some(OrphanComma::WordAbsorbing("조금 더", 1));
    }
    if site.next_is_comma() {
        let after = site.tokens.get(site.end + 1);
        if after.is_some_and(|after| {
            after.surface.starts_with('も')
                || semantic_class::has_sym(after.surface.sym(), SemClass::OrphanUUuSurface)
        }) {
            return None;
        }
        let state = after.is_some_and(|after| {
            after.is(pos::NOUN) || after.is(pos::ADJECTIVAL_NOUN) || after.is(pos::ADJECTIVE)
        });
        return Some(OrphanComma::Word(if state { "이제" } else { "정말" }));
    }
    if let Some(oh) = next
        && oh.is(pos::INTERJECTION)
        && oh.surface.starts_with('お')
        && oh.surface.chars().all(|c| matches!(c, 'お' | 'ぉ' | 'っ' | 'ー'))
        && site.after_next_is_break()
    {
        return Some(OrphanComma::WordAbsorbing("정말", 1));
    }
    site.next_is_break().then_some(OrphanComma::Word("정말"))
}

fn kana_ha_after_ellipsis(site: &KanaSite<'_>) -> Option<OrphanComma> {
    let tokens = site.tokens;
    if !site.neighbours.previous.is_some_and(is_ellipsis_leader_or_dot) || !site.next_is_comma() {
        return None;
    }
    let mut host = site.start;
    while host > 0 && is_ellipsis_leader_or_dot(&tokens[host - 1]) {
        host -= 1;
    }
    (host > 0 && tokens[host - 1].is_noun_or_pronoun()).then_some(OrphanComma::Copula("은", "는"))
}

fn kana_ha(site: &KanaSite<'_>) -> Option<OrphanComma> {
    if let Some(orphan) = kana_ha_after_ellipsis(site) {
        return Some(orphan);
    }
    let neighbours = site.neighbours;
    if neighbours.after_comma() && neighbours.before_previous.is_some_and(Token::is_noun_or_pronoun) {
        return None;
    }
    let next = neighbours.next;
    if let Some(uttu) = next
        && uttu.is(pos::INTERJECTION)
        && uttu.surface.as_ref() == "うっ"
    {
        return Some(OrphanComma::WordAbsorbing("하읏", 1));
    }
    let short_sound = next.is_some_and(|sound| {
        !site.origins.token_cue(site.tokens, site.end, TokenCue::Vacant)
            && sound.surface.chars().count() <= 2
            && sound.surface.chars().all(crate::kana::is_kana_char)
            && site.after_next_is_break()
    });
    (site.next_is_break() || short_sound || next.is_some_and(|next| next.is(pos::INTERJECTION)))
        .then_some(OrphanComma::Word("하"))
}

fn kana_na(only: &Token, site: &KanaSite<'_>) -> Option<OrphanComma> {
    let Neighbours { previous, next, .. } = site.neighbours;
    if only.is_surface(pos::FINAL_PARTICLE, "な")
        && previous.is_none()
        && next.is_some_and(|next| next.is_question_or_exclaim_mark())
    {
        return Some(OrphanComma::Word("뭐"));
    }
    (only.is(pos::FINAL_PARTICLE)
        && only.lemma.as_ref() == "な"
        && previous.is_some_and(|previous| previous.is(pos::PERIOD))
        && next.is_some_and(|next| next.is_question_mark()))
    .then_some(OrphanComma::Word("그치"))
}

pub(in crate::transfer) fn orphan_bakari_translation(tokens: &[Token], segment: &Bunsetsu) -> Option<OrphanComma> {
    let span = bunsetsu::span_tokens(tokens, &segment.span);
    let (bakari, josa) = match span {
        [bakari] => (bakari, None),
        [bakari, josa] => (bakari, Some(josa)),
        _ => return None,
    };
    if !bakari.is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり") || bakari.has_wave_dash() {
        return None;
    }
    let fact = |cond: OrphanSiteCond| {
        cond == OrphanSiteCond::WaParticle
            && josa.is_some_and(|token| token.is_lemma(pos::BINDING_PARTICLE, "は"))
    };
    let input = BakariJosaRowIn { josa, fact: fact_cell(&fact) };
    let text = selected_word(ORPHAN_BAKARI_JOSA_REF, &input)?;
    let start = segment.span.start;
    let mut host = start;
    while host > 0 && (tokens[host - 1].is(pos::COMMA) || is_ellipsis_leader_or_dot(&tokens[host - 1])) {
        host -= 1;
    }
    if host == 0 || host == start || !tokens[host - 1].is_noun_or_pronoun() {
        return None;
    }
    if josa.is_none() && tokens.get(segment.span.end).is_some_and(|next| !is_punctuation(next)) {
        return None;
    }
    Some(OrphanComma::Word(text))
}
