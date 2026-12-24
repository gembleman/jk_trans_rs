use crate::table_ir::ResultKind;

pub trait Shape: 'static {
    const COLUMN_COUNT: usize;
    type In<'a>;
    type Probe<'a>;
    type Result: ResultKind;
}

pub trait TwoPhaseShape: Shape {
    type Choose<'a>;
    type Require<'a>;
}

pub type OutOf<S> = <<S as Shape>::Result as ResultKind>::Payload;

pub mod col {
    use crate::key_mode::KeyMode;
    use std::marker::PhantomData;

    mod sealed {
        pub trait Sealed {}
    }

    pub struct Enum<E>(PhantomData<fn() -> E>);
    pub struct DerivedEnum<E>(PhantomData<fn() -> E>);
    pub struct Facts<E>(PhantomData<fn() -> E>);
    pub struct Text<M>(PhantomData<fn() -> M>);
    pub struct Lexeme(());
    pub struct PrefixTokens(());
    pub struct WholeTokens(());
    pub struct Tokens(());
    pub struct Token(());
    pub struct OptionalToken(());
    pub struct SurfaceRun(());
    pub struct Surface(());
    pub struct Frames(());
    pub struct Prefix(());
    pub struct Suffix(());
    pub struct Whole(());
    pub struct LastWord(());

    pub trait TextMode: sealed::Sealed {
        const MODE: KeyMode;
    }

    pub trait SurfaceKeys: sealed::Sealed {}

    pub trait AtomCells: sealed::Sealed {}

    impl sealed::Sealed for Prefix {}
    impl sealed::Sealed for Suffix {}
    impl sealed::Sealed for Whole {}
    impl sealed::Sealed for LastWord {}
    impl sealed::Sealed for Surface {}
    impl sealed::Sealed for SurfaceRun {}
    impl<M> sealed::Sealed for Text<M> {}
    impl<E> sealed::Sealed for Facts<E> {}
    impl sealed::Sealed for Lexeme {}

    impl TextMode for Prefix {
        const MODE: KeyMode = KeyMode::Prefix;
    }

    impl TextMode for Suffix {
        const MODE: KeyMode = KeyMode::Suffix;
    }

    impl TextMode for Whole {
        const MODE: KeyMode = KeyMode::Whole;
    }

    impl TextMode for LastWord {
        const MODE: KeyMode = KeyMode::LastWord;
    }

    impl SurfaceKeys for Surface {}
    impl SurfaceKeys for SurfaceRun {}
    impl<M: TextMode> SurfaceKeys for Text<M> {}

    impl<E> AtomCells for Facts<E> {}
    impl AtomCells for Lexeme {}
}
