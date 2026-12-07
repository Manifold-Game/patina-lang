//! How a type is spelled in a signature (`docs/reference/signatures.md`): its
//! structure all the way down, so two sides agree on a function's bytes exactly
//! when they agree on its spelling.
//!
//! The functions here build each form of the grammar; [`Spell`] gives a Rust
//! type's spelling with them, and Patina's compiler spells its own types with the
//! same functions.
//!
//! ```
//! use patina_wire::spell;
//!
//! assert_eq!(spell::list("int"), "[int]");
//! assert_eq!(spell::optional(&spell::map("string", "float")), "[string:float]?");
//! assert_eq!(
//!     spell::structure("Order", &[("item", "string".into()), ("count", "int".into())]),
//!     "struct Order{item:string,count:int}"
//! );
//! ```

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// A Rust type's spelling as the Patina type it stands for.
///
/// Implemented for the core types and derived with `#[derive(Spell)]` (feature
/// `derive`) for a struct with named fields and an enum. A tuple has none: Patina
/// has no tuple type.
pub trait Spell {
    /// The spelling: `int`, `[string]`, `struct Order{item:string,count:int}`.
    fn spelling() -> String;
}

/// `struct Name{field:type,…}`: a struct's name as its mod declares it, without a
/// qualifier, and its fields by name and type, in order.
pub fn structure(name: &str, fields: &[(&str, String)]) -> String {
    format!("struct {name}{{{}}}", field_list(fields))
}

/// `enum Name{case,…}`: an enum none of whose cases carries values, its cases by
/// name in order.
pub fn plain_enum(name: &str, cases: &[&str]) -> String {
    format!("enum {name}{{{}}}", cases.join(","))
}

/// `enum Name{case(field:type,…),…}`: an enum one of whose cases carries values.
/// Every case is spelled with its parentheses, a case without values as `case()`.
pub fn payload_enum(name: &str, cases: &[(&str, Vec<(&str, String)>)]) -> String {
    let cases: Vec<String> = cases
        .iter()
        .map(|(c, fields)| format!("{c}({})", field_list(fields)))
        .collect();
    format!("enum {name}{{{}}}", cases.join(","))
}

/// `T?`.
pub fn optional(inner: &str) -> String {
    format!("{inner}?")
}

/// `[T]`.
pub fn list(item: &str) -> String {
    format!("[{item}]")
}

/// `[K:V]`.
pub fn map(key: &str, value: &str) -> String {
    format!("[{key}:{value}]")
}

fn field_list(fields: &[(&str, String)]) -> String {
    let fields: Vec<String> = fields.iter().map(|(n, t)| format!("{n}:{t}")).collect();
    fields.join(",")
}

macro_rules! named {
    ($word:literal: $($t:ty),*) => {$(
        impl Spell for $t {
            fn spelling() -> String {
                String::from($word)
            }
        }
    )*};
}

named!("int": i8, i16, i32, i64, u8, u16, u32);
named!("float": f64);
named!("bool": bool);
named!("string": String);
named!("nothing": ());

impl<T: Spell> Spell for Box<T> {
    fn spelling() -> String {
        T::spelling()
    }
}

impl<T: Spell> Spell for Option<T> {
    fn spelling() -> String {
        optional(&T::spelling())
    }
}

impl<T: Spell> Spell for Vec<T> {
    fn spelling() -> String {
        list(&T::spelling())
    }
}

impl<K: Spell, V: Spell> Spell for BTreeMap<K, V> {
    fn spelling() -> String {
        map(&K::spelling(), &V::spelling())
    }
}
