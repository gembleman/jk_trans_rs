use jk_trans_text::kana_char::{is_hiragana_name, name_key_chars};

use super::{CompactEntry, PERSON_PHRASE_POS, PLACE_PHRASE_POS};

const KANA_NAME_MIN_KEY_CHARS: usize = 3;

#[derive(Clone, Debug, Default)]
pub struct PinnedPhraseTrie {
    surfaces: CharTrie<PinnedPhraseKind>,
    kana_names: CharTrie<u32>,
    kana_name_pins: Vec<Box<str>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PinnedPhraseKind {
    #[default]
    General,
    Person,
    Place,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KanaNameVerdict {
    Pinned,
    Conflict,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct KanaNameGroup<'a> {
    pub(super) key: &'a [char],
    pub(super) surfaces: &'a [&'a str],
    pub(super) verdict: KanaNameVerdict,
}

impl KanaNameGroup<'_> {
    pub(super) fn pin_surface(&self) -> &str {
        self.surfaces[0]
    }
}

impl PinnedPhraseKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Person => "person",
            Self::Place => "place",
        }
    }

    pub(super) fn of_pos_prefix(pos_prefix: &str) -> Self {
        match pos_prefix {
            PERSON_PHRASE_POS => Self::Person,
            PLACE_PHRASE_POS => Self::Place,
            _ => Self::General,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct CharTrie<V> {
    nodes: Vec<CharTrieNode<V>>,
}

#[derive(Clone, Debug, Default)]
struct CharTrieNode<V> {
    edges: Vec<(char, u32)>,
    value: Option<V>,
}

impl<V: Copy + Default> CharTrie<V> {
    fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    fn child(&self, node: u32, ch: char) -> Option<u32> {
        let edges = &self.nodes[node as usize].edges;
        let index = edges.binary_search_by_key(&ch, |&(edge, _)| edge).ok()?;
        Some(edges[index].1)
    }

    fn value(&self, node: u32) -> Option<V> {
        self.nodes[node as usize].value
    }

    fn for_each(&self, visit: &mut impl FnMut(&str, V)) {
        if !self.nodes.is_empty() {
            self.visit_node(0, &mut String::new(), visit);
        }
    }

    fn visit_node(&self, node: u32, key: &mut String, visit: &mut impl FnMut(&str, V)) {
        let entry = &self.nodes[node as usize];
        if let Some(value) = entry.value {
            visit(key.as_str(), value);
        }
        for &(ch, child) in &entry.edges {
            key.push(ch);
            self.visit_node(child, key, visit);
            key.pop();
        }
    }

    fn insert(&mut self, key: impl IntoIterator<Item = char>, value: V) {
        if self.nodes.is_empty() {
            self.nodes.push(CharTrieNode::default());
        }
        let mut node = 0_u32;
        for ch in key {
            let search = self.nodes[node as usize]
                .edges
                .binary_search_by_key(&ch, |&(edge, _)| edge);
            let index = match search {
                Ok(index) => index,
                Err(index) => {
                    let child = self.nodes.len() as u32;
                    self.nodes.push(CharTrieNode::default());
                    self.nodes[node as usize].edges.insert(index, (ch, child));
                    index
                }
            };
            node = self.nodes[node as usize].edges[index].1;
        }
        self.nodes[node as usize].value = Some(value);
    }
}

impl PinnedPhraseTrie {
    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }

    pub(super) fn insert(&mut self, surface: &str, kind: PinnedPhraseKind) {
        if surface.is_empty() {
            return;
        }
        self.surfaces.insert(surface.chars(), kind);
    }

    pub(super) fn for_each_surface(&self, mut visit: impl FnMut(&str, PinnedPhraseKind)) {
        self.surfaces.for_each(&mut visit);
    }

    pub(super) fn for_each_kana_name_group<T: PartialEq>(
        &self,
        translation: impl Fn(&str) -> Option<T>,
        mut visit: impl FnMut(KanaNameGroup<'_>),
    ) {
        let mut folded: Vec<(Vec<char>, String, T)> = Vec::new();
        self.surfaces.for_each(&mut |surface: &str, kind: PinnedPhraseKind| {
            if kind != PinnedPhraseKind::Person {
                return;
            }
            if let (Some(key), Some(value)) = (kana_name_key(surface), translation(surface)) {
                folded.push((key, surface.to_owned(), value));
            }
        });
        folded.sort_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
        let mut surfaces: Vec<&str> = Vec::new();
        for group in folded.chunk_by(|left, right| left.0 == right.0) {
            let (key, _, value) = &group[0];
            surfaces.clear();
            surfaces.extend(group.iter().map(|member| member.1.as_str()));
            let verdict = if group.iter().all(|other| other.2 == *value) {
                KanaNameVerdict::Pinned
            } else {
                KanaNameVerdict::Conflict
            };
            visit(KanaNameGroup { key, surfaces: &surfaces, verdict });
        }
    }

    pub(super) fn rebuild_kana_names<T: PartialEq>(
        &mut self,
        translation: impl Fn(&str) -> Option<T>,
    ) {
        let mut kana_names: CharTrie<u32> = CharTrie::default();
        let mut kana_name_pins: Vec<Box<str>> = Vec::new();
        self.for_each_kana_name_group(translation, |group| {
            if group.verdict == KanaNameVerdict::Pinned {
                let pin = kana_name_pins.len() as u32;
                kana_name_pins.push(group.pin_surface().into());
                kana_names.insert(group.key.iter().copied(), pin);
            }
        });
        self.kana_names = kana_names;
        self.kana_name_pins = kana_name_pins;
    }

    pub fn longest_prefix_len(&self, text: &str) -> Option<(usize, PinnedPhraseKind)> {
        if self.surfaces.is_empty() {
            return None;
        }
        let mut node = 0_u32;
        let mut best = None;
        for (offset, ch) in text.char_indices() {
            let Some(next) = self.surfaces.child(node, ch) else {
                break;
            };
            node = next;
            if let Some(kind) = self.surfaces.value(node) {
                best = Some((offset + ch.len_utf8(), kind));
            }
        }
        best
    }

    pub fn for_each_kana_name_end<'a>(
        &'a self,
        text: &str,
        mut visit: impl FnMut(usize, usize, &'a str),
    ) {
        if self.kana_names.is_empty() {
            return;
        }
        let mut node = 0_u32;
        let mut matched = None;
        for (at, ch) in name_key_chars(text) {
            if let Some((name_end, pin)) = matched.take() {
                visit(name_end, at, self.kana_name_pin(pin));
            }
            let Some(next) = self.kana_names.child(node, ch) else {
                return;
            };
            node = next;
            matched = self.kana_names.value(node).map(|pin| (at + ch.len_utf8(), pin));
        }
        if let Some((name_end, pin)) = matched {
            visit(name_end, text.len(), self.kana_name_pin(pin));
        }
    }

    fn kana_name_pin(&self, pin: u32) -> &str {
        &self.kana_name_pins[pin as usize]
    }
}

fn kana_name_key(surface: &str) -> Option<Vec<char>> {
    if !is_hiragana_name(surface) {
        return None;
    }
    let key: Vec<char> = name_key_chars(surface).map(|(_, ch)| ch).collect();
    (key.len() >= KANA_NAME_MIN_KEY_CHARS).then_some(key)
}

#[derive(Clone, Debug, Default)]
pub(super) struct PhraseTrie {
    pub(super) nodes: Vec<PhraseNode>,
    pub(super) entries: usize,
}

#[derive(Clone, Debug, Default)]
pub struct PhraseNode {
    pub edges: Vec<(char, u32)>,
    pub terminal: Option<CompactEntry>,
}

impl PhraseTrie {
    pub(super) fn new() -> Self {
        Self {
            nodes: vec![PhraseNode::default()],
            entries: 0,
        }
    }

    pub(super) fn insert(&mut self, key: &str, entry: CompactEntry) {
        let mut node = 0_u32;
        for ch in key.chars() {
            let search = self.nodes[node as usize]
                .edges
                .binary_search_by_key(&ch, |&(edge, _)| edge);
            let index = match search {
                Ok(index) => index,
                Err(index) => {
                    let child = self.nodes.len() as u32;
                    self.nodes.push(PhraseNode::default());
                    self.nodes[node as usize].edges.insert(index, (ch, child));
                    index
                }
            };
            node = self.nodes[node as usize].edges[index].1;
        }
        let slot = &mut self.nodes[node as usize].terminal;
        if slot.is_none() {
            self.entries += 1;
        }
        *slot = Some(entry);
    }

    pub(super) fn get(&self, key: &str) -> Option<&CompactEntry> {
        let mut node = 0_u32;
        for ch in key.chars() {
            let edges = &self.nodes[node as usize].edges;
            let index = edges.binary_search_by_key(&ch, |&(edge, _)| edge).ok()?;
            node = edges[index].1;
        }
        self.nodes[node as usize].terminal.as_ref()
    }

    pub(super) fn get_mut(&mut self, key: &str) -> Option<&mut CompactEntry> {
        let mut node = 0_u32;
        for ch in key.chars() {
            let edges = &self.nodes[node as usize].edges;
            let index = edges.binary_search_by_key(&ch, |&(edge, _)| edge).ok()?;
            node = edges[index].1;
        }
        self.nodes[node as usize].terminal.as_mut()
    }

    pub(super) fn for_each_phrase(&self, visit: &mut impl FnMut(&str, CompactEntry)) {
        self.visit_node(0, &mut String::new(), visit);
    }

    fn visit_node(
        &self,
        node: u32,
        surface: &mut String,
        visit: &mut impl FnMut(&str, CompactEntry),
    ) {
        let node = &self.nodes[node as usize];
        if let Some(entry) = node.terminal {
            visit(surface, entry);
        }
        for &(character, child) in &node.edges {
            surface.push(character);
            self.visit_node(child, surface, visit);
            surface.pop();
        }
    }

    pub(super) fn child(&self, node: u32, ch: char) -> Option<u32> {
        let edges = &self.nodes[node as usize].edges;
        let index = edges.binary_search_by_key(&ch, |&(edge, _)| edge).ok()?;
        Some(edges[index].1)
    }

    pub(super) fn terminal(&self, node: u32) -> Option<CompactEntry> {
        self.nodes[node as usize].terminal
    }
}
