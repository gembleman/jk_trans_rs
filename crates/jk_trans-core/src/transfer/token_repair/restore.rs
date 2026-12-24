use jk_trans_text::kana_char::is_katakana_spelling;
use crate::token::{CType, joined_surface, pos};
use crate::ja_form::CForm;
use super::*;
use crate::transfer::is_punctuation;

struct KatakanaSymbolRun {
    head: usize,
    end: usize,
    core: String,
    single_char: bool,
}

impl KatakanaSymbolRun {
    fn starting_at(tokens: &SlottedTokens, document: &NormalizedDocument, head: usize) -> Self {
        let core: String = tokens[head].surface.chars().filter(|&c| c != 'ー').collect();
        let single_char = core.chars().count() == 1;
        let limit = if single_char { tokens.len() } else { head + 1 };
        let end = tokens.joined_run_end(document, head, limit, continues_katakana_run);
        Self { head, end, core, single_char }
    }

    fn reads_as_noun(&self, tokens: &SlottedTokens, document: &NormalizedDocument) -> bool {
        if self.end > self.head + 1 {
            return !(is_particle_katakana(&self.core) && follows_content_word(tokens, document, self.head));
        }
        let before_middle_dot = tokens.get(self.end).is_some_and(|next| matches!(next.surface.as_ref(), "·" | "・"));
        (!self.single_char || (is_sound_katakana(&self.core) && stands_alone(tokens, document, self.head)))
            && !before_middle_dot
    }
}

fn opens_katakana_symbol_run(head: &Token) -> bool {
    head.is(pos::SYMBOL) && is_katakana_spelling(&head.surface) && !head.surface.starts_with('ー')
}

fn continues_katakana_run(token: &Token) -> bool {
    let symbol_like = token.is(pos::NOUN)
        || token.is(pos::SYMBOL)
        || token.surface.chars().all(|c| c == 'ー');
    symbol_like && is_katakana_spelling(&token.surface)
}

fn is_particle_katakana(text: &str) -> bool {
    matches!(text, "ノ" | "ハ" | "ニ" | "ヲ" | "カ" | "ガ" | "デ" | "ト" | "モ" | "ヘ" | "ナ" | "ダ")
}

fn is_sound_katakana(text: &str) -> bool {
    matches!(text, "ン" | "ア" | "イ" | "ウ" | "エ" | "オ" | "ァ" | "ィ" | "ゥ" | "ェ" | "ォ" | "ッ")
}

fn follows_content_word(tokens: &SlottedTokens, document: &NormalizedDocument, index: usize) -> bool {
    index > 0
        && !tokens.gap_before(document, index)
        && (tokens[index - 1].is(pos::NOUN)
            || tokens[index - 1].is(pos::PRONOUN)
            || tokens[index - 1].is(pos::VERB)
            || tokens[index - 1].is(pos::ADJECTIVE)
            || tokens[index - 1].is(pos::ADJECTIVAL_NOUN)
            || tokens[index - 1].is(pos::AUX_VERB)
            || tokens[index - 1].is(pos::SUFFIX))
}

fn stands_alone(tokens: &SlottedTokens, document: &NormalizedDocument, index: usize) -> bool {
    index == 0
        || tokens.gap_before(document, index)
        || is_punctuation(&tokens[index - 1])
        || tokens[index - 1].is_slot()
        || is_katakana_spelling(&tokens[index - 1].surface)
}

fn merge_into_katakana_noun(tokens: &mut SlottedTokens, head: usize, end: usize) {
    let surface = joined_surface(&tokens[head..end]).into_owned();
    let noun = &mut tokens[end - 1];
    noun.surface = surface.as_str().into();
    noun.lemma = surface.as_str().into();
    noun.kana = surface.as_str().into();
    noun.pos = pos!("名詞-普通名詞-一般");
    noun.conjugation_type = CType::EMPTY;
    noun.form = CForm::EMPTY;
    for blank in head..end - 1 {
        tokens.vacate_moved_into(blank, end - 1);
    }
}

pub fn retag_katakana_symbols(tokens: &mut SlottedTokens, document: &NormalizedDocument) {
    let mut index = 0;
    while index < tokens.len() {
        if !opens_katakana_symbol_run(&tokens[index]) {
            index += 1;
            continue;
        }
        let run = KatakanaSymbolRun::starting_at(tokens, document, index);
        if run.reads_as_noun(tokens, document) {
            merge_into_katakana_noun(tokens, run.head, run.end);
        }
        index = run.end;
    }
}

pub const N_TOKO_LEMMA: &str = "#ん所";
