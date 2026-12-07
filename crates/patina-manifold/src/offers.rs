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

use crate::kinds::ManifoldKinds;
use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::lower::flat;
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Module, Operand, ValTy};
use patina_sema::items::FnSig;
use patina_sema::{HostPrelude, Ty, UnitSig};

use crate::decls::type_id;
use crate::glue::{Frame, Glue};
use patina_link::wire;

/// The name a trait's key and its functions' ids give its mod: the namespace that
/// mod keys things in (a dependency's or the mod being built's), so a trait keeps
/// its key whichever pack of a namespace declares it (`base::Freezable` from
/// `base-logic`) [K1].
pub fn owner(prelude: &HostPrelude, t: u16) -> &str {
    prelude.key_ns(prelude.mod_of(&prelude.traits[t as usize].name))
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
    // The trait by its name as its mod declares it (`Freezable` of a held
    // `beltworks.Freezable`) [X1].
    let name = HostPrelude::bare(name);
    type_id(&format!("{owner}::{name}::{method}"))
}

/// A trait's shape: every function it promises with what it takes and gives, and
/// its events, each type spelled out all the way down ([`spell`]). Parameter
/// names are labels at a call, not part of the bytes, so they are left out.
pub fn shape(prelude: &HostPrelude, t: u16) -> String {
    let tr = &prelude.traits[t as usize];
    let mut out = String::new();
    for f in &tr.fns {
        out.push_str(&signature_text(prelude, f));
        out.push(';');
    }
    // An event's values, when it carries any: a hearer reads the bytes an offerer
    // wrote by them. One that carries none keeps the text it always had.
    for e in &tr.events {
        match e.params.is_empty() {
            true => out.push_str(&format!("event {};", e.name)),
            false => out.push_str(&format!(
                "event {}({});",
                e.name,
                e.params
                    .iter()
                    .map(|(_, ty)| spell(*ty, prelude))
                    .collect::<Vec<_>>()
                    .join(",")
            )),
        }
    }
    out
}

fn signature_text(prelude: &HostPrelude, f: &patina_sema::prelude::TraitFn) -> String {
    let mut text = format!(
        "fn {}({})->{}",
        f.name,
        f.params
            .iter()
            .map(|(_, ty)| spell(*ty, prelude))
            .collect::<Vec<_>>()
            .join(","),
        spell(f.ret, prelude)
    );
    // What it fails with, only when it can: a caller built against another error,
    // or none, reads a failure's bytes wrong, so the two must disagree [crossmod-1].
    // A function that can't fail keeps the text, and every shape its bytes.
    if let Some(e) = f.fails {
        text.push_str(&format!(" fails {}", spell(e, prelude)));
    }
    text
}

/// What a function's `FunctionDecl.signature` is: a hash of what it takes and
/// gives, in the encoding caller and callee use.
pub fn signature(prelude: &HostPrelude, f: &patina_sema::prelude::TraitFn) -> u64 {
    type_id(&signature_text(prelude, f))
}

/// A trait's key in the mods' declarations: `<trait's mod>::<Trait>`, as
/// `base::Freezable`, its mod named by the namespace it keys what it declares in
/// (`base` for `base-logic`) [K1].
pub fn trait_key(prelude: &HostPrelude, t: u16) -> String {
    format!(
        "{}::{}",
        owner(prelude, t),
        HostPrelude::bare(&prelude.traits[t as usize].name)
    )
}

/// A trait's id where a search names it: the type id of its key.
pub fn trait_id(prelude: &HostPrelude, t: u16) -> u64 {
    type_id(&trait_key(prelude, t))
}

/// The id of a trait's shape: what two mods must agree on to mean the same trait.
/// The host compares it and never reads it.
pub fn shape_id(prelude: &HostPrelude, t: u16) -> u64 {
    type_id(&shape(prelude, t))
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

/// One function a component offers for a trait.
pub struct Offered<'a> {
    /// The component's index in the mod.
    pub component: usize,
    pub comp: &'a UnitSig,
    pub trait_id: u16,
    /// The function's index among the trait's.
    pub method: usize,
    /// The component's own function that answers (one it wrote, or the trait's
    /// default compiled into it).
    pub func: &'a FnSig,
    /// The components a run on the offering component reaches.
    pub reach: Vec<usize>,
}

/// Every function the mod's components and block types offer to other mods, in
/// their order and the traits'.
pub fn offered<'a>(
    prelude: &HostPrelude,
    components: &'a [UnitSig],
    reach: &dyn Fn(usize) -> Vec<usize>,
) -> Vec<Offered<'a>> {
    let mut out = Vec::new();
    for (ci, c) in components.iter().enumerate() {
        if !c.is_attached() && !c.is_block() && !c.is_item() && !patina_sema::items::is_glue(c) {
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

/// The id a data struct's offers are declared under: `struct_offer_id(key)`, the
/// type id of `<key>#struct`, its key `<namespace>::<Name>` (the engine's
/// `manifold_mod_types::calls::struct_offer_id`, base-lib-4 E5). A library's
/// `calls.call-struct` of the struct a dependent wrote in its data reaches it [K5].
pub fn struct_offer_id(key: &str) -> u64 {
    type_id(&format!("{key}#struct"))
}

/// The id a `Script` the mod's data names is offered under: `script_offer_id(key)`,
/// the type id of `<key>#script`, its key `<mod id>::<name>` (the engine's
/// `manifold_mod_types::calls::script_offer_id`). The dependency whose struct holds
/// the value reaches it with `calls.call-script` [Q1; the owner's decision,
/// 2026-12-05].
pub fn script_offer_id(key: &str) -> u64 {
    type_id(&format!("{key}#script"))
}

/// The shape a `Script` is offered and called with, the offer's method: given a
/// `Player`, it gives a `bool`; the call's bytes are the calling run's entity (its
/// handle, then its lasting id, eight bytes each: the world the script reads is the
/// one it is in), then the player as any call between mods writes one, and the
/// answer a `bool` as one [Q1].
pub fn script_shape() -> u64 {
    type_id("patina::Script(here: Entity, player: Player) -> bool")
}

/// The name a `Script`'s offered function has in the mod (`script.world.Homes.has_bed`)
/// and its entry's, from the name data writes.
pub fn script_fn_name(written: &str) -> String {
    format!("script.{written}")
}

/// One function a struct of the mod offers for a dependency's trait whose fields a
/// dependency's kind of data has: the library reaches it through the host, its
/// struct written in the mod's own data files [K5].
pub struct StructOffered<'a> {
    /// The struct's holder's index in the mod.
    pub component: usize,
    pub comp: &'a UnitSig,
    pub strukt: &'a patina_sema::prelude::StructSig,
    pub trait_id: u16,
    /// The function's index among the trait's.
    pub method: usize,
    /// The struct's own function that answers (one it wrote, or the trait's
    /// default compiled into it).
    pub func: &'a FnSig,
}

/// Every function the mod's structs offer for a dependency's trait its kinds of data
/// take ([`patina_sema::data::dependency_traits`]), and its `pub` structs for a `pub`
/// trait of its own its kinds take ([`patina_sema::data::own_kind_traits`]), in the
/// structs' order and the traits'.
pub fn struct_offered<'a>(
    prelude: &'a HostPrelude,
    components: &'a [UnitSig],
) -> Vec<StructOffered<'a>> {
    let mut wanted: std::collections::BTreeSet<u16> = patina_sema::data::dependency_traits(prelude)
        .into_keys()
        .collect();
    // And a `pub` trait of the mod's own that its kinds take, for its `pub` structs:
    // a dependent's data holds them too, and calls them through the host [Q2;
    // trait-remainders].
    let own_pub: std::collections::BTreeSet<u16> = patina_sema::data::own_kind_traits(prelude)
        .into_iter()
        .filter(|t| {
            let name = &prelude.traits[*t as usize].name;
            !prelude.is_foreign(name) && prelude.publics.contains(name)
        })
        .collect();
    wanted.extend(&own_pub);
    let mut out = Vec::new();
    if wanted.is_empty() {
        return out;
    }
    for (ci, c) in components.iter().enumerate() {
        let patina_sema::items::Holder::Struct(ty) = c.holder else {
            continue;
        };
        let Some(s) = prelude
            .structs
            .iter()
            .find(|s| s.ty == ty && !s.file.is_empty() && !prelude.is_foreign(&s.name))
        else {
            continue;
        };
        let public = prelude.publics.contains(&s.name);
        for &t in s
            .traits
            .iter()
            .filter(|t| wanted.contains(t) && (public || !own_pub.contains(t)))
        {
            for (mi, tf) in prelude.traits[t as usize].fns.iter().enumerate() {
                if let Some((_, f)) = c.func(&tf.name) {
                    out.push(StructOffered {
                        component: ci,
                        comp: c,
                        strukt: s,
                        trait_id: t,
                        method: mi,
                        func: f,
                    });
                }
            }
        }
    }
    out
}

/// `patina.entity.lasting_id(entity) -> id`: [`Glue::lasting_id`] as a function of the
/// module, so code can ask inside a block it builds (a predictable function's entry
/// asks on the server only).
pub const LASTING_ID: &str = "patina.entity.lasting_id";

impl Glue<'_> {
    /// `patina.offer.<Struct>.<fn>(bundle, entity, args, len) -> (reply, len)`: a
    /// function a struct offers for a dependency's trait, as the host runs it for a
    /// library's `calls.call-struct` [K5]. A free call: no entity, no frames. The
    /// call's bytes are the struct (its `self`), as the engine encodes data in the
    /// mod's own schema, then the function's arguments; what it gives back is
    /// written as any offered function's is.
    pub fn struct_offer_entry(
        &self,
        o: &StructOffered<'_>,
        prelude: &HostPrelude,
    ) -> Result<Function, String> {
        let tf = &prelude.traits[o.trait_id as usize].fns[o.method];
        let mut b = FnBuilder::new(
            entry_name(&o.func.qualified),
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, args) = (b.param(0), b.param(2));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        // `self`, read as the mod reads its own data's records: eight bytes a value.
        let shape = flat(o.strukt.ty);
        let cells = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![i32c(8 * shape.len().max(1) as i32), i32c(8)],
            &[ValTy::I32],
        )[0];
        let mut k = 0;
        {
            // The struct's canonical bytes: a time is its text [R8-5].
            let _wire = patina_link::codec::data_time::data_wire();
            patina_link::codec::decode_cells(&mut b, o.strukt.ty, p, cells, 0, &mut k);
        }
        // No entity: a struct's function computes from its values and its arguments.
        let mut call_args = vec![
            i32c(0),
            patina_ir::build::i64c(0),
            patina_ir::build::i64c(0),
        ];
        for (i, vt) in shape.into_iter().enumerate() {
            let mt = match vt {
                ValTy::I32 => MemTy::I32,
                ValTy::I64 => MemTy::I64,
                _ => MemTy::F64,
            };
            call_args.push(l(b.load(mt, l(cells), 8 * i as u32)));
        }
        for (_, ty) in &tf.params {
            let outs: Vec<patina_ir::Local> = flat(*ty).into_iter().map(|t| b.local(t)).collect();
            let mut k = 0;
            wire::decode(&mut b, *ty, &outs, &mut k, p);
            call_args.extend(outs.into_iter().map(l));
        }
        let results = patina_ir::lower::flat_result(tf.ret, tf.fails);
        let r = b.call_fn(&o.func.qualified, call_args, &results);
        let reply = crate::xcalls::answer_bytes(&mut b, tf.ret, tf.fails, &r);
        b.ret(reply.to_vec());
        Ok(b.finish())
    }

    /// `patina.offer.script.<name>(bundle, entity, args, len) -> (reply, len)`: a
    /// world component's function the mod's data names in a dependency's struct
    /// (`world.Homes.has_bed`), as the host runs it for the dependency's
    /// `calls.call-script` [Q1; the owner's decision, 2026-12-05]. A free call: the
    /// calling run's entity comes first in its bytes, and the function made for the
    /// name ([`crate::dialect::brain_getters::target_getters`]) runs as that entity's, so
    /// `world` is the world the caller is in and the function is called on its
    /// carrier, as the mod's own code calls it. It computes only: nothing is written
    /// back.
    pub fn script_offer_entry(
        &self,
        frames: &[Frame<'_>],
        written: &str,
        getter: &str,
    ) -> Function {
        let mut b = FnBuilder::new(
            entry_name(&script_fn_name(written)),
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, args) = (b.param(0), b.param(2));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let entity = b.load(MemTy::I64, l(args), 0);
        let id = b.load(MemTy::I64, l(args), 8);
        let p = b.bin32(BinOp::Add, l(args), i32c(16));
        let player: Vec<patina_ir::Local> =
            flat(self.player).into_iter().map(|t| b.local(t)).collect();
        wire::decode(&mut b, self.player, &player, &mut 0, p);
        // The function reads its component on the world's carrier, through the
        // host: none of the entity's frames is loaded.
        let touch = crate::frames::Touch::all(frames);
        let ctx = self.open_frames_touching(&mut b, frames, &[], &touch, l(bundle), l(entity));
        let mut call_args = vec![l(ctx), l(entity), l(id)];
        call_args.extend(player.into_iter().map(l));
        let r = b.call_fn(getter, call_args, &[ValTy::I32]);
        let reply = reply_bytes(&mut b, patina_sema::Ty::Bool, &r);
        b.ret(reply.to_vec());
        b.finish()
    }

    /// [`LASTING_ID`], added to the module once.
    pub(crate) fn lasting_id_fn(&self, m: &mut Module) -> Result<(), String> {
        if m.function(LASTING_ID).is_some() {
            return Ok(());
        }
        let mut b = FnBuilder::new(LASTING_ID, vec![ValTy::I64], vec![ValTy::I64]);
        let entity = b.param(0);
        let id = self.lasting_id(m, &mut b, l(entity))?;
        b.ret(vec![l(id)]);
        m.functions.push(b.finish());
        Ok(())
    }

    /// The lasting id of the entity with handle `entity`, which `emit`, `start`
    /// and amounts act on: the host's answer, or the run fails saying it has none.
    pub(crate) fn lasting_id(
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
        let no_id = "the server has no lasting id for this entity";
        let (wp, wl) = (m.data(no_id.as_bytes().to_vec()), no_id.len() as i32);
        let rr = Self::answer_area(m, self.types.size(&ref_ret).max(16));
        let args = vec![entity, rr.clone()];
        self.checked_read(&ref_sig, &args, b)?;
        b.emit(Inst::Call {
            callee: ref_of,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, rr.clone(), 0);
        let some = b.load(MemTy::U8, rr.clone(), rpo);
        let none = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(some));
        let bad = b.bin32(BinOp::Or, l(failed), l(none));
        b.if_(l(bad), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(wp), i32c(wl)],
                &[],
            );
        });
        Ok(b.load(MemTy::I64, rr, rpo + ropo + id_off))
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
        self.no_timer_runs(&mut b);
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
        let results = patina_ir::lower::flat_result(tf.ret, tf.fails);
        let r = b.call_fn(&o.func.qualified, call_args, &results);
        // A function that changes nothing has nothing to write back.
        if touch.writes_any(&o.reach) {
            self.flush_touched(&mut b, &o.reach, &touch, ctx);
        }
        let reply = crate::xcalls::answer_bytes(&mut b, tf.ret, tf.fails, &r);
        b.ret(reply.to_vec());
        Ok(b.finish())
    }
}

impl Glue<'_> {
    /// `patina.offer.<Component>.<fn>(bundle, entity, args, len) -> (reply, len)`
    /// for a glue mod's function, offered for a dependency's component
    /// [X3; crossmod-1 G]: run as a component's offered function is, with no frame
    /// to load or write back (the component is the dependency's, reached through
    /// the host), the entity handed to it as `self`.
    pub fn glue_offer_entry(
        &self,
        m: &mut Module,
        o: &Offered<'_>,
        prelude: &HostPrelude,
    ) -> Result<Function, String> {
        let tf = &prelude.traits[o.trait_id as usize].fns[o.method];
        let mut b = FnBuilder::new(
            entry_name(&o.func.qualified),
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, entity, args) = (b.param(0), b.param(1), b.param(2));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let id = self.lasting_id(m, &mut b, l(entity))?;
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        // No frame table: the glue holds nothing of its own on the entity.
        let mut call_args = vec![i32c(0), l(entity), l(id), l(entity), l(id)];
        for (_, ty) in &tf.params {
            let outs: Vec<patina_ir::Local> = flat(*ty).into_iter().map(|t| b.local(t)).collect();
            let mut k = 0;
            wire::decode(&mut b, *ty, &outs, &mut k, p);
            call_args.extend(outs.into_iter().map(l));
        }
        let results = patina_ir::lower::flat_result(tf.ret, tf.fails);
        let r = b.call_fn(&o.func.qualified, call_args, &results);
        let reply = crate::xcalls::answer_bytes(&mut b, tf.ret, tf.fails, &r);
        b.ret(reply.to_vec());
        Ok(b.finish())
    }
}

/// What an offered function gives back, `r` of type `ret`, as the bytes of its
/// reply ([`wire`]); nothing, for a function that gives nothing.
pub(crate) fn reply_bytes(
    b: &mut FnBuilder,
    ret: patina_sema::Ty,
    r: &[patina_ir::Local],
) -> [Operand; 2] {
    if r.is_empty() {
        return [i32c(8), i32c(0)];
    }
    let mut texts = Vec::new();
    let fixed = wire::sized(b, ret, r, &mut 0, &mut texts);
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
    wire::encode(b, ret, r, &mut 0, q);
    let len = b.bin32(BinOp::Sub, l(q), l(buf));
    [l(buf), l(len)]
}

/// How a type is spelled in a trait's shape: its structure all the way down, so
/// two mods agree on the bytes exactly when they agree on this. A struct is its
/// fields and an enum its cases with their values, each by name and in order:
/// adding a case to an enum a function takes changes the shape.
pub fn spell(ty: Ty, prelude: &patina_sema::HostPrelude) -> String {
    let fields = |fields: &[(String, Ty)]| {
        fields
            .iter()
            .map(|(n, t)| format!("{n}:{}", spell(*t, prelude)))
            .collect::<Vec<_>>()
            .join(",")
    };
    // A type by its name as its own mod declares it: the mod holds a dependency's
    // type whose name another also has as `beltworks.Speed`, and both sides of a call
    // spell it alike [X1].
    let bare = patina_sema::HostPrelude::bare;
    match ty {
        Ty::Struct(s) => format!("struct {}{{{}}}", bare(&s.name), fields(&s.fields)),
        Ty::Payload(p) => format!(
            "enum {}{{{}}}",
            bare(&p.name),
            p.cases
                .iter()
                .map(|(c, values)| format!("{c}({})", fields(values)))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Ty::Enum(e) => match prelude.enums.get(e as usize) {
            Some(sig) => format!("enum {}{{{}}}", bare(&sig.name), sig.cases.join(",")),
            None => "enum ?".into(),
        },
        Ty::Host(h) => prelude.type_name(h.id),
        Ty::Opt(t) => format!("{}?", spell(*t, prelude)),
        Ty::List(t) => format!("[{}]", spell(*t, prelude)),
        Ty::Map(kv) => format!("[{}:{}]", spell(kv.0, prelude), spell(kv.1, prelude)),
        // A thing by its trait's key, as a search names it [lists-seams S2].
        Ty::Thing(t) => format!("thing {}", trait_key(prelude, t)),
        Ty::Trait(t) => format!("trait {}", trait_key(prelude, t)),
        other => other.to_string(),
    }
}
