use std::borrow::Cow;
use std::ops::Range;

const TAG_TRIGGERS: [u8; 4] = [b'<', b'[', b'{', b'\\'];
const ENGINE_POINT_TAG: &str = "<cf>";
const STYLE_NAME: &str = "style";
const RESET_STYLE_TAG: &str = "[resetstyle]";
const SHORT_NAME_BYTES: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Open,
    Close,
    Point,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tag {
    pub at: usize,
    pub raw: Range<usize>,
    pub side: Side,
    pub partner: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkedLine {
    line: String,
    visible: String,
    tags: Vec<Tag>,
}

impl MarkedLine {
    pub fn line(&self) -> &str {
        &self.line
    }

    pub fn visible(&self) -> &str {
        &self.visible
    }

    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    pub fn raw(&self, tag: &Tag) -> &str {
        &self.line[tag.raw.clone()]
    }

    pub fn raw_char_end(&self, visible_char_end: usize) -> usize {
        let visible_end = self
            .visible
            .char_indices()
            .nth(visible_char_end)
            .map_or(self.visible.len(), |(offset, _)| offset);
        let hidden: usize = self
            .tags
            .iter()
            .take_while(|tag| tag.at < visible_end)
            .map(|tag| self.raw(tag).chars().count())
            .sum();
        visible_char_end + hidden
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Syntax {
    Angle,
    Square,
    Brace,
    Escape,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Standing {
    Alone,
    WhenPaired,
    AtLineEdge,
}

struct Candidate<'a> {
    raw: Range<usize>,
    syntax: Syntax,
    side: Side,
    name: &'a str,
    standing: Standing,
    partner: Option<usize>,
}

impl<'a> Candidate<'a> {
    fn open(syntax: Syntax, length: usize, name: &'a str, standing: Standing) -> Self {
        Self { raw: 0..length, syntax, side: Side::Open, name, standing, partner: None }
    }

    fn close(syntax: Syntax, length: usize, name: &'a str) -> Self {
        Self { side: Side::Close, ..Self::open(syntax, length, name, Standing::Alone) }
    }

    fn is_at_bare_edge(&self, line: &str) -> bool {
        line[..self.raw.start].trim().is_empty() || line[self.raw.end..].trim().is_empty()
    }

    fn proves_format(&self, line: &str) -> bool {
        match self.standing {
            Standing::Alone => true,
            Standing::AtLineEdge => self.is_at_bare_edge(line),
            Standing::WhenPaired => false,
        }
    }

    fn closes(&self, opener: &Candidate<'_>) -> bool {
        if opener.syntax != self.syntax {
            return false;
        }
        match self.syntax {
            Syntax::Angle => self.name.is_empty() || opener.name.starts_with(self.name),
            Syntax::Square | Syntax::Brace => opener.name == self.name,
            Syntax::Escape => true,
        }
    }
}

pub fn visible_text(line: &str) -> Cow<'_, str> {
    split(line).map_or(Cow::Borrowed(line), |marked| Cow::Owned(marked.visible))
}

pub fn split(line: &str) -> Option<MarkedLine> {
    if !candidates_of(line).any(|candidate| candidate.proves_format(line)) {
        return None;
    }
    let mut candidates: Vec<_> = candidates_of(line).collect();
    pair(&mut candidates);
    let mut format: Vec<bool> = candidates
        .iter()
        .map(|candidate| candidate.standing == Standing::Alone || candidate.partner.is_some())
        .collect();
    admit_line_edges(line, &candidates, &mut format);
    release_empty_elements(line, &candidates, &mut format);
    format.contains(&true).then(|| build(line, &candidates, &format))
}

fn candidates_of(line: &str) -> impl Iterator<Item = Candidate<'_>> {
    let mut from = 0;
    std::iter::from_fn(move || {
        let is_trigger = |byte: &u8| TAG_TRIGGERS.contains(byte);
        while let Some(offset) = line.as_bytes()[from..].iter().position(is_trigger) {
            let at = from + offset;
            let rest = &line[at..];
            let candidate = match rest.as_bytes()[0] {
                b'<' => angle(rest),
                b'[' => square(rest),
                b'{' => brace(rest),
                _ => escape(rest),
            };
            from = at + 1;
            if let Some(mut candidate) = candidate {
                candidate.raw = at..at + candidate.raw.end;
                from = candidate.raw.end;
                return Some(candidate);
            }
        }
        None
    })
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'@' | b'$' | b'-')
}

fn name_length(text: &str) -> usize {
    text.bytes().take_while(|&byte| is_name_byte(byte)).count()
}

fn starts_name(text: &str) -> bool {
    text.bytes().next().is_some_and(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'@' | b'$'))
}

fn angle(rest: &str) -> Option<Candidate<'_>> {
    if let Some(body) = rest.strip_prefix("</") {
        let length = name_length(body);
        let (name, tail) = body.split_at(length);
        let tail = tail.trim_start();
        let named = name.is_empty() || starts_name(name);
        let end = rest.len() - tail.len() + 1;
        return (named && tail.starts_with('>')).then(|| Candidate::close(Syntax::Angle, end, name));
    }
    let body = &rest[1..];
    if !starts_name(body) {
        return None;
    }
    let (name, tail) = body.split_at(name_length(body));
    if !tail.starts_with(['>', '=', '/', ' ', '\t']) {
        return None;
    }
    let stop = tail.find(['<', '>'])?;
    let attributes = &tail[..stop];
    if !tail[stop..].starts_with('>') || attributes.ends_with('/') {
        return None;
    }
    let end = 1 + name.len() + stop + 1;
    let standing = if name.starts_with(['@', '$']) || &rest[..end] == ENGINE_POINT_TAG {
        Standing::Alone
    } else if attributes.is_empty() && is_short_element_name(name) {
        Standing::AtLineEdge
    } else {
        Standing::WhenPaired
    };
    let side = if &rest[..end] == ENGINE_POINT_TAG { Side::Point } else { Side::Open };
    Some(Candidate { side, ..Candidate::open(Syntax::Angle, end, name, standing) })
}

fn is_short_element_name(name: &str) -> bool {
    name.len() <= SHORT_NAME_BYTES && name.bytes().all(|byte| byte.is_ascii_lowercase())
}

fn square(rest: &str) -> Option<Candidate<'_>> {
    let body = &rest[1..];
    let closing = body.strip_prefix('/');
    let named = closing.unwrap_or(body);
    if !named.bytes().next().is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_') {
        return None;
    }
    let length = named.bytes().take_while(|&byte| byte.is_ascii_alphanumeric() || byte == b'_').count();
    let (name, tail) = named.split_at(length);
    if closing.is_some() {
        let end = 2 + length + 1;
        return tail.starts_with(']').then(|| Candidate::close(Syntax::Square, end, name));
    }
    if rest.starts_with(RESET_STYLE_TAG) {
        return Some(Candidate::close(Syntax::Square, RESET_STYLE_TAG.len(), STYLE_NAME));
    }
    if let Some(length_after_name) = attributed_tag_end(tail) {
        let end = 1 + length + length_after_name;
        return Some(Candidate::open(Syntax::Square, end, name, Standing::Alone));
    }
    if !tail.starts_with([']', ' ', '=', ':']) {
        return None;
    }
    let stop = tail.find(['[', ']'])?;
    if !tail[stop..].starts_with(']') {
        return None;
    }
    let standing = if name == STYLE_NAME { Standing::Alone } else { Standing::WhenPaired };
    Some(Candidate::open(Syntax::Square, 1 + length + stop + 1, name, standing))
}

fn attributed_tag_end(tail: &str) -> Option<usize> {
    let mut rest = tail;
    let mut attributes = 0;
    loop {
        let spaced = rest.trim_start_matches([' ', '\t']);
        if attributes > 0 && spaced.starts_with(']') {
            return Some(tail.len() - spaced.len() + 1);
        }
        if spaced.len() == rest.len() {
            return None;
        }
        rest = after_attribute(spaced)?;
        attributes += 1;
    }
}

fn after_attribute(text: &str) -> Option<&str> {
    if !text.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') {
        return None;
    }
    let value = text[name_length(text)..].strip_prefix('=')?;
    match value.chars().next()? {
        quote @ ('"' | '\'') => value[1..].split_once(quote).map(|(_, after)| after),
        _ => {
            let length = value.find([' ', '\t', '[', ']']).unwrap_or(value.len());
            (length > 0).then(|| &value[length..])
        }
    }
}

fn paired_brace_tag(inner: &str, end: usize) -> Option<Candidate<'_>> {
    let closing = inner.strip_prefix('/');
    let named = closing.unwrap_or(inner);
    let length = named.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (name, value) = named.split_at(length);
    if name.is_empty() {
        return None;
    }
    if closing.is_some() {
        return value.is_empty().then(|| Candidate::close(Syntax::Brace, end, name));
    }
    (value.is_empty() || value.starts_with('='))
        .then(|| Candidate::open(Syntax::Brace, end, name, Standing::WhenPaired))
}

fn brace(rest: &str) -> Option<Candidate<'_>> {
    let body = &rest[1..];
    let stop = body.find(['{', '}'])?;
    if !body[stop..].starts_with('}') {
        return None;
    }
    let inner = &body[..stop];
    let end = stop + 2;
    if !rest[end..].starts_with('}')
        && let Some(tag) = paired_brace_tag(inner, end)
    {
        return Some(tag);
    }
    let (head, payload) = inner.split_once('#')?;
    if head.is_empty() || !head.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'_') {
        return None;
    }
    let annotation = payload.as_bytes();
    if annotation.len() >= 3 && annotation[0] == b'[' && annotation[2] == b']' {
        let point = Candidate::open(Syntax::Brace, end, head, Standing::Alone);
        return Some(Candidate { side: Side::Point, ..point });
    }
    if !head.bytes().all(|byte| byte.is_ascii_uppercase() || byte == b'_') {
        return None;
    }
    if let Some(name) = head.strip_suffix("_B") {
        return Some(Candidate::open(Syntax::Brace, end, name, Standing::Alone));
    }
    head.strip_suffix("_E").map(|name| Candidate::close(Syntax::Brace, end, name))
}

fn escape(rest: &str) -> Option<Candidate<'_>> {
    let body = rest.strip_prefix("\\c[").or_else(|| rest.strip_prefix("\\C["))?;
    let digits = body.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || !body[digits..].starts_with(']') {
        return None;
    }
    let end = rest.len() - body.len() + digits + 1;
    Some(if &body[..digits] == "0" {
        Candidate::close(Syntax::Escape, end, "")
    } else {
        Candidate::open(Syntax::Escape, end, "", Standing::Alone)
    })
}

fn pair(candidates: &mut [Candidate<'_>]) {
    let mut open = Vec::new();
    for index in 0..candidates.len() {
        match candidates[index].side {
            Side::Open => open.push(index),
            Side::Close => {
                let closer = &candidates[index];
                let found = open.iter().rposition(|&at| closer.closes(&candidates[at]));
                if let Some(depth) = found {
                    let opener = open.remove(depth);
                    candidates[opener].partner = Some(index);
                    candidates[index].partner = Some(opener);
                }
            }
            Side::Point => {}
        }
    }
}

fn admit_line_edges(line: &str, candidates: &[Candidate<'_>], format: &mut [bool]) {
    let see_through: Vec<Range<usize>> = candidates
        .iter()
        .zip(format.iter())
        .filter(|(candidate, lifted)| **lifted || candidate.standing == Standing::AtLineEdge)
        .map(|(candidate, _)| candidate.raw.clone())
        .collect();
    let is_blank = |span: Range<usize>| {
        let mut cursor = span.start;
        let inside = see_through.iter().filter(|raw| raw.start >= span.start && raw.end <= span.end);
        for raw in inside {
            if !line[cursor..raw.start].trim().is_empty() {
                return false;
            }
            cursor = raw.end;
        }
        line[cursor..span.end].trim().is_empty()
    };
    for (candidate, admitted) in candidates.iter().zip(format.iter_mut()) {
        if candidate.standing == Standing::AtLineEdge && !*admitted {
            *admitted =
                is_blank(0..candidate.raw.start) || is_blank(candidate.raw.end..line.len());
        }
    }
}

fn release_empty_elements(line: &str, candidates: &[Candidate<'_>], format: &mut [bool]) {
    for (opening, candidate) in candidates.iter().enumerate() {
        let Some(closing) = candidate.partner.filter(|_| candidate.side == Side::Open) else {
            continue;
        };
        let empty = candidate.syntax == Syntax::Angle
            && candidates[closing].raw.start == candidate.raw.end
            && line[candidate.raw.clone()].contains('=');
        if empty {
            format[opening] = false;
            format[closing] = false;
        }
    }
}

fn build(line: &str, candidates: &[Candidate<'_>], format: &[bool]) -> MarkedLine {
    let mut visible = String::with_capacity(line.len());
    let mut tags = Vec::new();
    let mut tag_of = vec![None; candidates.len()];
    let mut cursor = 0;
    for (index, candidate) in candidates.iter().enumerate().filter(|(index, _)| format[*index]) {
        visible.push_str(&line[cursor..candidate.raw.start]);
        cursor = candidate.raw.end;
        tag_of[index] = Some(tags.len());
        tags.push(Tag {
            at: visible.len(),
            raw: candidate.raw.clone(),
            side: candidate.side,
            partner: candidate.partner,
        });
    }
    visible.push_str(&line[cursor..]);
    for tag in &mut tags {
        tag.partner = tag.partner.and_then(|candidate| tag_of[candidate]);
    }
    MarkedLine { line: line.to_owned(), visible, tags }
}
