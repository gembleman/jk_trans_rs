macro_rules! record_parse {
    (quoted(), $store:ident, $args:ident) => {
        parse_quoted($store, $args.next().unwrap())?
    };
    (dashed(), $store:ident, $args:ident) => {
        parse_optional_text($store, $args.next().unwrap())?
    };
    (optional(), $store:ident, $args:ident) => {
        parse_optional_quoted($store, $args.next().unwrap())?
    };
    (integer(), $store:ident, $args:ident) => {
        parse_integer($args.next().unwrap())?
    };
    (named($all:expr, $name:expr, $what:expr, $path:expr), $store:ident, $args:ident) => {
        parse_named($args.next().unwrap(), $all, $name, $what)?
    };
    (with($parse:expr, $emit:expr), $store:ident, $args:ident) => {
        $parse($store, $args.next().unwrap())?
    };
}

macro_rules! record_emit {
    (quoted(), $value:expr) => {
        text($value)
    };
    (dashed(), $value:expr) => {
        text($value)
    };
    (optional(), $value:expr) => {
        option_text($value)
    };
    (integer(), $value:expr) => {
        $value.to_string()
    };
    (named($all:expr, $name:expr, $what:expr, $path:expr), $value:expr) => {
        format!("{}::{:?}", $path, $value)
    };
    (with($parse:expr, $emit:expr), $value:expr) => {
        $emit($value)
    };
}

macro_rules! parse_records {
    ($($ty:ident($parse:ident, $emit_fn:ident) $ctor:literal $unknown:literal $path:literal {
        $($field:ident: $kind:ident($($spec:expr),*)),+ $(,)?
    })+) => {
        $(
            fn $parse<'s>(store: Store<'s>, piece: Piece) -> Result<$ty<'s>, SyntaxError> {
                let built = constructor(piece)?;
                if built.name.text != $ctor {
                    return Err(error_at(built.name, $unknown));
                }
                expect_args(&built, [$(stringify!($field)),+].len())?;
                let mut args = built.args.iter().copied();
                Ok($ty { $($field: record_parse!($kind($($spec),*), store, args)),+ })
            }
        )+
    };
}

macro_rules! emit_records {
    ($($ty:ident($parse:ident, $emit_fn:ident) $ctor:literal $unknown:literal $path:literal {
        $($field:ident: $kind:ident($($spec:expr),*)),+ $(,)?
    })+) => {
        $(
            fn $emit_fn(found: &$ty) -> String {
                let fields = [$(format!("{}: {}", stringify!($field), record_emit!($kind($($spec),*), found.$field))),+];
                format!("{} {{ {} }}", $path, fields.join(", "))
            }
        )+
    };
}

macro_rules! table_records {
    ($generate:ident) => {
        $generate! {
            FixedTail(parse_fixed_tail, fixed_tail)
            "Tail" "unknown FixedTail (possible: Tail)" "ir::FixedTail" {
                join: named(TailJoin::ALL, SchemaEnum::name, "join mode", "schema::TailJoin"),
                text: quoted(),
            }
            FixedPhrase(parse_fixed_phrase, fixed_phrase)
            "Phrase" "unknown FixedPhrase (possible: Phrase)" "ir::FixedPhrase" {
                emit: named(PhraseEmit::ALL, SchemaEnum::name, "emit mode", "schema::PhraseEmit"),
                text: quoted(),
                rule: quoted(),
            }
            NominalWord(parse_nominal_word, nominal_word)
            "Word" "unknown NominalWord (possible: Word)" "ir::NominalWord" {
                emit: named(NominalEmit::ALL, SchemaEnum::name, "emit mode", "schema::NominalEmit"),
                text: quoted(),
                rule: quoted(),
            }
            KotoWord(parse_koto_word, koto_word)
            "Text" "unknown KotoWord (possible: Text)" "ir::KotoWord" {
                text: quoted(),
                rule: quoted(),
            }
            PoliteTail(parse_polite_tail, polite_tail)
            "Polite" "unknown PoliteTail (possible: Polite)" "ir::PoliteTail" {
                text: quoted(),
                flags: named(PoliteFlags::ALL, SchemaEnum::name, "polite attach mode", "schema::PoliteFlags"),
            }
            FunctionJosa(parse_function_josa, function_josa)
            "Josa" "unknown FunctionJosa (possible: Josa)" "ir::FunctionJosa" {
                with_coda: quoted(),
                without_coda: quoted(),
                chain: named(&JosaChain::ALL, JosaChain::name, "stacked particle role", "ir::JosaChain"),
            }
            TailForms(parse_tail_forms, tail_forms)
            "Forms" "a form set is Forms(with, without, pred, plain)" "ir::TailForms" {
                with_coda: dashed(),
                without_coda: dashed(),
                predicate: dashed(),
                plain: dashed(),
            }
            NounHead(parse_noun_head, noun_head)
            "NounHead" "unknown NounHead (possible: NounHead)" "jk_trans_rules_ir::table_data::NounHead" {
                follow: named(
                    &FollowRun::ALL, FollowRun::name, "particle run mode", "jk_trans_rules_ir::table_data::FollowRun"
                ),
                tail: named(&TailNeed::ALL, TailNeed::name, "tail mode", "jk_trans_rules_ir::table_data::TailNeed"),
                lead: optional(),
                link: named(&NounLink::ALL, NounLink::name, "link", "jk_trans_rules_ir::table_data::NounLink"),
                word: quoted(),
            }
            LoanGloss(parse_loan_gloss, loan_gloss)
            "Gloss" "unknown LoanGloss (possible: Gloss)" "jk_trans_rules_ir::table_data::LoanGloss" {
                value: dashed(),
                coda: dashed(),
                letters: dashed(),
            }
            CompoundWord(parse_compound_word, compound_word)
            "Compound" "unknown CompoundWord (possible: Compound)" "jk_trans_rules_ir::lexicon_rules::CompoundWord" {
                lemma: quoted(),
                reading: dashed(),
                kind: named(
                    &CompoundKind::ALL,
                    CompoundKind::name,
                    "result part of speech",
                    "jk_trans_rules_ir::lexicon_rules::CompoundKind"
                ),
                form: dashed(),
                bonus: integer(),
                goshu: with(bake_results::parse_goshu, text),
                note: dashed(),
            }
            NoChainForms(parse_no_chain_forms, no_chain_forms)
            "Forms" "unknown NoChainForms (possible: Forms)" "ir::NoChainForms" {
                korean: quoted(),
                copula: quoted(),
                ask: named(NoChainAsk::ALL, SchemaEnum::name, "tail marker", "schema::NoChainAsk"),
            }
        }
    };
}
