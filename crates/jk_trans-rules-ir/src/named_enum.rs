macro_rules! named_enum {
    (@def $(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident),+ }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
        $(#[$meta])*
        pub enum $name {
            $($(#[$vmeta])* $variant),+
        }
    };
    (@enum $(#[$meta:meta])* $name:ident { $($variant:ident),+ }) => {
        named_enum!(@def $(#[$meta])* $name { $($variant),+ });

        impl $name {
            pub const ALL: [$name; { [$($name::$variant),+].len() }] = [$($name::$variant),+];
        }
    };
    (@accessor $name:ident $accessor:ident { $($variant:ident => $text:expr),+ }) => {
        impl $name {
            pub const fn $accessor(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }
        }
    };
    (@lookup $name:ident) => {
        impl $name {
            pub fn from_name(text: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|value| value.name() == text)
            }

            pub fn names() -> Vec<&'static str> {
                Self::ALL.iter().map(|value| value.name()).collect()
            }
        }
    };
    (@schema $(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident),+ }) => {
        named_enum!(@def $(#[$meta])* $name { $($(#[$vmeta])* $variant),+ });
        named_enum!(@accessor $name name { $($variant => stringify!($variant)),+ });
        named_enum!(@lookup $name);
    };
    ($(#[$meta:meta])* $name:ident { $($variant:ident),+ $(,)? }) => {
        named_enum!(@enum $(#[$meta])* $name { $($variant),+ });
        named_enum!(@accessor $name name { $($variant => stringify!($variant)),+ });
        named_enum!(@lookup $name);
    };
    ($name:ident { $($variant:ident = $text:literal => $keyword:literal),+ $(,)? }) => {
        named_enum!($name { $($variant = $text),+ });
        named_enum!(@accessor $name keyword { $($variant => $keyword),+ });
    };
    ($name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        named_enum!(@enum $name { $($variant),+ });
        named_enum!(@accessor $name name { $($variant => $text),+ });
        named_enum!(@lookup $name);
    };
    ($name:ident . $accessor:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        named_enum!(@enum $name { $($variant),+ });
        named_enum!(@accessor $name $accessor { $($variant => $text),+ });
    };
}

macro_rules! slot_fn_enum {
    ($name:ident { $($variant:ident $({ $($field:ident : $kind:ty),+ $(,)? })? = $text:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
        pub enum $name {
            $($variant $({ $($field: $kind),+ })?),+
        }

        impl SlotFn for $name {
            fn ident(self) -> &'static str {
                match self {
                    $($name::$variant { .. } => stringify!($variant)),+
                }
            }

            fn fields(self) -> Vec<(&'static str, FieldSlot)> {
                match self {
                    $($name::$variant { $($($field,)+)? .. } => {
                        vec![$($((stringify!($field), FieldSlot::from($field)),)+)?]
                    }),+
                }
            }
        }

        impl $name {
            pub fn names() -> Vec<&'static str> {
                vec![$($text),+]
            }

            #[allow(unused_variables)]
            pub fn from_name<S: LetScope + ?Sized>(
                text: &str,
                scope: &S,
            ) -> Result<Option<Self>, LetMissing> {
                let function = match text {
                    $($text => $name::$variant $({
                        $($field: let_field(scope, stringify!($field))?),+
                    })?,)+
                    _ => return Ok(None),
                };
                Ok(Some(function))
            }
        }
    };
}
