use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::{KANJI_NAMES, KANJI_NAME_UNITS};

const SPELLING_COLUMN: usize = 0;
const KOREAN_COLUMN: usize = 1;
const TITLED_COLUMN: usize = 2;
const BARE_COLUMN: usize = 3;
const UNIT_KANJI_COLUMN: usize = 0;
const UNIT_POSITION_COLUMN: usize = 1;
const UNIT_READING_COLUMN: usize = 2;
const FIRST_UNIT: usize = 0;
const MIDDLE_UNIT: usize = 1;
const LAST_UNIT: usize = 2;
const REPEAT_MARK: char = '々';
pub const NAME_JOINING_KANA: char = 'ノ';
const NAME_JOINING_READING: &str = "노";

type UnitReadings = [Option<&'static str>; 3];

pub struct ReferenceName {
    korean: &'static str,
    holds_before_title: bool,
    stands_alone: bool,
}

fn is_yes(cell: &str) -> Result<bool, String> {
    match cell {
        "yes" => Ok(true),
        "no" => Ok(false),
        other => Err(format!("kanji_names: expected yes or no, found {other}")),
    }
}

fn load_table() -> Result<HashMap<&'static str, ReferenceName>, String> {
    data_table::load_rows(&KANJI_NAMES)?
        .iter()
        .map(|row| {
            let holds_before_title = is_yes(row.cell(TITLED_COLUMN))?;
            let stands_alone = is_yes(row.cell(BARE_COLUMN))?;
            let name = ReferenceName { korean: row.cell(KOREAN_COLUMN), holds_before_title, stands_alone };
            Ok((row.cell(SPELLING_COLUMN), name))
        })
        .collect()
}

pub static TABLE: DataTable<HashMap<&'static str, ReferenceName>> = DataTable::new(load_table);

pub fn listed_form(spelling: &str) -> Option<&'static str> {
    TABLE.get().get(spelling).map(|name| name.korean)
}

pub fn name_without_title(spelling: &str) -> Option<&'static str> {
    TABLE.get().get(spelling).filter(|name| name.stands_alone).map(|name| name.korean)
}

pub fn reads_otherwise_before(spelling: &str, honorific: &str) -> bool {
    TABLE.get().get(spelling).is_some_and(|name| !name.holds_before_title)
        && semantic_class::has(honorific, SemClass::TitleClanHonorific)
}

pub fn reference_name(spelling: &str, honorific: &str) -> Option<&'static str> {
    let name = TABLE.get().get(spelling)?;
    (!reads_otherwise_before(spelling, honorific)).then_some(name.korean)
}

fn unit_position(cell: &str) -> Result<usize, String> {
    match cell {
        "first" => Ok(FIRST_UNIT),
        "middle" => Ok(MIDDLE_UNIT),
        "last" => Ok(LAST_UNIT),
        other => Err(format!("kanji_name_units: unknown position {other}")),
    }
}

fn load_units() -> Result<HashMap<char, UnitReadings>, String> {
    let mut units: HashMap<char, UnitReadings> = HashMap::default();
    for row in data_table::load_rows(&KANJI_NAME_UNITS)? {
        let position = unit_position(row.cell(UNIT_POSITION_COLUMN))?;
        let mut kanji = row.cell(UNIT_KANJI_COLUMN).chars();
        let (Some(kanji), None) = (kanji.next(), kanji.next()) else {
            return Err("kanji_name_units: the key must be one character".to_owned());
        };
        units.entry(kanji).or_default()[position] = Some(row.cell(UNIT_READING_COLUMN));
    }
    Ok(units)
}

pub static UNIT_TABLE: DataTable<HashMap<char, UnitReadings>> = DataTable::new(load_units);

pub fn reading_by_units(spelling: &str) -> Option<String> {
    let units = UNIT_TABLE.get();
    let last = spelling.chars().count().checked_sub(1)?;
    let mut reading = String::new();
    let mut previous = None;
    for (index, kanji) in spelling.chars().enumerate() {
        let position = match index {
            0 => FIRST_UNIT,
            _ if index == last => LAST_UNIT,
            _ => MIDDLE_UNIT,
        };
        let unit = match kanji {
            REPEAT_MARK => previous?,
            NAME_JOINING_KANA => NAME_JOINING_READING,
            _ => units.get(&kanji)?[position]?,
        };
        reading.push_str(unit);
        previous = Some(unit);
    }
    Some(reading)
}
