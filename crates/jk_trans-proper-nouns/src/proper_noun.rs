use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use fst::{Map, MapBuilder};
use jk_trans_rules_ir::char_class::{is_hiragana, is_kanji};
use jk_trans_text_base::char_set::CharSet;
use jk_trans_text_base::kyujitai;
use jk_trans_text_base::nfkc::normalize_input_key;
use jk_trans_text_base::symbol_table::hash_text;
use jk_trans_text_base::table_schema::{KYUJITAI, KYUJITAI_FOLD, KYUJITAI_KEEP, TableSchema};
use memmap2::Mmap;


const MAGIC: &[u8; 8] = b"JKTPNDB8";
const MAGIC_FAMILY: &[u8] = b"JKTPNDB";
const STAGING_SUFFIX: &str = ".tmp";
const DAMAGED_HEADER: &str = "the proper noun table file header does not match";
const LENGTH_BYTES: usize = 8;
const FOLD_HASH_BYTES: usize = 8;
const SECTION_COUNT: usize = 3;
const HEADER_BYTES: usize = MAGIC.len() + FOLD_HASH_BYTES + SECTION_COUNT * LENGTH_BYTES;
const KEY_FOLD_ALGORITHM_VERSION: u32 = 1;
const FOLD_INPUT_SEPARATOR: &str = "\0";
const COMMENT_MARK: char = '#';
const HEAD_BYTES: usize = std::mem::size_of::<u32>();
const LONG_MARK: char = 'ー';
const JAPANESE_READING_FLAG: u8 = 1;
const KIND_SHIFT: u8 = 1;
const KIND_MASK: u8 = 0b11;
const KIND_TRANSLIT: u8 = 0;
const KIND_KANON: u8 = 1;
const KIND_LEAVE: u8 = 2;
const SOURCE_PERSON_FLAG: u8 = 1 << 3;
const MIDDLE_DOT: char = '・';

pub const MAX_READINGS_PER_SURFACE: usize = u8::MAX as usize;
pub const MAX_READING_BYTES: usize = u8::MAX as usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameClass {
    Person,
    Place,
    Org,
    Other,
    Era,
}

impl NameClass {
    pub const ALL: [Self; 5] = [Self::Person, Self::Place, Self::Org, Self::Other, Self::Era];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Place => "place",
            Self::Org => "org",
            Self::Other => "other",
            Self::Era => "era",
        }
    }

    pub fn parse(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .filter(|class| *class != Self::Era)
            .find(|class| class.label() == label)
    }

    const fn bit(self) -> u8 {
        match self {
            Self::Person => 1,
            Self::Place => 2,
            Self::Org => 4,
            Self::Other => 8,
            Self::Era => 16,
        }
    }
}

const PROPER_NAME_BITS: u8 =
    NameClass::Person.bit() | NameClass::Place.bit() | NameClass::Org.bit();
const UNIT_WORD_BITS: u8 = NameClass::Place.bit() | NameClass::Org.bit();

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NameClasses(u8);

impl NameClasses {
    pub fn with(self, class: NameClass) -> Self {
        Self(self.0 | class.bit())
    }

    pub fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn has(self, class: NameClass) -> bool {
        self.0 & class.bit() != 0
    }

    pub fn has_proper_name(self) -> bool {
        self.0 & PROPER_NAME_BITS != 0
    }

    pub fn has_place_or_org(self) -> bool {
        self.0 & UNIT_WORD_BITS != 0
    }

    pub fn labels(self) -> impl Iterator<Item = &'static str> {
        NameClass::ALL.into_iter().filter(move |&class| self.has(class)).map(NameClass::label)
    }
}

fn fold_inputs() -> [&'static TableSchema; 3] {
    [&KYUJITAI, &KYUJITAI_KEEP, &KYUJITAI_FOLD]
}

pub fn fold_table_hash() -> Result<u64, String> {
    kyujitai::check()?;
    let mut digest = KEY_FOLD_ALGORITHM_VERSION.to_string();
    for table in fold_inputs() {
        digest.push_str(FOLD_INPUT_SEPARATOR);
        digest.push_str(table.file);
        digest.push_str(FOLD_INPUT_SEPARATOR);
        digest.extend(table.text().split_inclusive('\n').filter(|line| !line.starts_with(COMMENT_MARK)));
    }
    Ok(hash_text(&digest))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadingKind<Headword> {
    Translit,
    Kanon(Headword),
    Leave,
}

impl<Headword> ReadingKind<Headword> {
    fn code(&self) -> u8 {
        match self {
            Self::Translit => KIND_TRANSLIT,
            Self::Kanon(_) => KIND_KANON,
            Self::Leave => KIND_LEAVE,
        }
    }
}

pub fn is_table_surface(surface: &str) -> bool {
    surface.chars().any(|character| is_kanji(character) || is_hiragana(character))
}

pub fn table_reading(raw: &str) -> Option<String> {
    let reading: String = raw.chars().filter(|&character| character != MIDDLE_DOT).collect();
    let is_katakana = |character: char| matches!(character, 'ァ'..='ヺ' | LONG_MARK);
    let is_valid = !reading.is_empty()
        && reading.len() <= MAX_READING_BYTES
        && reading.chars().all(is_katakana);
    is_valid.then_some(reading)
}

#[derive(Clone, Copy, Debug)]
pub struct TableReading<'table> {
    pub text: &'table str,
    pub is_japanese: bool,
    pub source_person: bool,
    pub classes: NameClasses,
    pub kind: ReadingKind<&'table str>,
}

#[derive(Clone, Debug)]
pub struct Readings<'table> {
    remaining: usize,
    bytes: &'table [u8],
}

impl<'table> Iterator for Readings<'table> {
    type Item = TableReading<'table>;

    fn next(&mut self) -> Option<TableReading<'table>> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        let (&classes, rest) = self.bytes.split_first()?;
        let (&state, rest) = rest.split_first()?;
        let (&length, rest) = rest.split_first()?;
        let (reading, rest) = rest.split_at_checked(usize::from(length))?;
        let text = std::str::from_utf8(reading).ok()?;
        let (kind, rest) = match (state >> KIND_SHIFT) & KIND_MASK {
            KIND_TRANSLIT => (ReadingKind::Translit, rest),
            KIND_LEAVE => (ReadingKind::Leave, rest),
            KIND_KANON => {
                let (&headword_length, rest) = rest.split_first()?;
                let (headword, rest) = rest.split_at_checked(usize::from(headword_length))?;
                (ReadingKind::Kanon(std::str::from_utf8(headword).ok()?), rest)
            }
            _ => return None,
        };
        self.bytes = rest;
        Some(TableReading {
            text,
            is_japanese: state & JAPANESE_READING_FLAG != 0,
            source_person: state & SOURCE_PERSON_FLAG != 0,
            classes: NameClasses(classes),
            kind,
        })
    }
}

#[derive(Clone, Debug)]
pub struct ProperNounEntry<'table> {
    classes: NameClasses,
    readings: Readings<'table>,
}

impl<'table> ProperNounEntry<'table> {
    pub fn classes(&self) -> NameClasses {
        self.classes
    }

    pub fn readings(&self) -> Readings<'table> {
        self.readings.clone()
    }

    pub fn all_kanon(&self) -> bool {
        self.readings().all(|reading| matches!(reading.kind, ReadingKind::Kanon(_)))
    }
}

struct Section {
    mapping: Arc<Mmap>,
    range: Range<usize>,
}

impl AsRef<[u8]> for Section {
    fn as_ref(&self) -> &[u8] {
        self.mapping.get(self.range.clone()).unwrap_or_default()
    }
}

struct Layout {
    kanon_heads: Vec<char>,
    surfaces: Range<usize>,
    blob: Range<usize>,
}

fn read_length(header: &[u8], field: usize) -> Option<usize> {
    let start = MAGIC.len() + FOLD_HASH_BYTES + field * LENGTH_BYTES;
    let bytes: [u8; LENGTH_BYTES] = header.get(start..start + LENGTH_BYTES)?.try_into().ok()?;
    usize::try_from(u64::from_le_bytes(bytes)).ok()
}

fn read_fold_hash(header: &[u8]) -> Option<u64> {
    let start = MAGIC.len();
    let bytes: [u8; FOLD_HASH_BYTES] =
        header.get(start..start + FOLD_HASH_BYTES)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

fn check_version(bytes: &[u8]) -> Result<(), String> {
    let found = bytes.get(..MAGIC.len()).ok_or(DAMAGED_HEADER)?;
    if found == MAGIC {
        return Ok(());
    }
    if found.starts_with(MAGIC_FAMILY) {
        return Err(format!(
            "table format version differs: file {}, executable {}. bake the table again",
            String::from_utf8_lossy(found),
            String::from_utf8_lossy(MAGIC)
        ));
    }
    Err(DAMAGED_HEADER.to_owned())
}

fn check_fold_hash(header: &[u8], expected: u64) -> Result<(), String> {
    let stored = read_fold_hash(header).ok_or(DAMAGED_HEADER)?;
    if stored == expected {
        return Ok(());
    }
    let files = fold_inputs().map(|table| table.file).join(", ");
    Err(format!(
        "old kanji folding tables ({files}) differ: file {stored:#018x}, executable {expected:#018x}. \
         bake the table again"
    ))
}

fn decode_heads(bytes: &[u8]) -> Option<Vec<char>> {
    let heads: Vec<char> = bytes
        .as_chunks::<HEAD_BYTES>()
        .0
        .iter()
        .map(|code| char::from_u32(u32::from_le_bytes(*code)))
        .collect::<Option<_>>()?;
    let sorted = heads.windows(2).all(|pair| pair[0] < pair[1]);
    (heads.len() * HEAD_BYTES == bytes.len() && sorted).then_some(heads)
}

impl Layout {
    fn of(bytes: &[u8], fold_hash: u64) -> Result<Self, String> {
        check_version(bytes)?;
        let header = bytes.get(..HEADER_BYTES).ok_or(DAMAGED_HEADER)?;
        check_fold_hash(header, fold_hash)?;
        Self::sections(bytes, header).ok_or_else(|| DAMAGED_HEADER.to_owned())
    }

    fn sections(bytes: &[u8], header: &[u8]) -> Option<Self> {
        let heads_end = HEADER_BYTES.checked_add(read_length(header, 0)?)?;
        let surfaces_end = heads_end.checked_add(read_length(header, 1)?)?;
        let blob_end = surfaces_end.checked_add(read_length(header, 2)?)?;
        if blob_end != bytes.len() {
            return None;
        }
        Some(Self {
            kanon_heads: decode_heads(bytes.get(HEADER_BYTES..heads_end)?)?,
            surfaces: heads_end..surfaces_end,
            blob: surfaces_end..blob_end,
        })
    }
}

pub struct ProperNounTable {
    surfaces: Map<Section>,
    blob: Section,
    kanon_heads: CharSet,
}

impl ProperNounTable {
    pub fn open(path: &Path) -> Result<Self, String> {
        let failure = |message: String| format!("{}: {message}", path.display());
        let fold_hash = fold_table_hash().map_err(&failure)?;
        let file = File::open(path).map_err(|error| failure(error.to_string()))?;
        let mapping = unsafe { Mmap::map(&file) }.map_err(|error| failure(error.to_string()))?;
        Self::from_mapping(Arc::new(mapping), fold_hash).map_err(failure)
    }

    fn from_mapping(mapping: Arc<Mmap>, fold_hash: u64) -> Result<Self, String> {
        let layout = Layout::of(&mapping, fold_hash)?;
        let surfaces = Section { mapping: Arc::clone(&mapping), range: layout.surfaces };
        let surfaces = Map::new(surfaces).map_err(|error| format!("surface FST: {error:?}"))?;
        Ok(Self {
            surfaces,
            blob: Section { mapping, range: layout.blob },
            kanon_heads: layout.kanon_heads.into_iter().collect(),
        })
    }

    pub fn starts_kanon(&self, character: char) -> bool {
        self.kanon_heads.contains(character)
    }

    pub fn get(&self, surface: &str) -> Option<ProperNounEntry<'_>> {
        let offset = usize::try_from(self.surfaces.get(surface)?).ok()?;
        let record = self.blob.as_ref().get(offset..)?;
        let (&classes, rest) = record.split_first()?;
        let (&count, bytes) = rest.split_first()?;
        let readings = Readings { remaining: usize::from(count), bytes };
        Some(ProperNounEntry { classes: NameClasses(classes), readings })
    }
}

impl fmt::Debug for ProperNounTable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("ProperNounTable").field("surfaces", &self.surfaces.len()).finish()
    }
}

pub struct WrittenReading {
    pub text: String,
    pub is_japanese: bool,
    pub source_person: bool,
    pub classes: NameClasses,
    pub kind: ReadingKind<String>,
}

impl WrittenReading {
    fn state(&self) -> u8 {
        let japanese = if self.is_japanese { JAPANESE_READING_FLAG } else { 0 };
        let source_person = if self.source_person { SOURCE_PERSON_FLAG } else { 0 };
        japanese | source_person | (self.kind.code() << KIND_SHIFT)
    }
}

pub struct ProperNounWriter {
    surfaces: MapBuilder<Vec<u8>>,
    blob: Vec<u8>,
    surface_count: usize,
    kanon_heads: BTreeSet<char>,
}

#[derive(Clone, Copy, Debug)]
pub struct WriteSummary {
    pub surfaces: usize,
    pub surfaces_bytes: usize,
    pub blob_bytes: usize,
}

fn length_bytes(length: usize) -> [u8; LENGTH_BYTES] {
    (length as u64).to_le_bytes()
}

fn byte_length(surface: &str, text: &str) -> Result<u8, String> {
    u8::try_from(text.len())
        .map_err(|_| format!("{surface}: string exceeds {MAX_READING_BYTES} bytes"))
}

fn staging_prefix(path: &Path) -> OsString {
    let mut prefix = path.file_name().unwrap_or_default().to_os_string();
    prefix.push(".");
    prefix
}

fn staging_directory(path: &Path) -> &Path {
    path.parent().filter(|directory| !directory.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

impl Default for ProperNounWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl ProperNounWriter {
    pub fn new() -> Self {
        Self {
            surfaces: MapBuilder::memory(),
            blob: Vec::new(),
            surface_count: 0,
            kanon_heads: BTreeSet::new(),
        }
    }

    pub fn push(&mut self, surface: &str, readings: &[WrittenReading]) -> Result<(), String> {
        if normalize_input_key(surface) != surface {
            return Err(format!("{surface}: the surface is not an input normalization key (normalize_input_key)"));
        }
        let count = u8::try_from(readings.len())
            .map_err(|_| format!("{surface}: more than {MAX_READINGS_PER_SURFACE} readings"))?;
        let classes =
            readings.iter().fold(NameClasses::default(), |all, reading| all.union(reading.classes));
        let offset = self.blob.len() as u64;
        self.surfaces.insert(surface, offset).map_err(|error| format!("{surface}: {error:?}"))?;
        let all_kanon = !readings.is_empty()
            && readings.iter().all(|reading| matches!(reading.kind, ReadingKind::Kanon(_)));
        if let Some(head) = surface.chars().next().filter(|_| all_kanon) {
            self.kanon_heads.insert(head);
        }
        self.blob.extend([classes.0, count]);
        for reading in readings {
            let text_length = byte_length(surface, &reading.text)?;
            self.blob.extend([reading.classes.0, reading.state(), text_length]);
            self.blob.extend_from_slice(reading.text.as_bytes());
            if let ReadingKind::Kanon(headword) = &reading.kind {
                self.blob.push(byte_length(surface, headword)?);
                self.blob.extend_from_slice(headword.as_bytes());
            }
        }
        self.surface_count += 1;
        Ok(())
    }

    pub fn write(self, path: &Path) -> Result<WriteSummary, String> {
        self.write_staged(path).map_err(|message| format!("{}: {message}", path.display()))
    }

    fn write_staged(self, path: &Path) -> Result<WriteSummary, String> {
        let failure = |error: std::io::Error| error.to_string();
        let mut staging = tempfile::Builder::new()
            .prefix(&staging_prefix(path))
            .suffix(STAGING_SUFFIX)
            .tempfile_in(staging_directory(path))
            .map_err(failure)?;
        let summary = self.write_file(staging.as_file_mut())?;
        staging.persist(path).map_err(|error| error.error.to_string())?;
        Ok(summary)
    }

    fn write_file(self, file: &mut File) -> Result<WriteSummary, String> {
        let failure = |error: std::io::Error| error.to_string();
        let surfaces = self.surfaces.into_inner().map_err(|error| format!("{error:?}"))?;
        let fold_hash = fold_table_hash()?.to_le_bytes();
        let mut output = BufWriter::new(file);
        let heads: Vec<u8> = self
            .kanon_heads
            .iter()
            .flat_map(|&character| u32::from(character).to_le_bytes())
            .collect();
        let heads_length = length_bytes(heads.len());
        let surfaces_length = length_bytes(surfaces.len());
        let blob_length = length_bytes(self.blob.len());
        let sections: [&[u8]; 8] = [
            MAGIC,
            &fold_hash,
            &heads_length,
            &surfaces_length,
            &blob_length,
            &heads,
            &surfaces,
            &self.blob,
        ];
        for section in sections {
            output.write_all(section).map_err(failure)?;
        }
        output.flush().map_err(failure)?;
        Ok(WriteSummary {
            surfaces: self.surface_count,
            surfaces_bytes: surfaces.len(),
            blob_bytes: self.blob.len(),
        })
    }
}
