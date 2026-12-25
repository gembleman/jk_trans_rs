use std::ops::Range;

const MALE_OPENER: &str = "{M#";
const FEMALE_OPENER: &str = "{F#";

#[derive(Clone, Copy, Eq, PartialEq)]
enum Voice {
    Male,
    Female,
}

impl Voice {
    fn opener(self) -> &'static str {
        match self {
            Self::Male => MALE_OPENER,
            Self::Female => FEMALE_OPENER,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Male => Self::Female,
            Self::Female => Self::Male,
        }
    }
}

struct Alternative<'a> {
    voice: Voice,
    span: Range<usize>,
    text: &'a str,
}

struct Group<'a> {
    first: Alternative<'a>,
    second: Option<Alternative<'a>>,
}

impl<'a> Group<'a> {
    fn members(&self) -> impl Iterator<Item = &Alternative<'a>> {
        std::iter::once(&self.first).chain(&self.second)
    }

    fn span(&self) -> Range<usize> {
        self.first.span.start..self.second.as_ref().unwrap_or(&self.first).span.end
    }

    fn text_of(&self, voice: Voice) -> &'a str {
        let member = self.members().find(|member| member.voice == voice);
        member.map_or("", |member| member.text.trim())
    }
}

pub(crate) struct Alternatives<'a> {
    line: &'a str,
    groups: Vec<Group<'a>>,
}

fn alternative_at(line: &str, from: usize) -> Option<Alternative<'_>> {
    let rest = &line[from..];
    let voice = [Voice::Male, Voice::Female].into_iter().find(|v| rest.starts_with(v.opener()))?;
    let mut depth = 0;
    let stop = rest.bytes().position(|byte| {
        match byte {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        depth == 0
    })?;
    let text = &rest[voice.opener().len()..stop];
    Some(Alternative { voice, span: from..from + stop + 1, text })
}

fn next_alternative(line: &str, from: usize) -> Option<Alternative<'_>> {
    line[from..].match_indices('{').find_map(|(at, _)| alternative_at(line, from + at))
}

fn sentinels(index: usize) -> (String, String) {
    (format!("<@alt{index}>"), format!("</@alt{index}>"))
}

struct Rendering {
    text: String,
    spans: Vec<Range<usize>>,
}

impl Rendering {
    fn read(translated: &str, count: usize) -> Option<Self> {
        let mut text = translated.to_owned();
        let mut spans: Vec<Range<usize>> = Vec::with_capacity(count);
        for index in 0..count {
            let (open, close) = sentinels(index);
            let start = text.find(&open)?;
            text.replace_range(start..start + open.len(), "");
            let end = text.find(&close)?;
            text.replace_range(end..end + close.len(), "");
            let removed = |at: usize| {
                let unopened = if at > start { at - open.len() } else { at };
                if unopened > end { unopened - close.len() } else { unopened }
            };
            for span in &mut spans {
                *span = removed(span.start)..removed(span.end);
            }
            spans.push(start..end);
        }
        let spans = spans.into_iter().map(|span| whole_words(&text, span)).collect();
        Some(Self { text, spans })
    }

    fn words(&self) -> Vec<Range<usize>> {
        let base = self.text.as_ptr() as usize;
        self.text
            .split_whitespace()
            .map(|word| {
                let start = word.as_ptr() as usize - base;
                start..start + word.len()
            })
            .collect()
    }
}

fn whole_words(text: &str, span: Range<usize>) -> Range<usize> {
    if span.is_empty() {
        return span;
    }
    touching_words(text, span)
}

fn touching_words(text: &str, span: Range<usize>) -> Range<usize> {
    let before = text[..span.start].trim_end_matches(char::is_alphanumeric).len();
    let trailing = &text[span.end..];
    let after = trailing.len() - trailing.trim_start_matches(char::is_alphanumeric).len();
    before..span.end + after
}

#[derive(Clone)]
struct Cluster {
    groups: Range<usize>,
    male: Range<usize>,
    female: Range<usize>,
}

impl Cluster {
    fn absorb(&mut self, other: &Cluster) {
        self.groups.end = other.groups.end;
        self.male = self.male.start.min(other.male.start)..self.male.end.max(other.male.end);
        self.female =
            self.female.start.min(other.female.start)..self.female.end.max(other.female.end);
    }
}

fn clusters(male: &Rendering, female: &Rendering) -> Vec<Cluster> {
    let mut clusters: Vec<Cluster> = Vec::with_capacity(male.spans.len());
    for (index, (m, f)) in male.spans.iter().zip(&female.spans).enumerate() {
        let next = Cluster { groups: index..index + 1, male: m.clone(), female: f.clone() };
        match clusters.last_mut() {
            Some(last) if m.start < last.male.end || f.start < last.female.end => {
                last.absorb(&next)
            }
            _ => clusters.push(next),
        }
    }
    clusters
}

fn level_empty_spans(male: &mut Rendering, female: &mut Rendering) {
    for (m, f) in male.spans.iter_mut().zip(female.spans.iter_mut()) {
        match (Range::is_empty(m), Range::is_empty(f)) {
            (true, false) => *m = touching_words(&male.text, m.clone()),
            (false, true) => *f = touching_words(&female.text, f.clone()),
            _ => {}
        }
    }
}

fn is_sentence_mark(letter: char) -> bool {
    !letter.is_alphanumeric() && !letter.is_whitespace() && !"<>{}[]".contains(letter)
}

fn shared_marks_outside(male: &Rendering, female: &Rendering, cluster: &mut Cluster) {
    loop {
        let (m, f) = (&male.text[cluster.male.clone()], &female.text[cluster.female.clone()]);
        let trailing = m.chars().next_back().zip(f.chars().next_back());
        let leading = m.chars().next().zip(f.chars().next());
        if let Some((a, b)) = trailing.filter(|&(a, b)| a == b && is_sentence_mark(a)) {
            cluster.male.end -= a.len_utf8();
            cluster.female.end -= b.len_utf8();
        } else if let Some((a, b)) = leading.filter(|&(a, b)| a == b && is_sentence_mark(a)) {
            cluster.male.start += a.len_utf8();
            cluster.female.start += b.len_utf8();
        } else {
            break;
        }
    }
}

fn gap_words<'a>(
    text: &'a str,
    spans: impl Iterator<Item = &'a Range<usize>>,
) -> Vec<Vec<&'a str>> {
    let mut cursor = 0;
    let mut gaps = Vec::new();
    for span in spans {
        gaps.push(text[cursor..span.start.max(cursor)].split_whitespace().collect());
        cursor = span.end.max(cursor);
    }
    gaps.push(text[cursor..].split_whitespace().collect());
    gaps
}

fn enclosing(male: &Rendering, female: &Rendering, clusters: &[Cluster]) -> Cluster {
    let mut whole = clusters[0].clone();
    for cluster in &clusters[1..] {
        whole.absorb(cluster);
    }
    let (m_words, f_words) = (male.words(), female.words());
    let same = |(m, f): (&Range<usize>, &Range<usize>)| {
        male.text[m.clone()] == female.text[f.clone()]
    };
    let sharable = m_words.len().min(f_words.len()).saturating_sub(1);
    let leading = m_words.iter().zip(&f_words).take_while(|&pair| same(pair)).count().min(sharable);
    let trailing = m_words
        .iter()
        .rev()
        .zip(f_words.iter().rev())
        .take_while(|&pair| same(pair))
        .count()
        .min(sharable - leading);
    let differing = |words: &[Range<usize>]| match &words[leading..words.len() - trailing] {
        [] => 0..0,
        [first, .., last] => first.start..last.end,
        [only] => only.clone(),
    };
    whole.male = differing(&m_words);
    whole.female = differing(&f_words);
    whole
}

impl<'a> Alternatives<'a> {
    pub(crate) fn of(line: &'a str) -> Option<Self> {
        if !line.contains(MALE_OPENER) && !line.contains(FEMALE_OPENER) {
            return None;
        }
        let mut groups = Vec::new();
        let mut cursor = 0;
        while let Some(first) = next_alternative(line, cursor) {
            cursor = first.span.end;
            let second = alternative_at(line, cursor)
                .filter(|second| second.voice == first.voice.other());
            cursor = second.as_ref().map_or(cursor, |second| second.span.end);
            groups.push(Group { first, second });
        }
        (!groups.is_empty()).then_some(Self { line, groups })
    }

    pub(crate) fn line(&self) -> &'a str {
        self.line
    }

    fn variant(&self, voice: Voice) -> String {
        let mut variant = String::with_capacity(self.line.len() * 2);
        let mut copied = 0;
        for (index, group) in self.groups.iter().enumerate() {
            let span = group.span();
            let (open, close) = sentinels(index);
            variant.push_str(&self.line[copied..span.start]);
            variant.push_str(&open);
            variant.push_str(group.text_of(voice));
            variant.push_str(&close);
            copied = span.end;
        }
        variant.push_str(&self.line[copied..]);
        variant
    }

    pub(crate) fn variants(&self) -> (String, Option<String>) {
        let has = |voice| {
            self.groups.iter().flat_map(Group::members).any(|member| member.voice == voice)
        };
        match (has(Voice::Male), has(Voice::Female)) {
            (true, true) => (self.variant(Voice::Male), Some(self.variant(Voice::Female))),
            (true, false) => (self.variant(Voice::Male), None),
            _ => (self.variant(Voice::Female), None),
        }
    }

    pub(crate) fn combine(&self, male: &str, female: &str) -> Option<String> {
        let mut male = Rendering::read(male, self.groups.len())?;
        let mut female = Rendering::read(female, self.groups.len())?;
        level_empty_spans(&mut male, &mut female);
        let mut clusters = clusters(&male, &female);
        let male_gaps = gap_words(&male.text, clusters.iter().map(|c| &c.male));
        let female_gaps = gap_words(&female.text, clusters.iter().map(|c| &c.female));
        if male_gaps != female_gaps {
            clusters = vec![enclosing(&male, &female, &clusters)];
        }
        let mut output = String::with_capacity(male.text.len() + self.line.len());
        let mut cursor = 0;
        for cluster in &mut clusters {
            shared_marks_outside(&male, &female, cluster);
            output.push_str(&male.text[cursor..cluster.male.start.max(cursor)]);
            cursor = cluster.male.end.max(cursor);
            let mut male_content = male.text[cluster.male.clone()].trim();
            let mut female_content = female.text[cluster.female.clone()].trim();
            for group in &self.groups[cluster.groups.clone()] {
                for member in group.members() {
                    let content = match member.voice {
                        Voice::Male => std::mem::take(&mut male_content),
                        Voice::Female => std::mem::take(&mut female_content),
                    };
                    let lead = &member.text[..member.text.len() - member.text.trim_start().len()];
                    let tail = &member.text[member.text.trim_end().len()..];
                    output.push_str(member.voice.opener());
                    if !content.is_empty() && !output.ends_with(char::is_whitespace) {
                        output.push_str(lead);
                    }
                    output.push_str(content);
                    output.push_str(if content.is_empty() { "" } else { tail });
                    output.push('}');
                }
            }
        }
        output.push_str(&male.text[cursor..]);
        Some(output)
    }
}
