//! Patina's value encoding, **patina-wire 1**, for Rust.
//!
//! A call between mods carries its arguments, its result and its error as bytes in
//! this encoding, and so does an event a host fires at a script. The specification
//! is `docs/reference/value-encoding.md` in the Patina repository; this crate is its
//! reference implementation outside the compiler, and its tests pin the same byte
//! vectors the specification shows.
//!
//! # Writing and reading values
//!
//! Every Patina type a non-Patina mod may use has a Rust type that implements
//! [`Wire`]:
//!
//! | Patina | Rust | Bytes |
//! |---|---|---|
//! | `int` | `i64` (also `i8`–`i32`, `u8`–`u32`) | zigzag varint |
//! | `float` | `f64` | eight bytes, little-endian |
//! | a quantity (`time`, `distance` …) | a host SDK's type of the kind (Manifold's `quantity::Time` …) | its float in the kind's base unit |
//! | `bool` | `bool` | one byte |
//! | `string` | `String` | length, then UTF-8 bytes |
//! | `text` | a host SDK's text type (Manifold's `words::Text`) | length, then the text: the host's message where it translates text for each reader, its words' UTF-8 elsewhere |
//! | `nothing` | `()` | no bytes |
//! | a struct | `#[derive(Wire)] struct` | its fields in order |
//! | an enum | `#[derive(Wire)] enum` | its case's position, then that case's values |
//! | `[T]` | `Vec<T>` | length, then each item (a `T` that takes a byte or more) |
//! | `[K: V]` | `BTreeMap<K, V>` | length, then each key and its value |
//! | `T?` | `Option<T>` | a tag byte, then the value; none for an enum without values (see [`NONE_CASE`]) |
//!
//! ```
//! use patina_wire::{Wire, from_bytes, to_bytes};
//!
//! let bytes = to_bytes(&(3i64, String::from("ada")));
//! assert_eq!(bytes, [6, 3, b'a', b'd', b'a']);
//! let back: (i64, String) = from_bytes(&bytes).unwrap();
//! assert_eq!(back, (3, "ada".into()));
//! ```
//!
//! With the `derive` feature, `#[derive(Wire)]` writes a struct's fields and an
//! enum's case in declaration order, as Patina does:
//!
//! ```
//! # #[cfg(feature = "derive")] {
//! use patina_wire::{Spell, Wire, to_bytes};
//!
//! #[derive(Wire, Spell, Debug, PartialEq)]
//! struct Order { item: String, count: i64 }
//!
//! #[derive(Wire, Spell, Debug, PartialEq)]
//! enum BuyError { SoldOut, TooPoor { need: i64 } }
//!
//! let order = Order { item: "rope".into(), count: 2 };
//! assert_eq!(to_bytes(&order), [4, b'r', b'o', b'p', b'e', 4]);
//! assert_eq!(to_bytes(&BuyError::TooPoor { need: 5 }), [1, 10]);
//! assert_eq!(Order::spelling(), "struct Order{item:string,count:int}");
//! assert_eq!(BuyError::spelling(), "enum BuyError{sold_out(),too_poor(need:int)}");
//! # }
//! ```
//!
//! # Signatures
//!
//! A caller and the function it calls agree on the bytes by the function's
//! signature: a 64-bit FNV-1a hash of its name and its types spelled out
//! ([`signature`], `docs/reference/signatures.md`). [`Spell`] gives a Rust type's
//! spelling, so a Rust producer computes the same hash Patina does.
//!
//! # What is not here
//!
//! Conserved amounts and unique values travel as a handle the Patina run holds them
//! by; only a Patina run can keep their guarantees, so version 1 gives a non-Patina
//! producer no type for them. A host's own value types (a point, an entity) are
//! encoded as the host declares (the specification's "Host value types").

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod error;
pub mod host;
mod impls;
mod reader;
pub mod signature;
pub mod spell;
mod varint;
mod writer;

pub use error::Error;
pub use reader::Reader;
pub use spell::Spell;
pub use varint::{
    BOOL_LEN, CASE_MAX_LEN, FLOAT_LEN, MAX_VARINT_LEN, NONE_CASE, TAG_LEN, unzigzag, zigzag,
};
pub use writer::Writer;

#[cfg(feature = "derive")]
pub use patina_wire_derive::{Spell, Wire};

use alloc::vec::Vec;

/// The encoding version this crate writes and reads, as the specification names
/// it: `patina-wire 1`.
pub const VERSION: u32 = 1;

/// A Rust type written and read as a Patina value.
///
/// Implemented for the core types (see the crate's table), and derived for a
/// struct or an enum with `#[derive(Wire)]` (feature `derive`). An implementation
/// by hand writes what the specification says for the Patina type it stands for,
/// with [`Writer`]'s and [`Reader`]'s primitives.
pub trait Wire: Sized {
    /// Write the value's bytes.
    fn encode(&self, w: &mut Writer);

    /// Read a value, advancing the reader past its bytes.
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error>;

    /// Write an optional value (`T?`). By default a tag byte, 1 then the value or
    /// 0 alone; a type with a value it never takes (a niche) writes none as that
    /// value and some as the value alone. `#[derive(Wire)]` gives an enum without
    /// values the niche [`NONE_CASE`], as Patina does.
    fn encode_option(value: Option<&Self>, w: &mut Writer) {
        match value {
            Some(v) => {
                w.tag(true);
                v.encode(w);
            }
            None => w.tag(false),
        }
    }

    /// Read an optional value (`T?`), as [`Wire::encode_option`] wrote it.
    fn decode_option(r: &mut Reader<'_>) -> Result<Option<Self>, Error> {
        if r.tag()? {
            Self::decode(r).map(Some)
        } else {
            Ok(None)
        }
    }
}

/// The bytes of `value`.
pub fn to_bytes<T: Wire>(value: &T) -> Vec<u8> {
    let mut w = Writer::new();
    value.encode(&mut w);
    w.into_bytes()
}

/// A value read from `bytes`, which it must use whole: bytes left after it are
/// [`Error::Trailing`].
pub fn from_bytes<T: Wire>(bytes: &[u8]) -> Result<T, Error> {
    let mut r = Reader::new(bytes);
    let value = T::decode(&mut r)?;
    r.finish()?;
    Ok(value)
}

/// What `#[derive(Wire)]` and `#[derive(Spell)]` expand to name; not part of the
/// API.
#[doc(hidden)]
pub mod __private {
    pub use alloc::string::String;
    pub use alloc::vec;
    pub use alloc::vec::Vec;
}
