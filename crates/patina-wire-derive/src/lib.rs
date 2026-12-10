//! `#[derive(Wire)]` and `#[derive(Spell)]` for `patina-wire`.
//!
//! Use them through `patina-wire`'s `derive` feature (`patina_wire::{Wire, Spell}`),
//! not from this crate.
//!
//! - **`Wire`** writes a struct's fields in declaration order, and an enum as its
//!   case's position among the variants (from 0, whatever discriminant a variant
//!   is given) followed by that variant's fields in order. An enum none of whose
//!   variants has fields also gets the niche Patina gives such an enum: its
//!   `Option` writes none as the case `u32::MAX` and some with no tag byte.
//! - **`Spell`** spells the type as the Patina type it stands for: a struct
//!   `struct Name{field:type,…}`, an enum `enum Name{case,…}` or, when a case
//!   carries values, `enum Name{case(field:type,…),…}`. Fields keep their Rust
//!   names; a variant's name is written in snake case (`TooPoor` is `too_poor`), as
//!   Patina names its cases. Patina's fields are named, so `Spell` refuses a tuple
//!   struct or a tuple variant.
//!
//! `#[wire(rename = "name")]` on the type, a field or a variant gives the name
//! `Spell` writes instead. It changes no bytes: names are never on the wire.

use proc_macro::TokenStream;
use syn::{DeriveInput, parse_macro_input};

mod names;
mod spell;
mod wire;

/// `patina_wire::Wire` for a struct or an enum, in declaration order.
#[proc_macro_derive(Wire, attributes(wire))]
pub fn derive_wire(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    wire::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// `patina_wire::Spell` for a struct with named fields or an enum.
#[proc_macro_derive(Spell, attributes(wire))]
pub fn derive_spell(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    spell::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}
