//! Trait values on a generic host: what the lowering asks a backend to make for a
//! call through a trait value, made from the mod's own structs.
//!
//! A trait value is its struct's name and its bytes; a call through it works out
//! once which of the mod's structs it is and decodes it into cells
//! ([`patina_ir::DATA_OFFER`], [`patina_ir::DATA_DECODE`]), and a trait value's
//! names and bytes are the codec's ([`patina_ir::TRAIT_NAMES`],
//! [`crate::codec::DATA_BYTES`]). None of it asks the host anything, so every host
//! has it; what a host's own data adds (another mod's structs, kept kinds) is its
//! backend's.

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
                        || n.starts_with(patina_ir::TRAIT_NAMES)
                        || n.starts_with(codec::DATA_BYTES))
                {
                    wanted.insert(n.clone());
                }
            });
        }
        if wanted.is_empty() {
            return Ok(());
        }
        for n in wanted {
            let f = if let Some(t) = n.strip_prefix(patina_ir::DATA_OFFER) {
                let t = trait_index(&n, t)?;
                let offers = patina_ir::lower::trait_offers(prelude, t);
                codec::data_offer_fn(t, &offers, &[], m)
            } else if let Some(t) = n.strip_prefix(codec::DATA_BYTES) {
                let t = trait_index(&n, t)?;
                codec::data_bytes_fn(t, &patina_ir::lower::trait_offers(prelude, t))
            } else if let Some(t) = n.strip_prefix(patina_ir::TRAIT_NAMES) {
                codec::trait_names_fn(trait_index(&n, t)?, prelude, m)
            } else {
                let sname = &n[patina_ir::DATA_DECODE.len()..];
                let s = prelude
                    .structs
                    .iter()
                    .find(|s| s.name == sname)
                    .ok_or_else(|| format!("no struct `{sname}` to decode"))?;
                codec::data_decoder(sname, s.ty)
            };
            m.functions.push(f);
        }
    }
}

/// The trait a function's name ends with.
fn trait_index(name: &str, t: &str) -> Result<u16, String> {
    t.parse().map_err(|_| format!("`{name}` names no trait"))
}
