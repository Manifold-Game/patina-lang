//! Offering a trait to other mods [X3, X4].
//!
//! A component that says it offers a `pub` trait (its own mod's, or a dependency's)
//! is reachable by any mod through the host's offer table: `(component type, the
//! trait function's id) -> a function of the offering mod`. This module makes the
//! offering side: the ids both sides derive from source names, the functions the
//! host runs (each decodes the call's arguments, runs the component's function on
//! the entity's frames and encodes what it gives back), and what the mod declares.
//!
//! A trait that is not `pub` never comes here: only its own mod can name it, and
//! its calls are made inside the mod ([`crate::calling`]).
//!
//! Three kinds of offer are declared for each component and trait:
//!
//! - one for each function the trait promises, under the function's id
//!   ([`method_id`]): the same in every mod that knows the trait;
//! - `#is`, under an id that holds the trait's whole shape ([`is_id`], [`shape`]):
//!   what "offers this trait" means to a query. A mod built against another shape
//!   of the trait has another `#is`, so it is not found, and nothing is ever called
//!   with bytes it would read wrongly;
//! - `#any`, under an id that holds only the trait's name ([`any_id`]): its
//!   function answers the component's key and the shape it was built against, so
//!   that a mismatch can be told to the creator by name.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::lower::flat;
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Module, Operand, ValTy};
use patina_sema::items::FnSig;
use patina_sema::{ComponentSig, HostPrelude};

use crate::decls::type_id;
use crate::glue::{Frame, Glue};
use crate::wire;

/// The mod a trait belongs to: a dependency's id, or the mod being built.
pub fn owner(prelude: &HostPrelude, t: u16) -> &str {
    prelude.mod_of(&prelude.traits[t as usize].name)
}

/// Whether trait `t` is one other mods can name: `pub` in the mod being built, or
/// a dependency's (whose surface holds only what is `pub`).
pub fn crosses(prelude: &HostPrelude, t: u16) -> bool {
    let name = &prelude.traits[t as usize].name;
    prelude.is_foreign(name) || prelude.publics.contains(name)
}

/// The id of function `method` of trait `name` of mod `owner`
/// (`base::Freezable::freeze`): what a call through the trait names.
pub fn method_id(owner: &str, name: &str, method: &str) -> u64 {
    type_id(&format!("{owner}::{name}::{method}"))
}

/// A trait's shape: every function it promises with what it takes and gives, and
/// its events, each type spelled out all the way down ([`wire::spell`]). Parameter
/// names are labels at a call, not part of the bytes, so they are left out.
pub fn shape(prelude: &HostPrelude, t: u16) -> String {
    let tr = &prelude.traits[t as usize];
    let mut out = String::new();
    for f in &tr.fns {
        out.push_str(&signature_text(prelude, f));
        out.push(';');
    }
    for e in &tr.events {
        out.push_str(&format!("event {e};"));
    }
    out
}

fn signature_text(prelude: &HostPrelude, f: &patina_sema::prelude::TraitFn) -> String {
    format!(
        "fn {}({})->{}",
        f.name,
        f.params
            .iter()
            .map(|(_, ty)| wire::spell(*ty, prelude))
            .collect::<Vec<_>>()
            .join(","),
        wire::spell(f.ret, prelude)
    )
}

/// What a function's `FunctionDecl.signature` is: a hash of what it takes and
/// gives, in the encoding caller and callee use.
pub fn signature(prelude: &HostPrelude, f: &patina_sema::prelude::TraitFn) -> u64 {
    type_id(&signature_text(prelude, f))
}

/// The id every offerer of the trait offers when it was built against this shape
/// of it.
pub fn is_id(prelude: &HostPrelude, t: u16) -> u64 {
    let name = &prelude.traits[t as usize].name;
    type_id(&format!(
        "{}::{name}::#is({})",
        owner(prelude, t),
        shape(prelude, t)
    ))
}

/// The id every offerer of the trait offers, whatever shape it was built against.
pub fn any_id(prelude: &HostPrelude, t: u16) -> u64 {
    let name = &prelude.traits[t as usize].name;
    type_id(&format!("{}::{name}::#any", owner(prelude, t)))
}

/// An offered function's name as the engine knows it: `<mod>::<Component>.<fn>`.
pub fn function_name(mod_id: &str, qualified: &str) -> String {
    format!("{mod_id}::{qualified}")
}

pub fn function_id(mod_id: &str, qualified: &str) -> u64 {
    type_id(&function_name(mod_id, qualified))
}

pub fn entry_name(qualified: &str) -> String {
    format!("patina.offer.{qualified}")
}

/// The function every `#is` offer of the mod names: it is never called.
pub const IS_ENTRY: &str = "patina.offer.is";

pub fn is_function_name(mod_id: &str) -> String {
    format!("{mod_id}::#offers")
}

/// The function a component's `#any` offer of a trait names: it answers who the
/// offerer is.
pub fn key_entry(component: &str, trait_name: &str) -> String {
    format!("patina.offer.key.{component}.{trait_name}")
}

pub fn key_function_name(mod_id: &str, component: &str, trait_name: &str) -> String {
    format!("{mod_id}::{component}.#offers {trait_name}")
}

/// One function a component offers for a trait.
pub struct Offered<'a> {
    /// The component's index in the mod.
    pub component: usize,
    pub comp: &'a ComponentSig,
    pub trait_id: u16,
    /// The function's index among the trait's.
    pub method: usize,
    /// The component's own function that answers (one it wrote, or the trait's
    /// default compiled into it).
    pub func: &'a FnSig,
    /// The components a run on the offering component reaches.
    pub reach: Vec<usize>,
}

/// Every function the mod's components offer to other mods, in the components'
/// and the traits' order.
pub fn offered<'a>(
    prelude: &HostPrelude,
    components: &'a [ComponentSig],
    reach: &dyn Fn(usize) -> Vec<usize>,
) -> Vec<Offered<'a>> {
    let mut out = Vec::new();
    for (ci, c) in components.iter().enumerate() {
        if !c.is_component() {
            continue;
        }
        for &(t, _) in &c.offers {
            if !crosses(prelude, t) {
                continue;
            }
            for (mi, tf) in prelude.traits[t as usize].fns.iter().enumerate() {
                if let Some((_, f)) = c.func(&tf.name) {
                    out.push(Offered {
                        component: ci,
                        comp: c,
                        trait_id: t,
                        method: mi,
                        func: f,
                        reach: reach(ci),
                    });
                }
            }
        }
    }
    out
}

impl Glue<'_> {
    /// The lasting id of the entity with handle `entity`, which `emit`, `start`
    /// and amounts act on: the host's answer, or the run fails saying it has none.
    fn lasting_id(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        entity: Operand,
    ) -> Result<patina_ir::Local, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (ref_of, ref_sig) = self.import(m, &entity_if, "ref-of")?;
        let ref_ret = self.types.result_of(&entity_if, "ref-of")?;
        let (rpo, ref_ok, _) = self.types.result_payload(&ref_ret)?;
        let (ropo, entity_ref) = self
            .types
            .option_payload(&ref_ok.ok_or("ref-of gives nothing")?)?;
        let (id_off, _) = self.types.field(&entity_ref, "id")?;
        let no_id = "the server has no lasting id for this thing";
        let (wp, wl) = (m.data(no_id.as_bytes().to_vec()), no_id.len() as i32);
        let rr = Self::alloc(b, self.types.size(&ref_ret).max(16), 8);
        let args = vec![entity, l(rr)];
        self.checked_read(&ref_sig, &args, b)?;
        b.emit(Inst::Call {
            callee: ref_of,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rr), 0);
        let some = b.load(MemTy::U8, l(rr), rpo);
        let none = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(some));
        let bad = b.bin32(BinOp::Or, l(failed), l(none));
        b.if_(l(bad), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(wp), i32c(wl)],
                &[],
            );
        });
        Ok(b.load(MemTy::I64, l(rr), rpo + ropo + id_off))
    }

    /// `patina.offer.<Component>.<fn>(bundle, entity, args, len) -> (bytes, len)`:
    /// a function the component offers for a trait, as the host runs it for
    /// another mod's call. It runs inside the caller's run, on the bundle the host
    /// lends for the call: the entity's frames of the components it reaches are
    /// loaded from it and written back, the arguments are read from the call's
    /// bytes and what it gives back is written as bytes ([`wire`]).
    pub fn offer_entry(
        &self,
        m: &mut Module,
        frames: &[Frame<'_>],
        o: &Offered<'_>,
        prelude: &HostPrelude,
        access: Option<&patina_sema::access::Access>,
    ) -> Result<Function, String> {
        // What the function touches: the parts read, and the ones written back.
        let touch = match access {
            Some(a) => crate::frames::Touch::of(frames, a),
            None => crate::frames::Touch::all(frames),
        };
        let tf = &prelude.traits[o.trait_id as usize].fns[o.method];
        let mut b = FnBuilder::new(
            entry_name(&o.func.qualified),
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, entity, args) = (b.param(0), b.param(1), b.param(2));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        // The host checked the offering component; what it needs must be there too.
        for &c in o.reach.iter().skip(1) {
            let why = format!(
                "the entity has no {}, which {} needs",
                frames[c].component.name, o.comp.name
            );
            let (wp, wl) = (m.data(why.as_bytes().to_vec()), why.len() as i32);
            let present = self.carries(&mut b, frames, c, l(bundle), l(entity));
            let absent = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| {
                b.call_fn(
                    crate::glue_ext::FAIL_HERE,
                    vec![Operand::Data(wp), i32c(wl)],
                    &[],
                );
            });
        }
        let id = self.lasting_id(m, &mut b, l(entity))?;
        let ctx = self.open_frames_touching(&mut b, frames, &o.reach, &touch, l(bundle), l(entity));
        // The arguments, read from the call's bytes.
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let mut call_args = vec![l(ctx), l(entity), l(id)];
        for (_, ty) in &tf.params {
            let outs: Vec<patina_ir::Local> = flat(*ty).into_iter().map(|t| b.local(t)).collect();
            let mut k = 0;
            wire::decode(&mut b, *ty, &outs, &mut k, p);
            call_args.extend(outs.into_iter().map(l));
        }
        let results = flat(tf.ret);
        let r = b.call_fn(&o.func.qualified, call_args, &results);
        // A function that changes nothing has nothing to write back.
        if touch.writes_any(&o.reach) {
            Self::flush_frames(&mut b, ctx);
        }
        // What it gives back, as bytes.
        let mut texts = Vec::new();
        let fixed = wire::room(tf.ret, &r, &mut 0, &mut texts);
        let size = b.set(ValTy::I32, Expr::Op(i32c(fixed.max(1))));
        for t in texts {
            b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(t)));
        }
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(8)],
            &[ValTy::I32],
        )[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        wire::encode(&mut b, tf.ret, &r, &mut 0, q);
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        b.ret(vec![l(buf), l(len)]);
        Ok(b.finish())
    }

    /// [`IS_ENTRY`]: answers nothing.
    pub fn offer_is_entry() -> Function {
        let mut b = FnBuilder::new(
            IS_ENTRY,
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        b.ret(vec![i32c(0), i32c(0)]);
        b.finish()
    }

    /// [`key_entry`]: answers `said`, the component's key and the shape of the
    /// trait it was built against, as text.
    pub fn offer_key_entry(
        m: &mut Module,
        component: &str,
        trait_name: &str,
        said: &str,
    ) -> Function {
        let mut b = FnBuilder::new(
            key_entry(component, trait_name),
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let data = m.data(said.as_bytes().to_vec());
        b.ret(vec![Operand::Data(data), i32c(said.len() as i32)]);
        b.finish()
    }
}
