use jk_trans_text::kana_char::is_kana_or_long_vowel_mark;
use crate::token::{PosClass, pos};
use crate::ja_form::JaForm;
use super::retag::set_word;
use super::*;
use crate::transfer::rewrite_table::cursor::{Skip, next_live, prev_live};

const STRETCH_ONLY: &str = "ーぅぃぇぁぉ〜~";

const TTO_BLANK_HOST_POS: [PosClass; 7] = [
    pos::NOUN,
    pos::PRONOUN,
    pos::ADJECTIVAL_NOUN,
    pos::VERB,
    pos::ADJECTIVE,
    pos::AUX_VERB,
    pos::FINAL_PARTICLE,
];

const TTO_CONTENT_FOLLOWER_POS: [PosClass; 7] = [
    pos::VERB,
    pos::ADJECTIVE,
    pos::ADVERB,
    pos::ADJECTIVAL_NOUN,
    pos::NOUN,
    pos::PRONOUN,
    pos::ADNOMINAL,
];

fn is_any(token: &Token, classes: &[PosClass]) -> bool {
    classes.iter().any(|&class| token.is(class))
}

fn tto_width(tokens: &SlottedTokens, document: &NormalizedDocument, index: usize) -> usize {
    let token = &tokens[index];
    if token.is(pos::PARTICLE) && token.surface.as_ref() == "っと" {
        return 1;
    }
    let to_follows = tokens.get(index + 1).is_some_and(|to| to.is(pos::PARTICLE) && to.surface.as_ref() == "と");
    if token.is(pos::SUPPLEMENTARY_SYMBOL) && token.surface.as_ref() == "っ" && to_follows && !tokens.gap_before(document, index + 1) {
        return 2;
    }
    0
}

struct TtoSite {
    index: usize,
    width: usize,
    end: usize,
    head: usize,
    between_stretch: bool,
    joined: bool,
}

fn tto_site(tokens: &SlottedTokens, document: &NormalizedDocument, index: usize, width: usize) -> TtoSite {
    let mut head = index;
    while head > 0
        && tokens[head - 1].is(pos::SUPPLEMENTARY_SYMBOL)
        && tokens[head - 1].surface.chars().all(|c| STRETCH_ONLY.contains(c))
    {
        head -= 1;
    }
    let between_stretch = next_live(tokens, head, Skip::Unspoken).is_some_and(|at| at < index);
    let joined = head > 0 && !(head..=index).any(|at| tokens.gap_before(document, at));
    TtoSite { index, width, end: index + width, head, between_stretch, joined }
}

fn first_spoken_from(tokens: &[Token], from: usize) -> Option<&Token> {
    next_live(tokens, from, Skip::Unspoken).map(|at| &tokens[at])
}

fn merge_adverb_tto(tokens: &mut SlottedTokens, dictionary: &Dictionary, site: &TtoSite) -> bool {
    if !site.joined {
        return false;
    }
    let host = site.head - 1;
    let surface = tokens[host].surface.to_string();
    let base = surface.trim_end_matches(|c: char| STRETCH_ONLY.contains(c));
    let stretched = base.len() < surface.len() || site.between_stretch;
    if base.is_empty()
        || base == "ふ"
        || !base.chars().all(is_kana_or_long_vowel_mark)
        || !stretched
    {
        return false;
    }
    let word = if base == "ち" { "ちょっと".to_string() } else { format!("{base}っと") };
    if !dictionary.has_exact_pos_entry(&word, "副詞") {
        return false;
    }
    let word = if base == "ちょ" { "ちょっと_延ばし" } else { &word };
    set_word(&mut tokens[host], word, "副詞");
    for token in site.head..site.end {
        tokens.blank_into(token, host);
    }
    true
}

fn is_blank_host(token: &Token) -> bool {
    is_any(token, &TTO_BLANK_HOST_POS)
        && !token.form.is(JaForm::Volitional)
        && !token.is_lemma(pos::AUX_VERB, "う")
}

fn blank_after_host(tokens: &mut SlottedTokens, site: &TtoSite) -> bool {
    let after = first_spoken_from(tokens, site.end);
    if !after.is_none_or(|next| next.is(pos::SUPPLEMENTARY_SYMBOL)) {
        return false;
    }
    let previous = prev_live(tokens, site.index, Skip::Unspoken);
    let Some(host) = previous.filter(|&at| is_blank_host(&tokens[at])) else {
        return false;
    };
    for token in site.index..site.end {
        tokens.blank_into(token, host);
    }
    true
}

fn is_fusable_head(token: &Token, surface: &str, katakana: bool) -> bool {
    let count = surface.chars().count();
    (token.is(pos::ADVERB) || token.is(pos::INTERJECTION) || token.is(pos::NOUN_COMMON))
        && !token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
        && !token.is(pos::NOUN_COMMON_SURU_CAPABLE)
        && surface.chars().all(is_kana_or_long_vowel_mark)
        && (2..=6).contains(&count)
        && !matches!(surface.chars().last(), Some('ッ' | 'っ'))
        && (katakana || token.is(pos::ADVERB) || token.is(pos::INTERJECTION) || surface.ends_with('ー'))
}

fn is_lexical_adverb(token: &Token, surface: &str, dictionary: &Dictionary) -> bool {
    token.is(pos::ADVERB)
        && (dictionary.lookup(surface, "副詞").is_some()
            || !token.lemma.as_str().chars().all(is_kana_or_long_vowel_mark))
}

fn fuse_head_tto(tokens: &mut SlottedTokens, dictionary: &Dictionary, site: &TtoSite) {
    let content_follows =
        first_spoken_from(tokens, site.end).is_some_and(|next| is_any(next, &TTO_CONTENT_FOLLOWER_POS));
    if !site.joined
        || site.between_stretch
        || !(content_follows || tokens[site.head - 1].is(pos::ADVERB))
    {
        return;
    }
    let head = site.head - 1;
    let surface = tokens[head].surface.to_string();
    let katakana = surface.chars().next().is_some_and(|c| ('ァ'..='ヺ').contains(&c));
    if !is_fusable_head(&tokens[head], &surface, katakana)
        || is_lexical_adverb(&tokens[head], &surface, dictionary)
    {
        return;
    }
    let word = format!("{surface}{}", if katakana { 'ッ' } else { 'っ' });
    set_word(&mut tokens[head], &word, "副詞");
    if site.width == 2 {
        tokens.blank_into(site.index, head);
    } else {
        let to = &mut tokens[site.index];
        to.surface = "と".into();
        to.lemma = "と".into();
    }
}

pub fn retag_tto(tokens: &mut SlottedTokens, document: &NormalizedDocument, dictionary: &Dictionary) {
    let mut index = 1;
    while index < tokens.len() {
        let width = tto_width(tokens, document, index);
        if width == 0 {
            index += 1;
            continue;
        }
        let site = tto_site(tokens, document, index, width);
        let consumed = merge_adverb_tto(tokens, dictionary, &site) || blank_after_host(tokens, &site);
        if !consumed {
            fuse_head_tto(tokens, dictionary, &site);
        }
        index = site.end;
    }
}
