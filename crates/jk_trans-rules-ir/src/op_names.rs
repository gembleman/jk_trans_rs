#[macro_export]
macro_rules! with_ops {
    ($callback:ident) => {
        $callback! {
            Neg "NEG", Pot "POT", Permit "PERMIT", Oblige "OBLIGE", Prohibit "PROHIBIT", Pass "PASS",
            Caus "CAUS", Prog "PROG", Result "RESULT", Want "WANT", Seem "SEEM", Exper "EXPER", Ben "BEN",
            Past "PAST", Guess "GUESS", Hearsay "HEARSAY", Wonder "WONDER", EmbQ "EMBQ", Quote "QUOTE",
            QuoteQ "QUOTE_Q", QuoteImp "QUOTE_IMP", QuoteProp "QUOTE_PROP", Cond "COND",
            Concess "CONCESS", Reason "REASON", Purpose "PURPOSE", Q "Q", Imp "IMP", Prop "PROP",
            NegImp "NEG_IMP", Req "REQ", Rhet "RHET", Remind "REMIND", Hard "HARD"
        }
    };
}

macro_rules! define_op_names {
    ($($variant:ident $name:literal),*) => {
        pub const OP_NAMES: [&str; <[&str]>::len(&[$($name),*])] = [$($name),*];
    };
}

with_ops!(define_op_names);
