//! The macro that makes a crate's own table of codes (#1350).

/// Makes a crate's own table of failure codes from one row per code: the enum, `ALL`, `as_str`,
/// `from_wire` and `Display` (`docs/spec/error-convention.md`, "Each crate's own codes").
///
/// A row is `Variant = "wire_string";`. Two rows with the same wire string do not build: the
/// lookup's `match` would get an unreachable arm, which the macro denies.
///
/// ```
/// astarot_error_codes::code_table! {
///     /// The codes of an example.
///     pub enum Code {
///         // Comments between the rows are kept for the reader.
///         FirstFailed = "first_failed";
///         SecondFailed = "second_failed";
///     }
/// }
///
/// assert_eq!(Code::ALL, &[Code::FirstFailed, Code::SecondFailed]);
/// assert_eq!(Code::SecondFailed.as_str(), "second_failed");
/// assert_eq!(Code::from_wire("first_failed"), Some(Code::FirstFailed));
/// assert_eq!(Code::from_wire("anything"), None);
/// assert_eq!(Code::FirstFailed.to_string(), "first_failed");
/// ```
///
/// ```compile_fail
/// astarot_error_codes::code_table! {
///     pub enum Code {
///         FirstFailed = "same_failed";
///         SecondFailed = "same_failed";
///     }
/// }
/// ```
#[macro_export]
macro_rules! code_table {
    ($(#[$meta:meta])* $vis:vis enum $name:ident { $($(#[$row:meta])* $variant:ident = $wire:literal;)* }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        $vis enum $name {
            $($(#[$row])* $variant,)*
        }

        impl $name {
            /// Every code, in the order of the table.
            pub const ALL: &'static [$name] = &[$($name::$variant,)*];

            /// The string the code goes by on the wire and in the logs.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $wire,)*
                }
            }

            /// The code with this wire string, read against the table.
            #[deny(unreachable_patterns)]
            pub fn from_wire(wire: &str) -> ::core::option::Option<$name> {
                match wire {
                    $($wire => ::core::option::Option::Some($name::$variant),)*
                    _ => ::core::option::Option::None,
                }
            }
        }

        impl ::core::fmt::Display for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}
