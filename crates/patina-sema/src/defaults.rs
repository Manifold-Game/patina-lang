//! Where a trait's default runs: in the mod that declares the trait, whoever
//! offers it [X3; stage 39, the owner's decision, 2026-12-09].
//!
//! A trait's function with a default (`fn twice() -> int => area() * 2`) may be left
//! out by an offerer. What runs then is the trait's own code, in its own mod, with the
//! offering thing as its receiver, reached only through the trait's functions and the
//! host. So a default is one function of one mod, whichever language the offerer is
//! written in, and its mod can change it without its dependents being built again.
//!
//! The build makes three kinds of function for it:
//!
//! - **An offerer in the trait's own mod** has the default compiled in as its own
//!   function ([`crate::items::offered_defaults`]): the same mod, so the same code.
//! - **An offerer in another mod** has a *forward* ([`forward`]): a function of no
//!   code of its own, so its own code's bare `twice()` has something to call, whose
//!   call goes through the host on the offerer's own thing. The mod serves nothing
//!   for the function, so the host runs the trait's mod's default.
//! - **The trait's mod** has a *defaults holder* for each of its `pub` traits with a
//!   default ([`holders`]): a function for each default, its receiver the thing
//!   (`self`, a `thing Trait`) and its code the trait's, in which a bare call of one
//!   of the trait's functions is a call through the trait on the receiver, so an
//!   offerer's own function is the one that runs. The backend serves each to the
//!   host as the trait's default for that function.
//! - **The trait's mod, for a `value trait`, on a host that carries a struct's value
//!   to another mod**, has a *values holder* beside it ([`VALUES_SUFFIX`]): the same
//!   defaults, their receiver the offering value (`self`, the trait's value), for a
//!   struct that leaves one out. A trait of things has none: no struct offers it.

use crate::items::{FnSig, Holder, UnitSig};
use crate::prelude::HostPrelude;
use crate::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt, TypedBody};
use crate::ty::Ty;
use patina_syntax::TextRange;

/// What a defaults holder's name ends with: `Shape#defaults`, a name no code can
/// write.
pub const HOLDER_SUFFIX: &str = "#defaults";

/// What a values holder's name ends with: `Shape#values`, the defaults whose
/// receiver is a struct's value offering the trait.
pub const VALUES_SUFFIX: &str = "#values";

/// What a defaults holder's function's name ends with: `twice#default`, so a bare
/// `twice()` in a default reaches the trait's function on the receiver, never the
/// default itself.
pub const FN_SUFFIX: &str = "#default";

/// The defaults holder of trait `trait_name` (`Shape#defaults`).
pub fn holder_name(trait_name: &str) -> String {
    format!("{trait_name}{HOLDER_SUFFIX}")
}

/// Whether `u` is a defaults holder or a values holder ([`holders`]).
pub fn is_holder(u: &UnitSig) -> bool {
    holder_trait(u).is_some() || value_holder_trait(u).is_some()
}

/// The trait whose defaults `u` holds for a thing, when it is a defaults holder
/// ([`holders`]).
pub fn holder_trait(u: &UnitSig) -> Option<u16> {
    match u.holder {
        Holder::Extend(Ty::Thing(t)) if u.name.ends_with(HOLDER_SUFFIX) => Some(t),
        _ => None,
    }
}

/// The trait whose defaults `u` holds for a struct's value, when it is a values
/// holder ([`holders`]).
pub fn value_holder_trait(u: &UnitSig) -> Option<u16> {
    match u.holder {
        Holder::Extend(Ty::Trait(t)) if u.name.ends_with(VALUES_SUFFIX) => Some(t),
        _ => None,
    }
}

/// Whether trait `tr` is one of the mod's own that other mods may offer, with at
/// least one default: one the mod serves defaults of.
fn serves_defaults(prelude: &HostPrelude, tr: &crate::prelude::TraitSig) -> bool {
    !tr.file.is_empty()
        && !crate::items::defaults_elsewhere(prelude, tr)
        && prelude.publics.contains(&tr.name)
        && tr.fns.iter().any(|f| f.has_default)
}

/// The mod's defaults holders: one for each of its `pub` traits with a default, its
/// receiver a thing that offers the trait, holding a function for each default
/// ([`FN_SUFFIX`]), checked and built as the mod's own code is; and, for a value
/// trait where the host carries a struct's value to another mod, a values holder
/// beside it, its receiver the trait's value.
pub fn holders(prelude: &HostPrelude) -> Vec<UnitSig> {
    let values = !prelude.limits.lacks(crate::limits::Lack::StructDefaults);
    let mut out = Vec::new();
    for (t, tr) in prelude.traits.iter().enumerate() {
        if !serves_defaults(prelude, tr) {
            continue;
        }
        out.push(holder(tr, Ty::Thing(t as u16), holder_name(&tr.name)));
        // Only a value trait has values: a struct offers no other [stage 41].
        if values && tr.kind == crate::prelude::TraitKind::Value {
            let name = format!("{}{VALUES_SUFFIX}", tr.name);
            out.push(holder(tr, Ty::Trait(t as u16), name));
        }
    }
    out
}

/// Trait `tr`'s defaults holder `name`, its receiver of type `me`.
fn holder(tr: &crate::prelude::TraitSig, me: Ty, name: String) -> UnitSig {
    let fns: Vec<FnSig> = tr
        .fns
        .iter()
        .filter(|f| f.has_default)
        .map(|tf| {
            let qualified = format!("{name}.{}", tf.name);
            let mut f = crate::items::trait_fn_sig(
                tr,
                tf,
                tr.name_range,
                qualified,
                Some(("self".to_string(), me)),
            );
            f.name = format!("{}{FN_SUFFIX}", tf.name);
            f
        })
        .collect();
    UnitSig {
        name,
        name_range: tr.name_range,
        file: tr.file.clone(),
        vars: Vec::new(),
        settings: Vec::new(),
        needs: Vec::new(),
        events: Vec::new(),
        fns,
        handlers: Vec::new(),
        upgrade: None,
        holder: Holder::Extend(me),
        local_side: None,
        side: crate::surface::SideRole::Authority,
        offers: Vec::new(),
        unknown_offers: false,
        ext: Default::default(),
        public: false,
        foreign: None,
        internal_fns: Vec::new(),
        for_type: None,
        glue_for: None,
        consts: Vec::new(),
        misnamed: Vec::new(),
    }
}

/// The body of forward `fi` of unit `ci` ([`crate::items::DefaultOf::in_its_mod`]):
/// its call of the trait's function, through the host, on the unit's own thing (an
/// attached or per-handle unit's: itself where the trait is wanted) or on its own
/// value (a struct's: itself as the trait's value), its parameters passed on and a
/// failure passed up. None for a function that isn't a forward, or a unit whose
/// thing the mod keys nothing of.
pub fn forward(ci: usize, comp: &UnitSig, fi: usize, prelude: &HostPrelude) -> Option<TypedBody> {
    let f = comp.fns.get(fi)?;
    let d = f.default_of.as_ref().filter(|d| d.in_its_mod)?;
    let t = prelude.traits.iter().position(|x| x.name == d.trait_name)? as u16;
    let tr = &prelude.traits[t as usize];
    let method = tr.fns.iter().position(|x| x.name == d.function)?;
    let range = TextRange::empty(f.name_range.start);
    let at = |kind: ExprKind, ty: Ty| Expr { kind, ty, range };
    let locals: Vec<Local> = f
        .params
        .iter()
        .map(|p| Local {
            name: p.name.clone(),
            ty: p.ty,
            mutable: false,
            range,
        })
        .collect();
    let params: Vec<LocalId> = (0..locals.len() as u32).map(LocalId).collect();
    let (thing, args) = match comp.holder {
        // A struct: its value, `self`, as the trait's value.
        Holder::Struct(_) => {
            let me = at(ExprKind::Local(LocalId(0)), locals.first()?.ty);
            let thing = at(
                ExprKind::ToTrait {
                    value: Box::new(me),
                    name: comp.name.clone(),
                },
                Ty::Trait(t),
            );
            (thing, &params[1..])
        }
        // A unit: its own thing, as `self` is where the trait is wanted.
        Holder::Kind(_) => {
            let key = prelude.unit_keys.get(&comp.name)?;
            let thing = at(
                ExprKind::OwnThing {
                    entity: Box::new(at(ExprKind::SelfEntity, prelude.carrier())),
                    offer: patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET),
                },
                Ty::Thing(t),
            );
            (thing, &params[..])
        }
        _ => return None,
    };
    let args: Vec<Expr> = args
        .iter()
        .map(|l| at(ExprKind::Local(*l), locals[l.0 as usize].ty))
        .collect();
    let fails = f.fails.filter(|_| matches!(thing.ty, Ty::Thing(_)));
    let call = at(
        ExprKind::TraitCall {
            thing: Box::new(thing),
            trait_id: t,
            method,
            name: format!("{}.{}", tr.name, d.function),
            args,
            fails,
            forward: true,
        },
        f.ret,
    );
    let value = match fails {
        Some(_) => at(ExprKind::Try(Box::new(call)), f.ret),
        None => call,
    };
    Some(TypedBody {
        qualified: f.qualified.clone(),
        unit: comp.name.clone(),
        unit_index: ci as u16,
        kind: BodyKind::Fn,
        event: String::new(),
        locals,
        params,
        ret: f.ret,
        fails: f.fails,
        stmts: vec![Stmt::Return {
            value: Some(value),
            range,
        }],
        range,
        header: range,
    })
}
