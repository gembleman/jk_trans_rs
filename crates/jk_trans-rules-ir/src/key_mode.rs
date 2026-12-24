const END_ANCHOR: char = '$';
const WORD_SEPARATOR: char = ' ';

named_enum! {
    #[derive(strum::EnumString)]
    #[strum(serialize_all = "snake_case")]
    KeyMode {
        Prefix, Suffix, Whole, LastWord
    }
}

fn first_char(text: &str) -> Option<&str> {
    text.chars().next().map(|first| &text[..first.len_utf8()])
}

fn last_char(text: &str) -> Option<&str> {
    text.chars().next_back().map(|last| &text[text.len() - last.len_utf8()..])
}

fn last_word(text: &str) -> &str {
    text.rsplit(WORD_SEPARATOR).next().unwrap_or(text)
}

impl KeyMode {
    fn body(self, key: &str) -> (&str, bool) {
        match (self, key.strip_suffix(END_ANCHOR)) {
            (KeyMode::Prefix, Some(body)) => (body, true),
            _ => (key, false),
        }
    }

    pub fn matched_chars(self, key: &str, input: &str) -> Option<usize> {
        let (body, anchored) = self.body(key);
        let accepted = match self {
            KeyMode::Prefix if anchored => input == body,
            KeyMode::Prefix => input.starts_with(body),
            KeyMode::Suffix => input.ends_with(body),
            KeyMode::Whole => input == body,
            KeyMode::LastWord => last_word(input) == body,
        };
        accepted.then(|| body.chars().count())
    }

    pub fn accepts(self, key: &str, input: &str) -> bool {
        self.matched_chars(key, input).is_some()
    }

    pub fn key_bucket(self, key: &str) -> Option<&str> {
        let (body, _) = self.body(key);
        let bucket = match self {
            KeyMode::Prefix => first_char(body),
            KeyMode::Suffix => last_char(body),
            KeyMode::Whole | KeyMode::LastWord => Some(body),
        };
        bucket.filter(|bucket| !bucket.is_empty())
    }

    pub fn input_bucket(self, input: &str) -> Option<&str> {
        match self {
            KeyMode::Prefix => first_char(input),
            KeyMode::Suffix => last_char(input),
            KeyMode::Whole => Some(input),
            KeyMode::LastWord => Some(last_word(input)),
        }
    }
}
