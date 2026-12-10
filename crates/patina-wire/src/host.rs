//! A host's own value types, encoded as the host declares (patina-wire 1, "Host
//! value types").
//!
//! A host type that crosses a call (Manifold's point, block position, item stack)
//! is a fixed row of machine values, its slots, which the host's profile lists
//! (`surface.types.reprs.<word>.flat`). Its `wire` lists how those slots are
//! written, one [`Part`] after another, each covering one slot or, for text, two:
//!
//! ```json
//! "point":    { "flat": ["f64", "f64", "f64"], "wire": ["float", "float", "float"] }
//! "blockpos": { "flat": ["i64", "i64", "i64"], "wire": ["int", "int", "int"] }
//! "stack":    { "flat": ["i32", "i32", "i32", "i64"], "wire": ["handle", "text", "int"] }
//! ```
//!
//! A Rust producer writes a host value with the [`crate::Writer`] method each
//! part names, over its slots in order; a code generator reads the parts from the
//! host's profile.

/// One part of a host value's encoding: a word of its profile's `wire` list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    /// `"int"`: a 64-bit slot, as an `int` ([`crate::Writer::int`]).
    Int,
    /// `"float"`: a 64-bit float slot, as a `float` ([`crate::Writer::float`]).
    Float,
    /// `"bool"`: a 32-bit slot, as a `bool` ([`crate::Writer::bool`]).
    Bool,
    /// `"varint"`: a slot, unsigned, as a varint ([`crate::Writer::varint`]).
    Varint,
    /// `"handle"`: a slot holding a handle the Patina run holds a unique value by,
    /// as a varint. A host-run handle: not for non-Patina producers in version 1.
    Handle,
    /// `"text"`: two 32-bit slots, the text's address and length, as text
    /// ([`crate::Writer::text`]).
    Text,
}

impl Part {
    /// Every part, in the order the specification lists them.
    pub const ALL: [Part; 6] = [
        Part::Int,
        Part::Float,
        Part::Bool,
        Part::Varint,
        Part::Handle,
        Part::Text,
    ];

    /// The part a profile's word names: `"int"`, `"float"`, `"bool"`, `"varint"`,
    /// `"handle"` or `"text"`.
    pub fn from_word(word: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| p.word() == word)
    }

    /// The profile's word for the part.
    pub fn word(self) -> &'static str {
        match self {
            Part::Int => "int",
            Part::Float => "float",
            Part::Bool => "bool",
            Part::Varint => "varint",
            Part::Handle => "handle",
            Part::Text => "text",
        }
    }

    /// How many of the layout's slots the part covers: two for text, else one.
    pub fn slots(self) -> usize {
        match self {
            Part::Text => 2,
            _ => 1,
        }
    }
}
