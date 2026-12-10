//! A type's spelling in a signature (`docs/reference/signatures.md`): its structure
//! all the way down, so two mods agree on a call's bytes exactly when they agree on
//! its spelling. The grammar is `patina_wire::spell`'s, which a Rust producer spells
//! its types with too; this module spells a checked [`Ty`] by it.
//!
//! A host spells the types whose spelling is its own (Manifold: a thing and a trait
//! value by their trait's key, an amount by its kind's key) through the `host`
//! function every call takes: it is asked first, at every depth.

use patina_sema::{HostPrelude, Ty};
use patina_wire::spell as grammar;

pub use patina_wire::signature::Signature;

/// The spelling of `ty`: `host`'s when it gives one, else the core's grammar. A
/// struct or an enum is spelled by its name as its own mod declares it, without a
/// qualifier (both sides of a call hold a dependency's type under that name [X1]),
/// a host type by its name, and a type no call carries by its name in messages.
pub fn spell(ty: Ty, prelude: &HostPrelude, host: &dyn Fn(Ty) -> Option<String>) -> String {
    if let Some(s) = host(ty) {
        return s;
    }
    let fields = |list| field_list(list, prelude, host);
    let bare = HostPrelude::bare;
    match ty {
        Ty::Struct(s) => grammar::structure(bare(&s.name), &fields(&s.fields)),
        Ty::Payload(p) => {
            let cases: Vec<(&str, Vec<(&str, String)>)> = p
                .cases
                .iter()
                .map(|(c, values)| (c.as_str(), fields(values)))
                .collect();
            grammar::payload_enum(bare(&p.name), &cases)
        }
        Ty::Enum(e) => match prelude.enums.get(e as usize) {
            Some(sig) => {
                let cases: Vec<&str> = sig.cases.iter().map(String::as_str).collect();
                grammar::plain_enum(bare(&sig.name), &cases)
            }
            None => "enum ?".into(),
        },
        Ty::Host(h) => prelude.type_name(h.id),
        Ty::Opt(t) => grammar::optional(&spell(*t, prelude, host)),
        Ty::List(t) => grammar::list(&spell(*t, prelude, host)),
        Ty::Map(kv) => grammar::map(&spell(kv.0, prelude, host), &spell(kv.1, prelude, host)),
        other => other.to_string(),
    }
}

/// Each field's name and spelling, in order.
fn field_list<'a>(
    fields: &'a [(String, Ty)],
    prelude: &HostPrelude,
    host: &dyn Fn(Ty) -> Option<String>,
) -> Vec<(&'a str, String)> {
    fields
        .iter()
        .map(|(n, t)| (n.as_str(), spell(*t, prelude, host)))
        .collect()
}
