pub use bumpalo::Bump;

#[derive(Clone, Copy)]
pub struct Store<'a> {
    bump: &'a Bump,
}

impl<'a> Store<'a> {
    pub fn new(bump: &'a Bump) -> Self {
        Store { bump }
    }

    pub fn bump(&self) -> &'a Bump {
        self.bump
    }

    pub fn text(&self, text: &str) -> &'a str {
        self.bump.alloc_str(text)
    }

    pub fn slice<T: Copy>(&self, items: &[T]) -> &'a [T] {
        self.bump.alloc_slice_copy(items)
    }

    pub fn slice_from_iter<T, I>(&self, items: I) -> &'a [T]
    where
        I: IntoIterator<Item = T>,
        I::IntoIter: ExactSizeIterator,
    {
        const { assert!(!std::mem::needs_drop::<T>()) };
        self.bump.alloc_slice_fill_iter(items)
    }

    pub fn one<T: Copy>(&self, value: T) -> &'a T {
        self.bump.alloc(value)
    }
}
