#[derive(Default)]
pub struct CharSet {
    lowest: u32,
    words: Vec<u64>,
}

impl CharSet {
    pub fn contains(&self, character: char) -> bool {
        let at = u32::from(character).wrapping_sub(self.lowest);
        let word = self.words.get((at / u64::BITS) as usize);
        word.is_some_and(|word| word >> (at % u64::BITS) & 1 != 0)
    }
}

impl FromIterator<char> for CharSet {
    fn from_iter<I: IntoIterator<Item = char>>(characters: I) -> Self {
        let mut sorted: Vec<char> = characters.into_iter().collect();
        sorted.sort_unstable();
        let (Some(&lowest), Some(&highest)) = (sorted.first(), sorted.last()) else {
            return Self::default();
        };
        let lowest = u32::from(lowest);
        let words = (u32::from(highest) - lowest) / u64::BITS + 1;
        let mut set = Self { lowest, words: vec![0; words as usize] };
        for character in sorted {
            let at = u32::from(character) - lowest;
            set.words[(at / u64::BITS) as usize] |= 1 << (at % u64::BITS);
        }
        set
    }
}
