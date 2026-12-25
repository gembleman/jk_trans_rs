use jk_trans_text::letters;
use crate::token::pos;
use crate::token::TokenText;

use crate::Token;
use crate::analysis::noun_excess::read_noun_excess;
use crate::analysis::renyou_repeat::read_renyou_repeat;
use crate::analysis::verb_excess::read_verb_excess;
use crate::transfer::normalize::NormalizedToken;
use crate::transfer::band_plan::analysis_plan;
use crate::transfer::rewrite_syntax::band_order::{AnalysisRust, Step};
use crate::transfer::rewrite_table::{AnalysisCandidates, analysis_band};
use jk_trans_text::kana_char::katakana_to_hiragana;

const LICK_CHARS: &str = "れろるりゅちょゃぷぬずぞじぢぶぇえぉおうぅぁっんー〜";
const LICK_TOKEN_LIMIT: usize = 12;

type Reading = fn(&[NormalizedToken]) -> Option<Vec<NormalizedToken>>;

pub fn repair_analysis(tokens: Vec<NormalizedToken>) -> Vec<NormalizedToken> {
    let mut candidates: Option<AnalysisCandidates> = None;
    let repaired = analysis_plan().iter().fold(tokens, |tokens, step| match *step {
        Step::Band(band) => analysis_band(tokens, band, &mut candidates),
        Step::Stable(band) => {
            let mut tokens = tokens;
            loop {
                let before = tokens.len();
                tokens = analysis_band(tokens, band, &mut candidates);
                if tokens.len() >= before {
                    return tokens;
                }
            }
        }
        Step::Rust(rust) => {
            let readings: &[Reading] = match rust {
                AnalysisRust::MergeLickOnomatopoeia => &[merge_lick_onomatopoeia],
                AnalysisRust::ReadNounExcess => &[read_verb_excess, read_noun_excess],
                AnalysisRust::ReadRenyouRepeat => &[read_renyou_repeat],
            };
            readings.iter().fold(tokens, |tokens, reading| match reading(&tokens) {
                Some(reread) => {
                    candidates = None;
                    reread
                }
                None => tokens,
            })
        }
    });
    split_contracted_de_wa(repaired)
}

const CONTRACTED_DE_WA: &str = "じゃ";

pub fn is_de_wa_half(source: &str, surface: &str) -> bool {
    (source == &CONTRACTED_DE_WA[.."じ".len()] && surface == "で")
        || (source.starts_with('ゃ') && surface == "は")
}

fn split_contracted_de_wa(tokens: Vec<NormalizedToken>) -> Vec<NormalizedToken> {
    if !(0..tokens.len()).any(|index| contracts_de_wa(&tokens, index)) {
        return tokens;
    }
    let mut result = Vec::with_capacity(tokens.len() + 1);
    for index in 0..tokens.len() {
        if contracts_de_wa(&tokens, index) {
            result.extend(de_wa(&tokens[index]));
        } else {
            result.push(tokens[index].clone());
        }
    }
    result
}

fn contracts_de_wa(tokens: &[NormalizedToken], index: usize) -> bool {
    let fused = &tokens[index];
    if !fused.token.surface.starts_with(CONTRACTED_DE_WA)
        || fused.token.lemma.sense_free() != "で"
        || index == 0
        || !adjacent(tokens, index - 1)
    {
        return false;
    }
    let host = &tokens[index - 1].token;
    let ends_noun = host.is(pos::NOUN) || host.is(pos::SUFFIX);
    let joins = if fused.token.is(pos::CONJUNCTION) {
        ends_noun
    } else {
        fused.token.is(pos::CASE_PARTICLE)
            && (ends_noun || host.is(pos::PRONOUN) || host.is(pos::PARTICLE))
    };
    joins && opens_predicate_phrase(&tokens[index + 1..])
}

fn opens_predicate_phrase(rest: &[NormalizedToken]) -> bool {
    rest.first().is_some_and(|next| {
        let next = &next.token;
        !(next.is(pos::SUPPLEMENTARY_SYMBOL)
            || next.is(pos::PARTICLE)
            || next.is(pos::AUX_VERB)
            || next.is(pos::CONJUNCTION)
            || next.has_nai_or_aru_lemma())
    })
}

fn de_wa(fused: &NormalizedToken) -> [NormalizedToken; 2] {
    let start = fused.source_range.start;
    let middle = start + "じ".len();
    let particle = |surface: &str, pos, kana: &str, pron: &str, range| NormalizedToken {
        token: Token {
            surface: surface.into(),
            lemma: surface.into(),
            pos,
            kana: kana.into(),
            lemma_kana: kana.into(),
            pron: pron.into(),
            goshu: "和",
            orth_base: surface.into(),
            ..Token::default()
        },
        source_range: range,
    };
    [
        particle("で", pos!("助詞-格助詞"), "デ", "デ", start..middle),
        particle("は", pos!("助詞-係助詞"), "ハ", "ワ", middle..fused.source_range.end),
    ]
}

fn merge_lick_onomatopoeia(tokens: &[NormalizedToken]) -> Option<Vec<NormalizedToken>> {
    if !(0..tokens.len()).any(|index| lick_len(tokens, index).is_some()) {
        return None;
    }
    let mut result = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        if let Some(length) = lick_len(tokens, index) {
            result.push(lick_interjection(&tokens[index..index + length]));
            index += length;
        } else {
            result.push(tokens[index].clone());
            index += 1;
        }
    }
    Some(result)
}

fn lick_interjection(parts: &[NormalizedToken]) -> NormalizedToken {
    let surface: TokenText = parts.iter().map(|t| t.token.surface.as_ref()).collect::<String>().into();
    NormalizedToken {
        token: Token {
            pos: pos!("感動詞-一般"),
            surface: surface.clone(),
            lemma: surface.into(),
            kana: parts.iter().map(|t| t.token.kana.as_ref()).collect::<String>().into(),
            ..Token::default()
        },
        source_range: parts[0].source_range.start..parts[parts.len() - 1].source_range.end,
    }
}

fn lick_len(tokens: &[NormalizedToken], index: usize) -> Option<usize> {
    let body = lick_body_start(tokens, index)?;
    if !can_head_lick(tokens, body) {
        return None;
    }
    let mut text = String::new();
    if body > index {
        text.push('ん');
    }
    longest_wet_end(tokens, body, text).map(|end| end - index)
}

fn lick_body_start(tokens: &[NormalizedToken], index: usize) -> Option<usize> {
    let first = &tokens[index].token;
    if first.surface.as_ref() == "ん"
        && (first.is(pos::PARTICLE) || first.is(pos::AUX_VERB))
        && is_boundary_before(tokens, index)
        && index + 1 < tokens.len()
        && adjacent(tokens, index)
    {
        Some(index + 1)
    } else {
        is_boundary_before(tokens, index).then_some(index)
    }
}

fn can_head_lick(tokens: &[NormalizedToken], body: usize) -> bool {
    let head = crate::kana::kana_to_hiragana(tokens[body].token.surface.as_ref());
    head.starts_with('れ')
        || (head.starts_with(['る', 'ず', 'ぬ']) && !is_attached_to_word(tokens, body))
}

fn is_attached_to_word(tokens: &[NormalizedToken], index: usize) -> bool {
    index > 0
        && adjacent(tokens, index - 1)
        && tokens[index - 1].token.surface.chars().last().is_some_and(|c| letters::is_alphanumeric(c) && c != 'ん')
}

fn longest_wet_end(tokens: &[NormalizedToken], body: usize, mut text: String) -> Option<usize> {
    let mut longest = None;
    for last in body..tokens.len().min(body + LICK_TOKEN_LIMIT) {
        if last > body && !adjacent(tokens, last - 1) {
            break;
        }
        text.push_str(tokens[last].token.surface.as_ref());
        if !crate::kana::kana_to_hiragana(&text).chars().all(|c| LICK_CHARS.contains(c)) {
            break;
        }
        if crate::kana::wet_sound(&text).is_some() && is_boundary_after(tokens, last + 1) {
            longest = Some(last + 1);
        }
    }
    longest
}

fn adjacent(tokens: &[NormalizedToken], first: usize) -> bool {
    tokens[first].touches(&tokens[first + 1])
}

fn is_boundary_before(tokens: &[NormalizedToken], index: usize) -> bool {
    index == 0
        || tokens[index - 1].token.is(pos::SUPPLEMENTARY_SYMBOL)
        || tokens[index - 1].token.surface.chars().last().is_some_and(|c| !letters::is_alphanumeric(c))
        || tokens[index - 1].token.is(pos::INTERJECTION)
        || (adjacent(tokens, index - 1) && is_sound_word(&tokens[index - 1]))
}

fn is_boundary_after(tokens: &[NormalizedToken], end: usize) -> bool {
    end >= tokens.len()
        || tokens[end].token.is(pos::SUPPLEMENTARY_SYMBOL)
        || tokens[end].token.surface.chars().next().is_some_and(|c| !letters::is_alphanumeric(c))
        || tokens[end].token.is(pos::INTERJECTION)
        || (adjacent(tokens, end - 1) && is_sound_word(&tokens[end]))
}

fn is_sound_word(t: &NormalizedToken) -> bool {
    let hiragana = || t.token.surface.chars().map(katakana_to_hiragana);
    (t.token.is(pos::ADVERB) || t.token.is(pos::NOUN) || t.token.is(pos::ADJECTIVAL_NOUN))
        && hiragana().all(|c| crate::kana::is_kana_char(c) || c == 'ー')
        && (hiragana().next_back() == Some('っ') || hiragana().any(|c| matches!(c, 'ゅ' | 'ぷ' | 'ぽ' | 'ぱ')))
}
