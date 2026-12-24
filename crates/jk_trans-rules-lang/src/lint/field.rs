use crate::rewrite_ir::TextKey;
use crate::rewrite_syntax::token_cond::Key;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Field {
    Presence,
    Surface,
    Lemma,
    LemmaBase,
    Kana,
    LemmaKana,
    Pos,
    Form,
    ConjType,
    Ni,
    EndsKanji,
    Adjacent,
}

impl Field {
    pub const ALL: [Field; 12] = [
        Field::Presence,
        Field::Surface,
        Field::Lemma,
        Field::LemmaBase,
        Field::Kana,
        Field::LemmaKana,
        Field::Pos,
        Field::Form,
        Field::ConjType,
        Field::Ni,
        Field::EndsKanji,
        Field::Adjacent,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Field::Presence => "",
            Field::Surface => TextKey::Surface.name(),
            Field::Lemma => TextKey::Lemma.name(),
            Field::LemmaBase => TextKey::LemmaBase.name(),
            Field::Kana => TextKey::Kana.name(),
            Field::LemmaKana => TextKey::LemmaKana.name(),
            Field::Pos => TextKey::Pos.name(),
            Field::Form => TextKey::Form.name(),
            Field::ConjType => TextKey::ConjType.name(),
            Field::Ni => Key::Ni.name(),
            Field::EndsKanji => Key::EndsKanji.name(),
            Field::Adjacent => "adj",
        }
    }

    pub fn from_key(key: TextKey) -> Field {
        match key {
            TextKey::Surface => Field::Surface,
            TextKey::Lemma => Field::Lemma,
            TextKey::LemmaBase => Field::LemmaBase,
            TextKey::Kana => Field::Kana,
            TextKey::LemmaKana => Field::LemmaKana,
            TextKey::Pos => Field::Pos,
            TextKey::Form => Field::Form,
            TextKey::ConjType => Field::ConjType,
        }
    }

    pub fn holds_text(self) -> bool {
        (Field::Surface.index()..=Field::ConjType.index()).contains(&self.index())
    }

    pub fn lists_known_constants(self) -> bool {
        (Field::Surface.index()..=Field::LemmaKana.index()).contains(&self.index())
    }

    pub fn lists_exact_constants(self) -> bool {
        (Field::Pos.index()..=Field::ConjType.index()).contains(&self.index())
    }

    pub fn compares_by_prefix(self) -> bool {
        self.index() >= Field::Pos.index()
    }

    pub fn is_flag(self) -> bool {
        self.index() >= Field::Ni.index()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Column {
    Cell(Field),
    Named,
    Dict(usize),
}

impl Column {
    pub const COUNT_OF_CELLS: usize = Field::ALL.len();

    pub fn index(self) -> usize {
        match self {
            Column::Cell(field) => field.index(),
            Column::Named => Self::COUNT_OF_CELLS,
            Column::Dict(k) => Self::COUNT_OF_CELLS + k,
        }
    }

    pub fn from_index(index: usize) -> Column {
        match Field::ALL.get(index) {
            Some(&field) => Column::Cell(field),
            None => Column::Dict(index - Self::COUNT_OF_CELLS),
        }
    }

    pub fn text_field(self) -> Option<Field> {
        match self {
            Column::Cell(field) if field.holds_text() => Some(field),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TestField {
    Cell(Field),
    Compare,
    Lookup,
}
