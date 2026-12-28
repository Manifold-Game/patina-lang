//! Trait values on a generic host: what the lowering asks a backend to make for a
//! call through a trait value, made from the mod's own structs.
//!
//! A trait value is its struct's name and its bytes; a call through it works out
//! once which of the mod's structs it is and decodes it into cells
//! ([`patina_ir::DATA_OFFER`], [`patina_ir::DATA_DECODE`]; [`patina_ir::DATA_ENCODE`]
//! where one is made of text or lists), and a trait value's
//! names and bytes are the codec's ([`patina_ir::TRAIT_NAMES`],
//! [`crate::codec::DATA_BYTES`]). None of it asks the host anything, so every host
//! has it; what a host's own data adds (kept kinds) is its backend's.
//!
//! A trait value that crossed to another mod and back names its struct by its key
//! (`<namespace>::<Name>`, its fields after their length), which the mod's own
//! structs are found by too; and on a host that carries struct values between mods
//! (`guest.mods.call-struct`), a value is keyed as it crosses
//! ([`patina_ir::TRAIT_KEY`]; [`crate::wire::with_keyed_traits`]).

use std::collections::BTreeSet;

use patina_ir::{Callee, Inst, Module};
use patina_sema::HostPrelude;

use crate::{codec, scan};

/// Make each trait value function module `m` calls and doesn't define, until none
/// is wanted (a function made may call another), for the mod whose prelude, its
/// own structs with the host's, is `prelude`. A tier that runs a mod's PIR without
/// linking it calls this too.
pub fn trait_fns(m: &mut Module, prelude: &HostPrelude) -> Result<(), String> {
    loop {
        let have: BTreeSet<&str> = m.functions.iter().map(|f| f.name.as_str()).collect();
        let mut wanted = BTreeSet::new();
        for f in &m.functions {
            scan::each_inst(&f.body, &mut |i| {
                if let Inst::Call {
                    callee: Callee::Func(n),
                    ..
                } = i
                    && !have.contains(n.as_str())
                    && (n.starts_with(patina_ir::DATA_OFFER)
                        || n.starts_with(patina_ir::DATA_DECODE)
                        || n.starts_with(patina_ir::DATA_ENCODE)
                        || n.starts_with(patina_ir::TRAIT_NAMES)
                        || n.starts_with(patina_ir::TRAIT_KEY)
                        || n.starts_with(codec::DATA_BYTES)
                        || n == codec::data_time::READ
                        || n == codec::data_time::WRITE)
                {
                    wanted.insert(n.clone());
                }
            });
        }
        if wanted.is_empty() {
            return Ok(());
        }
        for n in wanted {
            let f = if n == codec::data_time::READ {
                // A time in a trait value's struct, which is text in its bytes.
                codec::data_time::read_fn(m)
            } else if n == codec::data_time::WRITE {
                codec::data_time::write_fn()
            } else if let Some(t) = n.strip_prefix(patina_ir::DATA_OFFER) {
                let t = trait_index(&n, t)?;
                let offers = patina_ir::lower::trait_offers(prelude, t);
                // Its own structs' keys too: a value of one that crossed to another
                // mod and back names it so.
                let keys: Vec<String> = (offers.iter())
                    .map(|(name, _)| super::calls::struct_key(prelude, name))
                    .collect();
                codec::data_offer_fn(t, &offers, &keys, m)
            } else if let Some(t) = n.strip_prefix(patina_ir::TRAIT_KEY) {
                let t = trait_index(&n, t)?;
                codec::trait_key_fn(t, &known_structs(prelude, t), m)
            } else if let Some(t) = n.strip_prefix(codec::DATA_BYTES) {
                let t = trait_index(&n, t)?;
                codec::data_bytes_fn(t, &patina_ir::lower::trait_offers(prelude, t))
            } else if let Some(t) = n.strip_prefix(patina_ir::TRAIT_NAMES) {
                codec::trait_names_fn(trait_index(&n, t)?, prelude, m)
            } else {
                let written = n.strip_prefix(patina_ir::DATA_ENCODE);
                let sname = written.unwrap_or(&n[patina_ir::DATA_DECODE.len()..]);
                let s = prelude
                    .structs
                    .iter()
                    .find(|s| s.name == sname)
                    .ok_or_else(|| format!("no struct `{sname}` for `{n}`"))?;
                match written {
                    Some(_) => codec::data_encoder(sname, s.ty),
                    None => codec::data_decoder(sname, s.ty),
                }
            };
            m.functions.push(f);
        }
    }
}

/// Every struct offering trait `t` the mod names, its own and its dependencies':
/// its name as the mod holds it, and its key ([`super::calls::struct_key`]).
fn known_structs(prelude: &HostPrelude, t: u16) -> Vec<(String, String)> {
    (prelude.structs.iter())
        .filter(|s| s.traits.contains(&t))
        .map(|s| (s.name.clone(), super::calls::struct_key(prelude, &s.name)))
        .collect()
}

/// The most bytes a struct's key is, among those the mod names: the room a trait
/// value keyed as it crosses to another mod needs ([`crate::wire::with_keyed_traits`]).
/// None when the mod names no struct offering a trait.
pub fn longest_key(prelude: &HostPrelude) -> Option<usize> {
    (prelude.structs.iter())
        .filter(|s| !s.traits.is_empty())
        .map(|s| super::calls::struct_key(prelude, &s.name).len())
        .max()
}

/// The trait a function's name ends with.
fn trait_index(name: &str, t: &str) -> Result<u16, String> {
    t.parse().map_err(|_| format!("`{name}` names no trait"))
}
