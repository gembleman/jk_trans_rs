use std::ops::RangeInclusive;

use super::{READING_VALUES, native_numeral_reading};
use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::table_schema::{MYRIAD_UNIT, NUMERAL_VALUE, READING_VALUE};
use crate::transfer::lexicon::{kanji_digit_value, kanji_place_value};

const DIGIT_COUNT: usize = 10;
const DIGITS: RangeInclusive<u64> = 1..=9;
const TENS_STEP: u64 = 10;
const SINO_PLACES: [u64; 3] = [10, 100, 1_000];
const DAY_COUNTS: RangeInclusive<u64> = 2..=10;
const DAY_ORDINALS: RangeInclusive<u64> = 1..=10;
const READING_VALUE_DIGITS: RangeInclusive<u64> = 1..=10;
const TRUE_CELL: &str = "true";
const FALSE_CELL: &str = "false";

type ColumnValues = HashMap<u64, &'static str>;
type NumeralRows = Vec<(u64, Row<'static>)>;

#[derive(Clone, Copy)]
enum Column {
    Sino = 1,
    Native,
    NativeBare,
    OrdinalAdnominal,
    DayCount,
    DayOrdinal,
    MonthName,
    MonthBound,
}

impl Column {
    fn name(self) -> &'static str {
        NUMERAL_VALUE.columns[self as usize]
    }

    fn is_composed(self) -> bool {
        matches!(self, Column::Sino | Column::Native)
    }

    fn required_values(self) -> Vec<u64> {
        match self {
            Column::Sino => DIGITS.chain(SINO_PLACES).collect(),
            Column::Native => DIGITS.chain(DIGITS.map(|tens| tens * TENS_STEP)).collect(),
            Column::NativeBare => vec![20],
            Column::OrdinalAdnominal => vec![1],
            Column::DayCount => DAY_COUNTS.collect(),
            Column::DayOrdinal => DAY_ORDINALS.collect(),
            Column::MonthName => vec![6, 10],
            Column::MonthBound => vec![3, 4],
        }
    }
}

pub struct NumeralValues {
    sino_digits: [&'static str; DIGIT_COUNT],
    sino_places: Vec<(u64, &'static str)>,
    native_ones: [&'static str; DIGIT_COUNT],
    native_tens: [&'static str; DIGIT_COUNT],
    native_bare: ColumnValues,
    ordinal_adnominal: ColumnValues,
    day_count: ColumnValues,
    day_ordinal: ColumnValues,
    month_name: ColumnValues,
    month_bound: ColumnValues,
}

impl NumeralValues {
    pub fn sino_digit(&self, digit: u64) -> &'static str {
        self.sino_digits[digit as usize]
    }

    pub fn sino_places(&self) -> &[(u64, &'static str)] {
        &self.sino_places
    }

    pub fn native_ones(&self, digit: u64) -> &'static str {
        self.native_ones[digit as usize]
    }

    pub fn native_tens(&self, digit: u64) -> &'static str {
        self.native_tens[digit as usize]
    }

    pub fn native_bare(&self, value: u64) -> Option<&'static str> {
        self.native_bare.get(&value).copied()
    }

    pub fn ordinal_adnominal(&self, value: u64) -> Option<&'static str> {
        self.ordinal_adnominal.get(&value).copied()
    }

    pub fn day_count(&self, value: u64) -> Option<&'static str> {
        self.day_count.get(&value).copied()
    }

    pub fn day_ordinal(&self, value: u64) -> Option<&'static str> {
        self.day_ordinal.get(&value).copied()
    }

    pub fn month_name(&self, value: u64) -> Option<&'static str> {
        self.month_name.get(&value).copied()
    }

    pub fn month_bound(&self, value: u64) -> Option<&'static str> {
        self.month_bound.get(&value).copied()
    }
}

pub static NUMERAL_VALUES: DataTable<NumeralValues> = DataTable::new(load_numeral_values);

fn load_numeral_values() -> Result<NumeralValues, String> {
    let rows = numeral_rows()?;
    let sino = checked_values(&rows, Column::Sino)?;
    let native = checked_values(&rows, Column::Native)?;
    Ok(NumeralValues {
        sino_digits: digit_names(&sino, 1),
        sino_places: sino_places(&sino),
        native_ones: digit_names(&native, 1),
        native_tens: digit_names(&native, TENS_STEP),
        native_bare: checked_values(&rows, Column::NativeBare)?,
        ordinal_adnominal: checked_values(&rows, Column::OrdinalAdnominal)?,
        day_count: checked_values(&rows, Column::DayCount)?,
        day_ordinal: checked_values(&rows, Column::DayOrdinal)?,
        month_name: checked_values(&rows, Column::MonthName)?,
        month_bound: checked_values(&rows, Column::MonthBound)?,
    })
}

fn numeral_rows() -> Result<NumeralRows, String> {
    let mut rows: NumeralRows = Vec::new();
    for row in data_table::load_rows(&NUMERAL_VALUE)? {
        let value = integer_cell(&row, 0)?;
        if rows.iter().any(|(earlier, _)| *earlier == value) {
            return Err(row.cell_error(0, "an earlier row has the same value"));
        }
        rows.push((value, row));
    }
    Ok(rows)
}

fn integer_cell(row: &Row<'static>, index: usize) -> Result<u64, String> {
    let cell = row.cell(index);
    cell.parse::<u64>()
        .ok()
        .filter(|value| value.to_string() == cell)
        .ok_or_else(|| row.cell_error(index, "integer 0 or more without leading 0 or sign"))
}

fn column_values(rows: &NumeralRows, column: Column) -> ColumnValues {
    rows.iter()
        .map(|(value, row)| (*value, row.cell(column as usize)))
        .filter(|(_, cell)| !cell.is_empty())
        .collect()
}

fn checked_values(rows: &NumeralRows, column: Column) -> Result<ColumnValues, String> {
    let values = column_values(rows, column);
    let required = column.required_values();
    let (file, name) = (NUMERAL_VALUE.file, column.name());
    if let Some(missing) = required.iter().find(|&&value| !values.contains_key(&value)) {
        return Err(format!("{file}: the {name} column must have a cell with value {missing}"));
    }
    let unread = values.keys().filter(|value| !required.contains(value)).min();
    match unread {
        Some(value) if column.is_composed() => {
            Err(format!("{file}: value {value} of the {name} column is not read by composition"))
        }
        _ => Ok(values),
    }
}

fn digit_names(values: &ColumnValues, step: u64) -> [&'static str; DIGIT_COUNT] {
    let mut names = [""; DIGIT_COUNT];
    for digit in DIGITS {
        names[digit as usize] = values.get(&(digit * step)).copied().unwrap_or_default();
    }
    names
}

fn sino_places(values: &ColumnValues) -> Vec<(u64, &'static str)> {
    let name = |place: &u64| values.get(place).copied().unwrap_or_default();
    SINO_PLACES.iter().rev().map(|place| (*place, name(place))).collect()
}

pub struct MyriadUnit {
    pub value: u64,
    pub korean: &'static str,
    pub reads_bare_one: bool,
    pub writes_arabic_amount: bool,
}

pub static MYRIAD_UNITS: DataTable<Vec<MyriadUnit>> = DataTable::new(load_myriad_units);

pub fn myriad_units() -> &'static [MyriadUnit] {
    MYRIAD_UNITS.get()
}

fn load_myriad_units() -> Result<Vec<MyriadUnit>, String> {
    let mut units: Vec<MyriadUnit> = Vec::new();
    for row in data_table::load_rows(&MYRIAD_UNIT)? {
        let unit = MyriadUnit {
            value: integer_cell(&row, 0)?,
            korean: row.cell(1),
            reads_bare_one: bool_cell(&row, 2)?,
            writes_arabic_amount: bool_cell(&row, 3)?,
        };
        if unit.value == 0 {
            return Err(row.cell_error(0, "integer greater than 0"));
        }
        if units.last().is_some_and(|larger| larger.value <= unit.value) {
            return Err(row.cell_error(0, "value smaller than the previous row (write larger values first)"));
        }
        units.push(unit);
    }
    if units.is_empty() {
        return Err(format!("{}: there must be a ten-thousand unit row", MYRIAD_UNIT.file));
    }
    Ok(units)
}

fn bool_cell(row: &Row<'static>, index: usize) -> Result<bool, String> {
    match row.cell(index) {
        TRUE_CELL => Ok(true),
        FALSE_CELL => Ok(false),
        _ => Err(row.cell_error(index, "true or false")),
    }
}

fn kanji_reading_value(key: &str) -> Option<u64> {
    let mut chars = key.chars();
    let (Some(kanji), None) = (chars.next(), chars.next()) else {
        return None;
    };
    kanji_digit_value(kanji)
        .map(u64::from)
        .or_else(|| kanji_place_value(kanji))
        .filter(|value| READING_VALUE_DIGITS.contains(value))
}

fn check_reading_value_adnominals() -> Result<(), String> {
    READING_VALUES.check()?;
    let mut matched = 0;
    for (key, reading) in READING_VALUES.get() {
        let Some(value) = kanji_reading_value(key) else {
            continue;
        };
        let native = native_numeral_reading(value);
        if reading.adnominal != native.as_deref() {
            return Err(format!(
                "{}: the adnominal {:?} of {key} must be reading {native:?} of {value} in {}",
                READING_VALUE.file, reading.adnominal, NUMERAL_VALUE.file
            ));
        }
        matched += 1;
    }
    if matched != READING_VALUE_DIGITS.count() {
        return Err(format!("{}: only {matched} rows for 一~十", READING_VALUE.file));
    }
    Ok(())
}

pub fn check() -> Result<(), String> {
    NUMERAL_VALUES.check()?;
    MYRIAD_UNITS.check()?;
    check_reading_value_adnominals()
}
