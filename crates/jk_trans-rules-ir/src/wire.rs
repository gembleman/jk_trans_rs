pub use jk_trans_rules_wire_derive::Wire;

use crate::store::Store;

const MAGIC: [u8; 8] = *b"JKWIRE\r\n";
const FORMAT_VERSION: u32 = 1;
const VARINT_SHIFT: u32 = 7;
const VARINT_MORE: u8 = 1 << VARINT_SHIFT;

pub trait Wire<'a>: Sized {
    fn put(&self, out: &mut WireWriter<'_>);
    fn take(input: &mut WireReader<'a>) -> Self;
}

#[derive(Clone, Copy)]
pub enum Positions {
    Kept,
    Blank,
}

pub struct WireWriter<'r> {
    bytes: Vec<u8>,
    symbol_of: &'r dyn Fn(&str) -> u32,
    positions: Positions,
    table_names: &'r [&'r str],
}

impl<'r> WireWriter<'r> {
    pub fn new(symbol_of: &'r dyn Fn(&str) -> u32, positions: Positions) -> Self {
        WireWriter { bytes: Vec::new(), symbol_of, positions, table_names: &[] }
    }

    pub fn with_table_names(self, table_names: &'r [&'r str]) -> Self {
        WireWriter { table_names, ..self }
    }

    pub fn table_index(&self, name: &str) -> usize {
        let found = self.table_names.iter().position(|candidate| *candidate == name);
        found.expect("the loader checked that every called table exists")
    }

    pub fn position(&mut self, value: u32) {
        match self.positions {
            Positions::Kept => value.put(self),
            Positions::Blank => 0u32.put(self),
        }
    }

    pub fn byte(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub fn symbol(&self, text: &str) -> u32 {
        (self.symbol_of)(text)
    }

    fn unsigned(&mut self, mut value: u64) {
        while value >= u64::from(VARINT_MORE) {
            self.byte(value as u8 | VARINT_MORE);
            value >>= VARINT_SHIFT;
        }
        self.byte(value as u8);
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

pub fn seal(signature: u64, body: &[u8]) -> Vec<u8> {
    let version = FORMAT_VERSION.to_le_bytes();
    [&MAGIC[..], &version, &signature.to_le_bytes(), body].concat()
}

pub struct WireReader<'a> {
    section: &'static str,
    rest: &'a [u8],
    store: Store<'a>,
}

impl<'a> WireReader<'a> {
    pub fn open(section: &'static str, bytes: &'a [u8], signature: u64, store: Store<'a>) -> Self {
        let mut input = WireReader { section, rest: bytes, store };
        if input.raw(MAGIC.len()) != MAGIC {
            input.fail("magic bytes");
        }
        if input.raw(size_of::<u32>()) != FORMAT_VERSION.to_le_bytes() {
            input.fail("format version");
        }
        if input.raw(size_of::<u64>()) != signature.to_le_bytes() {
            input.fail("skeleton signature");
        }
        input
    }

    pub fn fail(&self, what: &str) -> ! {
        panic!("{}: bad wire data: {what}", self.section)
    }

    pub fn finish(&self) {
        if !self.rest.is_empty() {
            self.fail("trailing bytes");
        }
    }

    fn raw(&mut self, len: usize) -> &'a [u8] {
        let Some((found, rest)) = self.rest.split_at_checked(len) else { self.fail("short input") };
        self.rest = rest;
        found
    }

    pub fn byte(&mut self) -> u8 {
        self.raw(1)[0]
    }

    fn unsigned(&mut self) -> u64 {
        let mut value = 0;
        for shift in (0..u64::BITS).step_by(VARINT_SHIFT as usize) {
            let byte = self.byte();
            let part = u64::from(byte & !VARINT_MORE);
            if part > u64::MAX >> shift {
                break;
            }
            value |= part << shift;
            if byte & VARINT_MORE == 0 {
                return value;
            }
        }
        self.fail("integer too long")
    }

    fn narrowed<T: TryFrom<u64>>(&mut self) -> T {
        let value = self.unsigned();
        T::try_from(value).unwrap_or_else(|_| self.fail("integer out of range"))
    }
}

macro_rules! unsigned_wire {
    ($($ty:ty),+) => {$(
        impl<'a> Wire<'a> for $ty {
            fn put(&self, out: &mut WireWriter<'_>) {
                out.unsigned(*self as u64);
            }

            fn take(input: &mut WireReader<'a>) -> Self {
                input.narrowed()
            }
        }
    )+};
}

unsigned_wire!(u16, u32, u64, usize);

impl<'a> Wire<'a> for u8 {
    fn put(&self, out: &mut WireWriter<'_>) {
        out.byte(*self);
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        input.byte()
    }
}

impl<'a> Wire<'a> for bool {
    fn put(&self, out: &mut WireWriter<'_>) {
        out.byte(u8::from(*self));
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        match input.byte() {
            0 => false,
            1 => true,
            _ => input.fail("bool"),
        }
    }
}

macro_rules! signed_wire {
    ($($ty:ty),+) => {$(
        impl<'a> Wire<'a> for $ty {
            fn put(&self, out: &mut WireWriter<'_>) {
                let value = i64::from(*self);
                out.unsigned(((value << 1) ^ (value >> (i64::BITS - 1))) as u64);
            }

            fn take(input: &mut WireReader<'a>) -> Self {
                let folded = input.unsigned();
                let value = (folded >> 1) as i64 ^ -((folded & 1) as i64);
                <$ty>::try_from(value).unwrap_or_else(|_| input.fail("integer out of range"))
            }
        }
    )+};
}

signed_wire!(i32, i64);

impl<'a> Wire<'a> for char {
    fn put(&self, out: &mut WireWriter<'_>) {
        u32::from(*self).put(out);
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        char::from_u32(u32::take(input)).unwrap_or_else(|| input.fail("char"))
    }
}

impl<'a> Wire<'a> for &'a str {
    fn put(&self, out: &mut WireWriter<'_>) {
        self.len().put(out);
        out.bytes.extend_from_slice(self.as_bytes());
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        let len = usize::take(input);
        std::str::from_utf8(input.raw(len)).unwrap_or_else(|_| input.fail("text"))
    }
}

impl<'a, T: Wire<'a>> Wire<'a> for &'a [T] {
    fn put(&self, out: &mut WireWriter<'_>) {
        self.len().put(out);
        for item in *self {
            item.put(out);
        }
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        let len = usize::take(input);
        if len > input.rest.len() {
            input.fail("slice length");
        }
        let store = input.store;
        store.slice_from_iter((0..len).map(|_| T::take(input)))
    }
}

impl<'a, T: Wire<'a> + Copy> Wire<'a> for &'a T {
    fn put(&self, out: &mut WireWriter<'_>) {
        T::put(self, out);
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        let value = T::take(input);
        input.store.one(value)
    }
}

impl<'a, T: Wire<'a>> Wire<'a> for Option<T> {
    fn put(&self, out: &mut WireWriter<'_>) {
        self.is_some().put(out);
        if let Some(value) = self {
            value.put(out);
        }
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        bool::take(input).then(|| T::take(input))
    }
}

impl<'a, A: Wire<'a>, B: Wire<'a>> Wire<'a> for (A, B) {
    fn put(&self, out: &mut WireWriter<'_>) {
        self.0.put(out);
        self.1.put(out);
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        (A::take(input), B::take(input))
    }
}
