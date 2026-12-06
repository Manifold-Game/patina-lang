//! A holder's saved state as the host keeps it: its parts, which the shape ledger
//! versions ([`crate::ledger`]) and the reload check compares.

use patina_sema::{ComponentSig, Ty};

use crate::ledger::KindlessRow;

/// One part of a holder's saved state, as the host keeps it: a named unit of
/// fields saved and versioned together. Manifold keeps a component's vars in a part
/// per audience (`counter`, `counter--public`) and its settings in one more
/// (`counter--settings`); a host that saves nothing has no parts
/// ([`crate::HostBackend::saved_parts`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPart {
    /// The part's id within the mod: the shape ledger's row key, and what the
    /// reload check compares by. A holder's first part is keyed by the holder
    /// (`counter`, `patina_sema::predict::snake` of its name) and every other by
    /// that key, `--` and the part's own name (`counter--public`): the reload check
    /// finds the parts a holder had by it ([`belongs_to`]).
    pub local_id: String,
    /// It holds the holder's settings, not its vars: versioned, never upgraded.
    pub settings: bool,
    /// The members it holds, in order: indices into the holder's vars, or into its
    /// settings for a settings part.
    pub members: Vec<usize>,
}

impl SavedPart {
    /// Member `i` of `holder` that the part holds (an index of
    /// [`SavedPart::members`]): its name and type.
    pub fn member<'c>(&self, holder: &'c ComponentSig, i: usize) -> (&'c str, Ty) {
        if self.settings {
            let s = &holder.settings[i];
            (&s.name, s.ty)
        } else {
            let v = &holder.vars[i];
            (&v.name, v.ty)
        }
    }
}

/// What the host declares of a part's fields, for the shape ledger
/// ([`crate::HostBackend::part_kinds`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartKinds {
    /// Each member's kind, in [`SavedPart::members`]' order, as the host's runtime is
    /// told it: text with no space and no `;` (Manifold's: `I64`,
    /// `Option(Enum(a|b))`). A changed kind is a new version of the part.
    pub kinds: Vec<String>,
    /// How the ledger reads the part's rows from before kinds were recorded.
    pub kindless: KindlessRow,
}

/// Whether the part `local_id` is one of the holder keyed `holder_key`'s
/// ([`SavedPart::local_id`]'s rule).
pub fn belongs_to(local_id: &str, holder_key: &str) -> bool {
    local_id
        .strip_prefix(holder_key)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("--"))
}
