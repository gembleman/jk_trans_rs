use jk_trans_text::letters;
use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::POLITE_ENDING;
use crate::token::Token;
use crate::transfer::inflection::Register;

const KEY_CELL: usize = 0;
const STYLE_CELL: usize = 1;
const MAX_KEY_TOKENS: usize = 4;
const ABSTRACT_WORD: &str = "*";
const NUMBER_POS: &str = "数";
const NUMBER_CHARS: &str = "0123456789０１２３４５６７８９〇一二三四五六七八九十百千万億兆.,、";
const LONG_VOWEL_MARK: char = 'ー';
const FIELD_SEPARATOR: char = '|';
const TOKEN_SEPARATOR: &str = " ";

#[derive(Clone, Copy, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum EndingStyle {
    Hapsyo,
    Haeyo,
    Context,
}

impl EndingStyle {
    fn register(self) -> Option<Register> {
        match self {
            EndingStyle::Hapsyo => Some(Register::Hapsyo),
            EndingStyle::Haeyo => Some(Register::Haeyo),
            EndingStyle::Context => None,
        }
    }
}

pub static TABLE: DataTable<HashMap<&'static str, EndingStyle>> = DataTable::new(load_rows);

fn load_rows() -> Result<HashMap<&'static str, EndingStyle>, String> {
    let mut styles = HashMap::default();
    for row in data_table::load_rows(&POLITE_ENDING)? {
        let style = row
            .cell(STYLE_CELL)
            .parse::<EndingStyle>()
            .map_err(|_| row.cell_error(STYLE_CELL, "EndingStyle name"))?;
        if styles.insert(row.cell(KEY_CELL), style).is_some() {
            return Err(row.cell_error(KEY_CELL, "an earlier row has the same ending"));
        }
    }
    Ok(styles)
}

fn is_punctuation(token: &Token) -> bool {
    !token.surface.chars().any(|letter| letters::is_alphanumeric(letter) && letter != LONG_VOWEL_MARK)
}

fn key_text(text: &str) -> String {
    let mut key = String::with_capacity(text.len());
    key.extend(text.chars().filter(|&letter| !letter.is_whitespace() && letter != FIELD_SEPARATOR));
    key
}

struct Signature {
    pos: String,
    lexical: String,
}

impl Signature {
    fn of(token: &Token) -> Self {
        let surface = key_text(&token.surface);
        let number = !surface.is_empty()
            && surface.chars().all(|letter| letter.is_numeric() || NUMBER_CHARS.contains(letter));
        let pos = if number {
            NUMBER_POS
        } else {
            token.pos.as_str().split('-').next().unwrap_or_default()
        };
        let lemma = key_text(token.lemma.untagged_without_gloss());
        let lexical = [lemma.as_ref(), "|", pos, "|", surface.as_ref()].concat();
        Self { pos: pos.to_owned(), lexical }
    }

    fn abstracted(&self) -> Option<String> {
        matches!(
            self.pos.as_str(),
            NUMBER_POS
                | "名詞"
                | "代名詞"
                | "動詞"
                | "形容詞"
                | "形状詞"
                | "副詞"
                | "接尾辞"
                | "接頭辞"
                | "連体詞"
        )
        .then(|| format!("{ABSTRACT_WORD}|{}", self.pos))
    }
}

fn tail_of(tokens: &[Token]) -> Vec<Signature> {
    let end = tokens.iter().rposition(|token| !is_punctuation(token)).map_or(0, |last| last + 1);
    let mut start = end;
    while start > 0 && end - start < MAX_KEY_TOKENS && !is_punctuation(&tokens[start - 1]) {
        start -= 1;
    }
    tokens[start..end].iter().map(Signature::of).collect()
}

fn joined_key(first: &str, rest: &[Signature]) -> String {
    let mut key = first.to_owned();
    for word in rest {
        key.push_str(TOKEN_SEPARATOR);
        key.push_str(&word.lexical);
    }
    key
}

pub fn register_of(tokens: &[Token]) -> Option<Register> {
    let tail = tail_of(tokens);
    let table = TABLE.get();
    (0..tail.len())
        .find_map(|from| {
            let words = &tail[from..];
            let (first, rest) = words.split_first()?;
            let exact = table.get(joined_key(&first.lexical, rest).as_str());
            exact.or_else(|| {
                let abstracted = first.abstracted().filter(|_| !rest.is_empty())?;
                table.get(joined_key(&abstracted, rest).as_str())
            })
        })
        .and_then(|style| style.register())
}
