use std::io::{self, BufRead};

pub const UTF8_BYTE_ORDER_MARK: &str = "\u{feff}";
const UTF16_BYTE_ORDER_MARKS: [[u8; 2]; 2] = [[0xff, 0xfe], [0xfe, 0xff]];
const UTF16_INPUT_ERROR: &str =
    "the input is UTF-16 (it starts with a byte order mark); convert it to UTF-8 and run again";

pub struct InputLine {
    pub text: String,
    pub is_utf8: bool,
}

impl InputLine {
    pub fn utf8(text: String) -> Self {
        Self { text, is_utf8: true }
    }

    fn decode(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(text) => Self::utf8(text),
            Err(error) => Self {
                text: String::from_utf8_lossy(error.as_bytes()).into_owned(),
                is_utf8: false,
            },
        }
    }
}

pub fn strip_byte_order_mark(mut text: String) -> String {
    if text.starts_with(UTF8_BYTE_ORDER_MARK) {
        text.drain(..UTF8_BYTE_ORDER_MARK.len());
    }
    text
}

pub struct LineReader<R> {
    input: R,
    at_start: bool,
}

impl<R: BufRead> LineReader<R> {
    pub fn new(input: R) -> Self {
        Self { input, at_start: true }
    }

    fn read_bytes(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = Vec::new();
        if self.input.read_until(b'\n', &mut bytes)? == 0 {
            return Ok(None);
        }
        if std::mem::take(&mut self.at_start) {
            if UTF16_BYTE_ORDER_MARKS.iter().any(|mark| bytes.starts_with(mark)) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, UTF16_INPUT_ERROR));
            }
            if bytes.starts_with(UTF8_BYTE_ORDER_MARK.as_bytes()) {
                bytes.drain(..UTF8_BYTE_ORDER_MARK.len());
                if bytes.is_empty() {
                    return Ok(None);
                }
            }
        }
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        }
        while bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        Ok(Some(bytes))
    }
}

impl<R: BufRead> Iterator for LineReader<R> {
    type Item = io::Result<InputLine>;

    fn next(&mut self) -> Option<Self::Item> {
        self.read_bytes().map(|line| line.map(InputLine::decode)).transpose()
    }
}
