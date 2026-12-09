//! A unit's identity on a generic host's wire: `<mod>::<Unit>`, the mod that
//! declares it named by its id and the unit by its own name there
//! ([`patina_sema::unit_identity`]).
//!
//! Code names a unit as its file holds it: `Bell`, or `bells.Bell` when the mod or
//! another dependency also has a `Bell` (`patina_sema::HostPrelude::dep_units`).
//! That spelling depends on the mods around the caller, so it never reaches the
//! host. Every name a module hands its host of a unit is the unit's identity,
//! however the code wrote it: what `guest.find.all` and `near` find, and what
//! `guest.instances.load` and `save` keep and ask after. A host resolves it
//! without guessing (split at `::`: the mod, then its unit), and an unrelated mod's
//! `Bell` is never taken for the one a dependency offers. The call ABI's
//! [`super::calls::unit_id`] is the identity's hash, and an event between mods is
//! named `<identity>.<event>` ([`patina_sema::mod_event_name`]).

use std::collections::BTreeMap;

use patina_ir::Module;
use patina_ir::Operand;
use patina_ir::build::i32c;
use patina_sema::UnitSig;

/// The identity of each unit a mod's code names, by the name the mod holds it
/// under: its own units' and its dependencies'.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnitNames {
    /// The mod's own id, which its own units' identities name.
    mod_id: String,
    by_held: BTreeMap<String, String>,
}

impl UnitNames {
    /// The identities of mod `mod_id`'s own units (`own`, each held by its own
    /// name) and of its dependencies' units it holds (`foreign`, each knowing its
    /// mod: [`UnitSig::foreign`]).
    pub fn of(mod_id: &str, own: &[UnitSig], foreign: &[UnitSig]) -> UnitNames {
        let mut by_held = BTreeMap::new();
        for u in own {
            by_held.insert(u.name.clone(), patina_sema::unit_identity(mod_id, &u.name));
        }
        for u in foreign {
            let module = u.foreign.as_deref().unwrap_or(mod_id);
            let identity = patina_sema::unit_identity(module, u.local_name());
            by_held.insert(u.name.clone(), identity);
        }
        UnitNames {
            mod_id: mod_id.to_string(),
            by_held,
        }
    }

    /// The identity of `own`, one of the mod's own units.
    pub fn own(&self, own: &UnitSig) -> String {
        patina_sema::unit_identity(&self.mod_id, &own.name)
    }

    /// The identity of the unit the mod holds as `held` (`Bell`, `chimes.Bell`),
    /// if the mod or a dependency has one.
    pub fn identity(&self, held: &str) -> Option<&str> {
        self.by_held.get(held).map(String::as_str)
    }

    /// [`Self::identity`], or why there is none: a unit the code names that no
    /// mod has is a compiler bug the link reports.
    pub(super) fn of_held(&self, held: &str) -> Result<&str, String> {
        self.identity(held).ok_or_else(|| {
            format!("the mod's code names the unit `{held}`, which neither it nor a dependency has")
        })
    }
}

/// A unit's identity as data of the module: its bytes and their count, as a host
/// function taking a `string` is passed it.
pub(super) fn data(m: &mut Module, identity: &str) -> (Operand, Operand) {
    let d = m.data(identity.as_bytes().to_vec());
    (Operand::Data(d), i32c(identity.len() as i32))
}
