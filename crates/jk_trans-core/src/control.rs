use std::borrow::Cow;
use std::ops::Range;

pub const MASK_CHAR: char = '\u{1A}';

pub type ControlSpan = (Range<usize>, &'static str);

pub const CONTROL_POS: &str = "補助記号-一般";

const MIN_SIGIL_NAME_BYTES: usize = 3;

const SPACED_PARTICLES: [&str; 12] =
    ["を", "に", "が", "は", "の", "で", "と", "へ", "も", "から", "まで", "より"];

pub const VALUE_POS: &str = "名詞-普通名詞-一般";

pub struct MaskedLine<'a> {
    pub text: Cow<'a, str>,
    pub controls: Vec<ControlSpan>,
}

impl<'a> MaskedLine<'a> {
    pub fn of(line: &'a str) -> Self {
        let controls = scan_controls(line);
        if controls.is_empty() {
            return Self { text: Cow::Borrowed(line), controls };
        }
        let mut masked = String::with_capacity(line.len());
        let mut copied = 0;
        for (range, _) in &controls {
            masked.push_str(&line[copied..range.start]);
            masked.extend(std::iter::repeat_n(MASK_CHAR, range.len()));
            copied = range.end;
        }
        masked.push_str(&line[copied..]);
        Self { text: Cow::Owned(masked), controls }
    }

    pub fn ranges(&self) -> Vec<Range<usize>> {
        self.controls.iter().map(|(range, _)| range.clone()).collect()
    }
}

fn is_filler(span: &str) -> bool {
    span.chars().all(|character| character == MASK_CHAR)
}

pub fn restore_controls(
    text: &mut Cow<'_, str>,
    line: &str,
    masked: &[ControlSpan],
    protected: &[Range<usize>],
) -> Option<Vec<ControlSpan>> {
    let intact = masked.len() == protected.len()
        && protected.iter().zip(masked).all(|(range, (original, _))| {
            range.len() == original.len() && text.get(range.clone()).is_some_and(is_filler)
        });
    if !intact {
        return None;
    }
    for (range, (original, _)) in protected.iter().zip(masked) {
        text.to_mut().replace_range(range.clone(), &line[original.clone()]);
    }
    Some(protected.iter().zip(masked).map(|(range, (_, pos))| (range.clone(), *pos)).collect())
}

pub fn is_runtime_value(text: &str) -> bool {
    matches!(scan_controls(text).as_slice(), [(range, VALUE_POS)] if *range == (0..text.len()))
}

pub fn scan_controls(text: &str) -> Vec<ControlSpan> {
    let mut found = Vec::new();
    if !text.bytes().any(is_ascii_control_start) {
        return found;
    }
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !is_ascii_control_start(bytes[index]) {
            index += 1;
            continue;
        }
        match control_at(text, index) {
            Some((length, pos)) => {
                found.push((index..index + length, pos));
                index += length;
            }
            None => index += 1,
        }
    }
    found
}

fn control_at(text: &str, index: usize) -> Option<(usize, &'static str)> {
    let (head, rest) = text.split_at(index);
    let preceding = head.bytes().next_back();
    let engine = match rest.as_bytes()[0] {
        b'<' if rest.starts_with("<cf>") => Some("<cf>".len()),
        b'#' if rest.starts_with("#N") => Some("#N".len()),
        b'[' if rest.starts_with("[resetstyle]") => Some("[resetstyle]".len()),
        b'[' if rest.starts_with("[style ") => quoted_end(rest, "]"),
        _ => None,
    };
    if let Some(length) = engine {
        return Some((length, CONTROL_POS));
    }
    let placeholder = match rest.as_bytes()[0] {
        b'<' => element_placeholder(rest),
        b'{' if preceding != Some(b'{') => brace_placeholder(rest),
        b'$' if preceding != Some(b'$') => {
            sigil_placeholder(rest).or_else(|| dollar_variable(head, rest))
        }
        b'_' => macro_local_variable(head, rest),
        b'\\' => escape_placeholder(rest),
        b'%' if !preceding.is_some_and(|byte| byte.is_ascii_digit()) => format_placeholder(rest),
        _ => None,
    };
    placeholder.map(|length| (length + spaced_particle_gap(&rest[length..]), VALUE_POS))
}

fn spaced_particle_gap(after: &str) -> usize {
    let spaced = after
        .strip_prefix(' ')
        .is_some_and(|tail| SPACED_PARTICLES.iter().any(|particle| tail.starts_with(particle)));
    usize::from(spaced)
}

fn element_placeholder(rest: &str) -> Option<usize> {
    if !rest[1..].starts_with(|first: char| first.is_ascii_alphabetic()) {
        return None;
    }
    let end = quoted_end(rest, ">")?;
    let element = &rest[..end];
    if element.ends_with("/>") {
        return Some(end);
    }
    if !element.contains('=') {
        return None;
    }
    let name = element[1..].split(|letter: char| letter.is_ascii_whitespace() || letter == '=');
    let name = name.map(|part| part.trim_end_matches('>')).next()?;
    let closer = rest[end..].strip_prefix("</").and_then(|tail| tail.strip_prefix(name));
    Some(match closer {
        Some(tail) if tail.starts_with('>') => end + "</>".len() + name.len(),
        _ => end,
    })
}

fn brace_placeholder(rest: &str) -> Option<usize> {
    let stop = rest[1..].find(['{', '}'])? + 1;
    if !rest[stop..].starts_with('}') || rest[stop..].starts_with("}}") {
        return None;
    }
    let inner = &rest[1..stop];
    let (name, format) = inner.split_once(':').unwrap_or((inner, ""));
    let named = !name.is_empty()
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'));
    (named && format.bytes().all(|byte| byte.is_ascii_graphic())).then_some(stop + 1)
}

fn sigil_placeholder(rest: &str) -> Option<usize> {
    let body = &rest[1..];
    let length = body
        .bytes()
        .take_while(|&byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        .count();
    let named = length >= MIN_SIGIL_NAME_BYTES
        && body[..length].bytes().any(|byte| byte.is_ascii_uppercase());
    (named && body[length..].starts_with('$')).then_some(length + "$$".len())
}

fn inside_macro(head: &str) -> bool {
    head.rfind("<<").is_some_and(|open| !head[open..].contains(">>"))
}

fn dollar_variable(head: &str, rest: &str) -> Option<usize> {
    if head.ends_with(|last: char| last.is_ascii_alphanumeric()) {
        return None;
    }
    variable_length(head, &rest[1..]).map(|length| length + "$".len())
}

fn macro_local_variable(head: &str, rest: &str) -> Option<usize> {
    if head.ends_with(char::is_alphanumeric) || !inside_macro(head) {
        return None;
    }
    variable_length(head, &rest[1..]).map(|length| length + "_".len())
}

fn variable_length(head: &str, body: &str) -> Option<usize> {
    let first = body.chars().next()?;
    let ascii = first.is_ascii_alphabetic() || first == '_';
    if !ascii && !(first.is_alphabetic() && inside_macro(head)) {
        return None;
    }
    let in_name = |letter: char| {
        let spelled = if ascii { letter.is_ascii_alphanumeric() } else { letter.is_alphanumeric() };
        spelled || letter == '_'
    };
    Some(body.find(|letter| !in_name(letter)).unwrap_or(body.len()))
}

fn escape_placeholder(rest: &str) -> Option<usize> {
    let mut bytes = rest.bytes().skip(1);
    if !bytes.next().is_some_and(|byte| matches!(byte, b'n' | b'N' | b'v' | b'V')) {
        return None;
    }
    if bytes.next() != Some(b'[') {
        return None;
    }
    let digits = bytes.clone().take_while(u8::is_ascii_digit).count();
    (digits > 0 && bytes.nth(digits) == Some(b']')).then_some(digits + "\\n[]".len())
}

fn format_placeholder(rest: &str) -> Option<usize> {
    let short = matches!(rest.as_bytes().get(1), Some(b's' | b'd' | b'1'..=b'9'));
    printf_length(rest).or(short.then_some("%s".len()))
}

fn printf_length(rest: &str) -> Option<usize> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let body = &rest[1..];
    let argument = digits(body);
    let body = if argument > 0 { body[argument..].strip_prefix('$').unwrap_or(body) } else { body };
    let body = body.trim_start_matches(['-', '+', '0', '#']);
    let body = &body[digits(body)..];
    let body = body.strip_prefix('.').map_or(body, |precision| &precision[digits(precision)..]);
    let body = body.trim_start_matches(['h', 'l', 'z']);
    let after = body.strip_prefix(['s', 'd', 'i', 'u', 'f', 'x', 'X', 'g', 'c', '@'])?;
    let stands_alone = !after.starts_with(|next: char| next.is_ascii_alphanumeric());
    stands_alone.then_some(rest.len() - after.len())
}

fn is_ascii_control_start(byte: u8) -> bool {
    matches!(byte, b'<' | b'#' | b'[' | b'{' | b'$' | b'_' | b'\\' | b'%')
}

fn is_markup_bracket(byte: u8) -> bool {
    matches!(byte, b'<' | b'>' | b'[' | b']')
}

fn quoted_end(rest: &str, closer: &str) -> Option<usize> {
    let bytes = rest.as_bytes();
    let mut quote = false;
    let mut index = 1;
    while index < bytes.len() {
        let byte = bytes[index];
        if !byte.is_ascii() && !quote || quote && is_markup_bracket(byte) {
            return None;
        }
        if byte == b'"' {
            quote = !quote;
        } else if !quote {
            if rest[index..].starts_with(closer) {
                return Some(index + closer.len());
            }
            if byte == b'<' {
                return None;
            }
        }
        index += 1;
    }
    None
}
