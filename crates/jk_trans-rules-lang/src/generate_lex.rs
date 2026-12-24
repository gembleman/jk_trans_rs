use jk_trans_rules_ir::value_text::{QuoteFault, quoted};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Tok {
    Ident(String),
    Str(String),
    Punct(&'static str),
    Newline,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub start: usize,
    pub len: usize,
}

pub struct LexError {
    pub start: usize,
    pub len: usize,
    pub message: String,
}

const PUNCTS: [&str; 22] = [
    "->", "==", "!=", "&&", "||", "=>", "++", "..", "[", "]", "{", "}", "(", ")", ",", ":", ";", "@", "|", "!", "=",
    "?",
];

const SINGLE_DOT: &str = ".";

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn read_string(line: &str, start: usize) -> Result<(String, usize), LexError> {
    match quoted(&line[start..]) {
        Ok(read) => Ok((read.text.into_owned(), start + read.len)),
        Err(error) if error.fault == QuoteFault::Unclosed => {
            Err(LexError { start, len: line.len() - start, message: "string is not closed".to_string() })
        }
        Err(error) => {
            let (from, len) = (start + error.range.start, error.range.len());
            Err(LexError { start: from, len, message: error.fault.message() })
        }
    }
}

pub fn tokenize(line: &str) -> Result<Vec<Token>, LexError> {
    let bytes = line.as_bytes();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if byte == b' ' || byte == b'\t' {
            at += 1;
        } else if byte == b'\n' {
            tokens.push(Token { tok: Tok::Newline, start: at, len: 1 });
            at += 1;
        } else if byte == b'"' {
            let (text, end) = read_string(line, at)?;
            tokens.push(Token { tok: Tok::Str(text), start: at, len: end - at });
            at = end;
        } else if is_ident_byte(byte) {
            let len = bytes[at..].iter().take_while(|byte| is_ident_byte(**byte)).count();
            tokens.push(Token { tok: Tok::Ident(line[at..at + len].to_string()), start: at, len });
            at += len;
        } else if let Some(punct) = PUNCTS.iter().find(|punct| line[at..].starts_with(**punct)) {
            tokens.push(Token { tok: Tok::Punct(punct), start: at, len: punct.len() });
            at += punct.len();
        } else if line[at..].starts_with(SINGLE_DOT) {
            tokens.push(Token { tok: Tok::Punct(SINGLE_DOT), start: at, len: 1 });
            at += 1;
        } else {
            let ch = line[at..].chars().next().expect("at is inside the line");
            if ch == '#' {
                let message = "trailing comments are not used (write a comment on its own line)".to_string();
                return Err(LexError { start: at, len: 1, message });
            }
            return Err(LexError { start: at, len: ch.len_utf8(), message: format!("unknown character `{ch}`") });
        }
    }
    Ok(tokens)
}
