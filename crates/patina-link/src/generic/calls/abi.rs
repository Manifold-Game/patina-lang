//! The call ABI's code in the mod: what its code calls of other mods and of traits,
//! and the dispatch that serves other mods' calls, each made over three low-level
//! functions ([`super::CALL`], [`super::THINGS`], [`patina_ir::MOD_LOADED`]). The
//! generic link answers those through the host's imports ([`super::glue_fns`]); an
//! interpreter answers them itself, so both run this same code.

use std::collections::BTreeSet;

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{flat, flat_result};
use patina_ir::{
    BinOp, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, ValTy, runtime,
};
use patina_sema::items::Holder;
use patina_sema::{HostPrelude, Ty, UnitSig};

use super::{CALL, CALL_STRUCT, CallTable, Called, Offer, SERVE, Served, THINGS};
use crate::{guards, scan, wire};

const REMOTE: &str = "patina.remote.";
const GUARD: &str = "patina.guard.remote.";
/// The bytes of one of [`THINGS`]'s rows: the handle, then the offering unit.
const OFFER_ROW: i32 = 16;

/// Where a thing's values stand, as lowering lays the mod's things out
/// (`patina_ir::lower::wide_things`): narrow, its handle, lasting id and offer; wide
/// (a mod that keeps one past the tick), its handle, offer and lasting form, then
/// three values a generic host leaves 0. A generic host's handle is its lasting id,
/// so a wide thing's lasting form is its handle, and never a cell.
#[derive(Clone, Copy)]
struct Shape {
    wide: bool,
}

impl Shape {
    /// How many 64-bit values a thing is.
    fn width(self) -> usize {
        if self.wide { 6 } else { 3 }
    }

    /// Where its offer stands.
    fn offer(self) -> usize {
        if self.wide { 1 } else { 2 }
    }

    /// Where its lasting id stands.
    fn id(self) -> usize {
        if self.wide { 2 } else { 1 }
    }

    /// The bytes of a thing in a list.
    fn bytes(self) -> i32 {
        let bytes = if self.wide {
            patina_ir::WIDE_THING_BYTES
        } else {
            patina_ir::THING_BYTES
        };
        bytes as i32
    }

    /// The thing on `handle` that `unit` offers, its values in order.
    fn values(self, handle: Operand, unit: Operand) -> Vec<Operand> {
        let mut v = vec![i64c(0); self.width()];
        v[0] = handle.clone();
        v[self.id()] = handle;
        v[self.offer()] = unit;
        v
    }
}

/// How a call through a trait reaches an offer of the mod's own unit.
#[derive(Clone, Copy, Debug)]
pub enum OwnOffers {
    /// Through `patina.remote.<Unit.fn>(handle, id, params…)`: on a host that keeps
    /// instances, whose remote entry runs the function on the thing's handle, and on
    /// an interpreter whose one entity runs everything.
    Remote,
    /// Straight to the unit's function, on the frames of the run in progress, which
    /// the run keeps in this global: on a host of singletons, whose one copy of the
    /// unit is the run's.
    Direct(GlobalId),
}

/// What the call ABI's code is made from: the mod, its units and its dependencies'.
pub struct CallAbi<'a> {
    /// The mod's id: what its units' and functions' ids name it by.
    pub mod_id: &'a str,
    /// The mod's prelude: its traits, and the names its dependencies' come by.
    pub prelude: &'a HostPrelude,
    /// The mod's own units.
    pub units: &'a [UnitSig],
    /// The dependencies' `pub` units its code calls (`LinkInput::foreign`).
    pub foreign: &'a [UnitSig],
    /// How a call through a trait reaches the mod's own units.
    pub own: OwnOffers,
    /// The host keeps instances: a call through a trait onto the mod's own unit may
    /// land on the run's own handle, whose frames go to the host around it.
    pub by_handle: bool,
    /// The host carries answers to paused calls between runs
    /// (`guest.tasks.signals`): a function that waits is served to other mods, and
    /// called in theirs ([`super::waiting`]).
    pub answers: bool,
    /// A call onto another carrier's unit of the mod's own goes through the host:
    /// on a host that keeps instances and routes calls ([`super::carriers`]).
    pub carriers: bool,
    /// The host lists what offers a trait near a place (`guest.mods.near`): a
    /// query by distance asks it ([`super::THINGS_NEAR`]). Else the checker refuses
    /// one (P0989).
    pub near: bool,
    /// The host carries a struct's value to another mod (`guest.mods.call-struct`):
    /// a call through a trait value whose struct is another mod's goes through it
    /// ([`super::CALL_STRUCT`]), and the mod serves its own structs' functions and
    /// its traits' defaults for a value. Else such a call fails the run.
    pub structs: bool,
}

/// One function the mod serves: its ids, and its unit function.
struct Serving {
    entry: Served,
    qualified: String,
    /// It waits: it answers from a task of its own ([`super::waiting`]).
    waits: bool,
    ret: Ty,
    fails: Option<Ty>,
    params: Vec<Ty>,
    /// A trait's default, served by the trait's mod for an offerer that leaves it
    /// out ([`patina_sema::defaults`]): a `default` line of the table, its unit the
    /// trait's [`super::find_id`] (or, for a value, its
    /// [`super::value_default_id`]) and its first parameter the receiver.
    default: bool,
    /// A struct's function, served by the struct's mod: the struct's type, whose
    /// fields, their length first, come before the call's arguments.
    fields: Option<Ty>,
    /// A glue mod's function, offered for a dependency's unit: its `self` is that
    /// unit on the handle the call is about, passed before the call's arguments.
    glue: bool,
}

impl CallAbi<'_> {
    /// The functions `m`'s code calls of other mods and of traits, and [`SERVE`],
    /// made, for things as wide as `wide_things` says. Refused: a call of a
    /// dependency's function that isn't a unit's on the carrier (a free `extend`
    /// function).
    pub fn functions(&self, m: &mut Module, wide_things: bool) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        for (t, method) in struct_calls(m) {
            out.push(self.data_call_struct(m, t, method)?);
        }
        out.extend(self.calls_and_serve(m, wide_things)?);
        Ok(out)
    }

    /// [`Self::functions`] but for the calls through trait values.
    fn calls_and_serve(&self, m: &Module, wide_things: bool) -> Result<Vec<Function>, String> {
        let shape = Shape { wide: wide_things };
        let mut out = Vec::new();
        for q in foreign_called(m, REMOTE) {
            out.push(self.foreign_entry(&q)?);
        }
        for q in foreign_called(m, super::waiting::REMOTE_WAIT) {
            out.push(self.remote_wait_entry(&q)?);
        }
        for q in foreign_called(m, super::waiting::REMOTE_ANSWER) {
            out.push(self.remote_answer_entry(&q)?);
        }
        for q in foreign_called(m, GUARD) {
            // The callee can't call back into this mod ([`super::Router::enter`]):
            // the caller's frames stay where they are.
            out.push(guards::remote_guard_never_fn(&format!("{GUARD}{q}")));
        }
        for (t, tr) in self.prelude.traits.iter().enumerate() {
            let t = t as u16;
            for tf in &tr.fns {
                let name = format!("{}.{}", tr.name, tf.name);
                let each = scan::module_calls(m, &patina_ir::trait_each_entry(&name));
                if each || scan::module_calls(m, &patina_ir::trait_entry(&name)) {
                    out.push(self.trait_entry(m, t, &tf.name, shape)?);
                }
                if each {
                    out.push(self.each_entry(t, &tf.name));
                }
                if scan::module_calls(m, &patina_ir::trait_guard(&name)) {
                    out.push(self.trait_guard(t, &name, shape));
                }
            }
            if scan::module_calls(m, &patina_ir::query_trait_entry(&tr.name)) {
                out.push(self.query_entry(t, shape));
            }
            if scan::module_calls(m, &patina_ir::thing_on_entry(t)) {
                out.push(self.thing_on_entry(t, shape));
            }
        }
        let own = self.own_calls(m)?;
        out.extend(self.carrier_fns(m, &own)?);
        out.push(self.serve(m, &own)?);
        Ok(out)
    }

    /// The mod's [`CallTable`]: what it serves, what of other mods `m`'s code calls,
    /// and the traits its units offer.
    pub fn table(&self, m: &Module) -> CallTable {
        let (defaults, serves): (Vec<Serving>, Vec<Serving>) =
            self.serving(m).into_iter().partition(|s| s.default);
        let mut t = CallTable {
            serves: serves.into_iter().map(|s| s.entry).collect(),
            defaults: defaults.into_iter().map(|s| s.entry).collect(),
            // A call the module can't make is refused by [`CallAbi::functions`].
            owns: self.own_lines(&self.own_calls(m).unwrap_or_default()),
            ..CallTable::default()
        };
        let waited = foreign_called(m, super::waiting::REMOTE_WAIT);
        for (q, waits) in (foreign_called(m, REMOTE).into_iter().map(|q| (q, false)))
            .chain(waited.into_iter().map(|q| (q, true)))
        {
            if let Some((c, f)) = self.foreign_fn(&q) {
                let params: Vec<Ty> = f.params.iter().map(|p| p.ty).collect();
                t.calls.push(Called {
                    module: c.foreign.clone().unwrap_or_default(),
                    unit: super::fnv(unit_of(&q)),
                    function: super::fnv(&q),
                    signature: self.sig(fn_name(&q), &params, f.ret, f.fails, waits),
                    name: q.clone(),
                });
            }
        }
        for u in self.units {
            for tr in self.offered(u) {
                let find = super::find_id(self.prelude, tr);
                match u.holder {
                    // A struct is no thing: its value reaches another mod's code, and
                    // a call through it comes back here ([`super::Router::route_struct`]).
                    Holder::Struct(_) if self.structs && self.crosses(tr) => {
                        let key = super::struct_key(self.prelude, &u.name);
                        t.structs.push(Offer {
                            unit: super::struct_offer_id(&key),
                            find,
                            trait_key: key,
                        });
                    }
                    Holder::Struct(_) => {}
                    _ => t.offers.push(Offer {
                        unit: self.offer_of(u),
                        find,
                        trait_key: super::trait_key(self.prelude, tr),
                    }),
                }
            }
        }
        t
    }

    /// The traits unit `u` offers: a struct's, as its declaration says them; a
    /// thing's, as its unit does. A thing is found by any trait it offers, `pub` or
    /// not, so the mod's own finds list it too; a struct crosses to another mod only
    /// for a trait other mods name ([`Self::crosses`]).
    fn offered(&self, u: &UnitSig) -> Vec<u16> {
        match u.holder {
            Holder::Struct(ty) => (self.prelude.structs.iter())
                .find(|s| s.ty == ty && !self.prelude.is_foreign(&s.name))
                .map(|s| s.traits.clone())
                .unwrap_or_default(),
            _ => u.offers.iter().map(|(t, _)| *t).collect(),
        }
    }

    /// Whether trait `t` is one other mods name: `pub`, or a dependency's.
    fn crosses(&self, t: u16) -> bool {
        let name = &self.prelude.traits[t as usize].name;
        self.prelude.is_foreign(name) || self.prelude.publics.contains(name)
    }

    /// The hash a call of a function of these types is kept by; one that `waits`
    /// is marked ([`super::call_signature`]).
    pub(super) fn sig(
        &self,
        name: &str,
        params: &[Ty],
        ret: Ty,
        fails: Option<Ty>,
        waits: bool,
    ) -> u64 {
        super::call_signature(
            &super::signature(self.prelude, name, params, ret, fails),
            waits,
        )
    }

    /// The dependency's unit and function `q` (`belts::Belt.fast`) names.
    pub(super) fn foreign_fn(&self, q: &str) -> Option<(&UnitSig, &patina_sema::FnSig)> {
        self.foreign
            .iter()
            .find_map(|c| c.fns.iter().find(|f| f.qualified == q).map(|f| (c, f)))
    }

    /// `patina.remote.<mod>::<Unit>.<fn>(handle, id, params…) -> results`: a
    /// dependency's function, through the host: its arguments encoded, [`CALL`], and
    /// its answer decoded.
    fn foreign_entry(&self, q: &str) -> Result<Function, String> {
        let (c, f) = self
            .foreign_fn(q)
            .ok_or_else(|| format!("the mod's code calls `{q}`, which no dependency has"))?;
        if !c.is_attached() {
            return Err(format!(
                "the mod's code calls `{q}`, a dependency's `extend` function, and a generic \
                 host calls another mod's functions on its units alone"
            ));
        }
        let tys: Vec<Ty> = f.params.iter().map(|p| p.ty).collect();
        let mut params = vec![ValTy::I64, ValTy::I64];
        for t in &tys {
            params.extend(flat(*t));
        }
        let results = flat_result(f.ret, f.fails);
        let mut b = FnBuilder::new(patina_ir::remote_entry(q), params.clone(), results.clone());
        let args: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        let handle = l(b.param(0));
        let ids = (super::fnv(unit_of(q)), super::fnv(q));
        let outs = call_through(&mut b, ids, handle, &tys, &args, f.ret, f.fails, &results);
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// The offer of unit `u` ([`super::offer_id`]): of the mod's own unit, or, for a
    /// glue mod's `extend dep.Unit: Trait`, of the dependency's unit it names, so a
    /// thing found through the glue is the same value as one its own mod makes.
    fn offer_of(&self, u: &UnitSig) -> u64 {
        // The whole mod's index: the dependencies' units come after the mod's own.
        let dep = match u.holder {
            Holder::Extend(Ty::Remote(ci)) if patina_sema::items::is_glue(u) => usize::from(ci)
                .checked_sub(self.units.len())
                .and_then(|i| self.foreign.get(i)),
            _ => None,
        };
        match dep {
            Some(d) => {
                let module = d.foreign.as_deref().unwrap_or(self.mod_id);
                super::offer_id(self.prelude, module, &d.name)
            }
            None => super::offer_id(self.prelude, self.mod_id, &u.name),
        }
    }

    /// The mod's own units that offer trait `t`'s function `method`: each unit's
    /// offer ([`super::offer_id`]) and its function's qualified name. `glue` asks for
    /// the glue's instead ([`patina_sema::items::is_glue`]): what the mod offers for a
    /// dependency's unit, whose functions hold nothing on the carrier and take that
    /// unit as their `self`.
    pub(super) fn own_offers(&self, t: u16, method: &str, glue: bool) -> Vec<(u64, String)> {
        self.units
            .iter()
            .filter(|u| patina_sema::items::is_glue(u) == glue)
            .filter(|u| u.offers.iter().any(|(x, _)| *x == t))
            .filter_map(|u| {
                let (_, f) = u.func(method)?;
                // A forward is the trait's mod's default, through the host.
                (!forwards(f)).then(|| (self.offer_of(u), f.qualified.clone()))
            })
            .collect()
    }

    /// The mod's own default of trait `t`'s function `method`, when the mod declares
    /// the trait and serves its defaults: its defaults holder's function.
    fn own_default(&self, t: u16, method: &str) -> Option<&patina_sema::FnSig> {
        let holder = self
            .units
            .iter()
            .find(|u| patina_sema::defaults::holder_trait(u) == Some(t))?;
        holder
            .fns
            .iter()
            .find(|f| f.default_of.as_ref().is_some_and(|d| d.function == method))
    }

    /// `patina.trait.<Trait.fn>(handle, id, offer, params…) -> results`: the function
    /// trait `t` promises, on a thing. An offer of the mod's own unit is called as
    /// [`OwnOffers`] says; another mod's through the host, by the offer and
    /// [`super::method_id`].
    fn trait_entry(
        &self,
        m: &Module,
        t: u16,
        method: &str,
        shape: Shape,
    ) -> Result<Function, String> {
        let tr = &self.prelude.traits[t as usize];
        let tf = tr
            .fns
            .iter()
            .find(|f| f.name == method)
            .expect("the trait's");
        let tys: Vec<Ty> = tf.params.iter().map(|(_, t)| *t).collect();
        let mut params = vec![ValTy::I64; shape.width()];
        for t in &tys {
            params.extend(flat(*t));
        }
        let results = flat_result(tf.ret, tf.fails);
        let name = format!("{}.{}", tr.name, tf.name);
        let mut b = FnBuilder::new(
            patina_ir::trait_entry(&name),
            params.clone(),
            results.clone(),
        );
        let (handle, id, offer) = (b.param(0), b.param(shape.id()), b.param(shape.offer()));
        let args: Vec<Local> = (shape.width()..params.len()).map(|i| b.param(i)).collect();
        let own = (self.own_offers(t, method, false).into_iter()).map(|o| (o, false));
        let glue = (self.own_offers(t, method, true).into_iter()).map(|o| (o, true));
        for ((unit, q), glue) in own.chain(glue) {
            let f = m
                .function(&q)
                .ok_or_else(|| format!("`{q}` has no body in the module"))?;
            if f.results != results {
                return Err(format!(
                    "`{q}` gives back other values than `{name}` promises"
                ));
            }
            let is = b.bin64(BinOp::Eq, l(offer), i64c(unit as i64));
            let (callee, mut call_args) = match self.own {
                // A glue's function has no frame on the thing's handle to go to: it
                // is called straight, the dependency's unit its `self`.
                OwnOffers::Remote if glue => {
                    (q.clone(), vec![i32c(0), l(handle), l(id), l(handle), l(id)])
                }
                OwnOffers::Direct(ctx) if glue => (
                    q.clone(),
                    vec![Operand::Global(ctx), l(handle), l(id), l(handle), l(id)],
                ),
                OwnOffers::Remote => (format!("{REMOTE}{q}"), vec![l(handle), l(id)]),
                OwnOffers::Direct(ctx) => (q.clone(), vec![Operand::Global(ctx), l(handle), l(id)]),
            };
            call_args.extend(args.iter().map(|a| l(*a)));
            let results = results.clone();
            b.if_(l(is), |b| {
                let r = b.call_fn(&callee, call_args, &results);
                b.ret(r.into_iter().map(l).collect());
            });
        }
        let key = super::trait_key(self.prelude, t);
        let default = self.own_default(t, method).map(|f| f.qualified.clone());
        let method = super::method_id(&key, method);
        // The trait's own default, when the host says the offerer leaves it out and
        // the default is this mod's, which is running ([`super::NOT_SERVED`]): called
        // here, the thing as its receiver.
        let fallback = default.map(|q| {
            let ctx = match self.own {
                OwnOffers::Direct(ctx) => Operand::Global(ctx),
                OwnOffers::Remote => i32c(0),
            };
            let mut call_args = vec![ctx, l(handle), l(id)];
            call_args.extend((0..shape.width()).map(|i| l(b.param(i))));
            call_args.extend(args.iter().map(|a| l(*a)));
            (q, call_args)
        });
        let outs = call_through_offer(
            &mut b,
            method,
            offer,
            l(handle),
            (&tys, &args),
            tf,
            &results,
            fallback,
        );
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// The mod's own default of trait `t`'s function `method` for a struct's value,
    /// when the mod declares the trait and serves its defaults for values: its values
    /// holder's function.
    fn own_value_default(&self, t: u16, method: &str) -> Option<&patina_sema::FnSig> {
        let holder = (self.units.iter())
            .find(|u| patina_sema::defaults::value_holder_trait(u) == Some(t))?;
        (holder.fns.iter()).find(|f| f.default_of.as_ref().is_some_and(|d| d.function == method))
    }

    /// [`patina_ir::DATA_CALL_STRUCT`] for function `method` (by its place) of trait
    /// `t`: `(name, len, bytes, n, args…) -> results`, a call through a trait value
    /// whose struct isn't the mod's own. The value keyed by its struct's mod
    /// ([`patina_ir::TRAIT_KEY`]: a dependency's struct the mod holds by its name),
    /// then, through the host's `call-struct` ([`CALL_STRUCT`]), the struct's fields
    /// (their length first) and the call's arguments to the struct's mod; its answer
    /// read as any call between mods' is. When the host answers that the struct
    /// leaves the function to its trait's default and the default is this mod's
    /// ([`super::NOT_SERVED`]), the mod runs it itself, the value its receiver. A
    /// name no mod keys (a struct of the mod's own it doesn't know), and any such call
    /// on a host that carries no struct's value to another mod, fails the run.
    fn data_call_struct(&self, m: &mut Module, t: u16, method: usize) -> Result<Function, String> {
        let tr = &self.prelude.traits[t as usize];
        let tf = tr
            .fns
            .get(method)
            .ok_or_else(|| format!("trait `{}` has no function {method}", tr.name))?;
        let tys: Vec<Ty> = tf.params.iter().map(|(_, t)| *t).collect();
        let mut params = vec![ValTy::I32; 4];
        for t in &tys {
            params.extend(flat(*t));
        }
        let results = flat_result(tf.ret, tf.fails);
        let mut b = FnBuilder::new(
            format!("{}{t}.{method}", patina_ir::DATA_CALL_STRUCT),
            params.clone(),
            results.clone(),
        );
        let args: Vec<Local> = (4..params.len()).map(|i| b.param(i)).collect();
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        let fail = |b: &mut FnBuilder, m: &mut Module, why: String| {
            let len = why.len() as i32;
            let d = m.data(why.into_bytes());
            b.call_fn(
                crate::entries::FAIL_HERE,
                vec![Operand::Data(d), i32c(len)],
                &[],
            );
            b.ret(outs.iter().map(|o| l(*o)).collect());
        };
        if !self.structs {
            let why = format!(
                "this `{}` is another mod's struct, and this host carries no struct's value to another mod",
                tr.name
            );
            fail(&mut b, m, why);
            return Ok(b.finish());
        }
        let v = b.call_fn(
            &format!("{}{t}", patina_ir::TRAIT_KEY),
            (0..4).map(|i| l(b.param(i))).collect(),
            &[ValTy::I32; 4],
        );
        let (name, nlen, value) = (v[0], v[1], v[2]);
        let keyed = crate::codec::keyed(&mut b, name, nlen);
        let bare = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(keyed));
        let why = format!("this `{}` is a struct the mod doesn't know", tr.name);
        let len = why.len() as i32;
        let d = m.data(why.into_bytes());
        b.if_(l(bare), |b| {
            b.call_fn(
                crate::entries::FAIL_HERE,
                vec![Operand::Data(d), i32c(len)],
                &[],
            );
            b.ret(outs.iter().map(|o| l(*o)).collect());
        });
        // The struct's fields, their length first, then the call's arguments.
        let p = b.set(ValTy::I32, Expr::Op(l(value)));
        let fields = crate::codec::read_varint32(&mut b, p);
        let head = b.bin32(BinOp::Sub, l(p), l(value));
        let held = b.bin32(BinOp::Add, l(head), l(fields));
        let (abuf, alen) = encode(&mut b, &tys, &args);
        let size = b.bin32(BinOp::Add, l(held), l(alen));
        let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        b.emit(Inst::Copy {
            dst: l(buf),
            src: l(value),
            len: l(held),
        });
        let at = b.bin32(BinOp::Add, l(buf), l(held));
        b.emit(Inst::Copy {
            dst: l(at),
            src: l(abuf),
            len: l(alen),
        });
        let key = super::trait_key(self.prelude, t);
        let id = super::method_id(&key, &tf.name);
        let r = b.call_fn(
            CALL_STRUCT,
            vec![l(name), l(nlen), i64c(id as i64), l(buf), l(size)],
            &[ValTy::I32; 3],
        );
        let default = self
            .own_value_default(t, &tf.name)
            .map(|f| f.qualified.clone());
        let Some(q) = default else {
            decode_answer(&mut b, tf.ret, tf.fails, r[0], r[1], &outs);
            b.ret(outs.iter().map(|o| l(*o)).collect());
            return Ok(b.finish());
        };
        // [`super::NOT_SERVED`]: the default is this mod's own, which is running.
        let failed = b.bin32(BinOp::Eq, l(r[0]), i32c(0));
        let empty = b.bin32(BinOp::Eq, l(r[2]), i32c(0));
        let mine = b.bin32(BinOp::And, l(failed), l(empty));
        let ctx = match self.own {
            OwnOffers::Direct(ctx) => Operand::Global(ctx),
            OwnOffers::Remote => i32c(0),
        };
        let mut call_args = vec![ctx, i64c(0), i64c(0)];
        call_args.extend(v.iter().map(|x| l(*x)));
        call_args.extend(args.iter().map(|a| l(*a)));
        b.if_else(
            l(mine),
            |b| {
                let got = b.call_fn(&q, call_args, &results);
                for (o, g) in outs.iter().zip(got) {
                    b.assign(*o, Expr::Op(l(g)));
                }
            },
            |b| decode_answer(b, tf.ret, tf.fails, r[0], r[1], &outs),
        );
        b.ret(outs.iter().map(|o| l(*o)).collect());
        Ok(b.finish())
    }

    /// `patina.guard.trait.<Trait.fn>(own, handle, offer) -> bool`: whether the
    /// run's frames go to the host around the call. Another mod's code can't come back
    /// to this mod's; the mod's own function, on a host that keeps instances, runs on
    /// the host's copy of the thing's handle, unless that call goes through the host
    /// ([`CallAbi::carriers`]), which never comes back to a run in progress. Lowering
    /// passes a wide thing's lasting form where a narrow one's offer stands, so with
    /// wide things every call that may reach an own unit sends the frames.
    fn trait_guard(&self, t: u16, name: &str, shape: Shape) -> Function {
        let own: Vec<u64> = self
            .units
            .iter()
            // A glue's function touches no frame of the mod's.
            .filter(|u| !patina_sema::items::is_glue(u))
            .filter(|u| u.offers.iter().any(|(x, _)| *x == t))
            .map(|u| self.offer_of(u))
            .collect();
        let mut b = FnBuilder::new(
            patina_ir::trait_guard(name),
            vec![ValTy::I64; 3],
            vec![ValTy::I32],
        );
        let offer = b.param(2);
        let sends = self.by_handle && !self.carriers;
        if sends && shape.wide && !own.is_empty() {
            b.ret(vec![i32c(1)]);
        }
        for id in own.into_iter().filter(|_| sends) {
            let is = b.bin64(BinOp::Eq, l(offer), i64c(id as i64));
            b.if_(l(is), |b| b.ret(vec![i32c(1)]));
        }
        b.ret(vec![i32c(0)]);
        b.finish()
    }

    /// `patina.each.<Trait.fn>(rows, n, params…)`: the trait's function on each thing
    /// of a list, in order, through its entry.
    fn each_entry(&self, t: u16, method: &str) -> Function {
        let tr = &self.prelude.traits[t as usize];
        let tf = tr
            .fns
            .iter()
            .find(|f| f.name == method)
            .expect("the trait's");
        let name = format!("{}.{}", tr.name, tf.name);
        let mut params = vec![ValTy::I32, ValTy::I32];
        for (_, t) in &tf.params {
            params.extend(flat(*t));
        }
        let results = flat_result(tf.ret, tf.fails);
        let mut b = FnBuilder::new(patina_ir::trait_each_entry(&name), params.clone(), vec![]);
        let (rows, n) = (b.param(0), b.param(1));
        let args: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        each(&mut b, n, |b, i| {
            let at = b.bin32(BinOp::Mul, l(i), i32c(patina_ir::THING_BYTES as i32));
            let at = b.bin32(BinOp::Add, l(rows), l(at));
            let mut call_args: Vec<Operand> = (0..3u32)
                .map(|k| l(b.load(MemTy::I64, l(at), 8 * k)))
                .collect();
            call_args.extend(args.iter().map(|a| l(*a)));
            b.call_fn(&patina_ir::trait_entry(&name), call_args, &results);
        });
        b.ret(vec![]);
        b.finish()
    }

    /// `patina.query.trait.<Trait>(region, within, x, y, z) -> (rows, n)`: everything
    /// that offers the trait, as the host lists it ([`THINGS`]), a thing a row: its
    /// handle, the handle again as its lasting id (a generic host's handle is both),
    /// and its offer. The checker refuses a region on a generic host.
    fn query_entry(&self, t: u16, shape: Shape) -> Function {
        let name = &self.prelude.traits[t as usize].name;
        let params = vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64];
        let mut b = FnBuilder::new(
            patina_ir::query_trait_entry(name),
            params,
            vec![ValTy::I32; 2],
        );
        let find = super::find_id(self.prelude, t);
        let r = b.call_fn(
            THINGS,
            vec![i64c(find as i64), i32c(0), i64c(0)],
            &[ValTy::I32; 2],
        );
        let (offers, n) = (r[0], r[1]);
        if self.near {
            // Near a place: the host's list of those within the distance instead.
            let region = b.param(0);
            b.if_(l(region), |b| {
                let mut args = vec![i64c(find as i64)];
                args.extend([2, 3, 4, 1].map(|i| l(b.param(i))));
                let r = b.call_fn(super::THINGS_NEAR, args, &[ValTy::I32; 2]);
                b.assign(offers, Expr::Op(l(r[0])));
                b.assign(n, Expr::Op(l(r[1])));
            });
        }
        let row = shape.bytes();
        let size = b.bin32(BinOp::Mul, l(n), i32c(row));
        let size = b.bin32(BinOp::Add, l(size), i32c(8));
        let rows = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        each(&mut b, n, |b, i| {
            let from = b.bin32(BinOp::Mul, l(i), i32c(OFFER_ROW));
            let from = b.bin32(BinOp::Add, l(offers), l(from));
            let handle = b.load(MemTy::I64, l(from), 0);
            let unit = b.load(MemTy::I64, l(from), 8);
            let to = b.bin32(BinOp::Mul, l(i), i32c(row));
            let to = b.bin32(BinOp::Add, l(rows), l(to));
            for (k, v) in shape.values(l(handle), l(unit)).into_iter().enumerate() {
                b.store(MemTy::I64, l(to), 8 * k as u32, v);
            }
        });
        b.ret(vec![l(rows), l(n)]);
        b.finish()
    }

    /// `patina.thing_on.<t>(handle) -> (found, thing…)`: the first thing on the
    /// handle that offers trait `t`, as the host lists them ([`THINGS`]).
    fn thing_on_entry(&self, t: u16, shape: Shape) -> Function {
        let mut results = vec![ValTy::I32];
        results.extend(vec![ValTy::I64; shape.width()]);
        let mut b = FnBuilder::new(patina_ir::thing_on_entry(t), vec![ValTy::I64], results);
        let on = b.param(0);
        let find = super::find_id(self.prelude, t);
        let r = b.call_fn(
            THINGS,
            vec![i64c(find as i64), i32c(1), l(on)],
            &[ValTy::I32; 2],
        );
        let found = b.bin32(BinOp::GtS, l(r[1]), i32c(0));
        b.if_(l(found), |b| {
            let handle = b.load(MemTy::I64, l(r[0]), 0);
            let unit = b.load(MemTy::I64, l(r[0]), 8);
            let mut found = vec![i32c(1)];
            found.extend(shape.values(l(handle), l(unit)));
            b.ret(found);
        });
        let mut none = vec![i32c(0)];
        none.extend(vec![i64c(0); shape.width()]);
        b.ret(none);
        b.finish()
    }

    /// What the mod serves to other mods: each function another mod may call by name
    /// ([`super::served`]), and each function of a trait its units offer.
    fn serving(&self, m: &Module) -> Vec<Serving> {
        let mut out = Vec::new();
        for u in self.units {
            let unit = super::unit_id(self.mod_id, &u.name);
            let served = u
                .fns
                .iter()
                .filter(|f| super::served(self.prelude, u, f, self.answers));
            for f in served {
                let body = match f.waits {
                    true => patina_sema::waiting::begin_name(&f.qualified),
                    false => f.qualified.clone(),
                };
                if m.function(&body).is_none() {
                    continue;
                }
                let params: Vec<Ty> = f.params.iter().map(|p| p.ty).collect();
                out.push(Serving {
                    entry: Served {
                        unit,
                        function: super::function_id(self.mod_id, &f.qualified),
                        signature: self.sig(&f.name, &params, f.ret, f.fails, f.waits),
                        name: format!("{}::{}", self.mod_id, f.qualified),
                    },
                    qualified: f.qualified.clone(),
                    waits: f.waits,
                    ret: f.ret,
                    fails: f.fails,
                    params,
                    default: false,
                    fields: None,
                    glue: false,
                });
            }
            let fields = match u.holder {
                Holder::Struct(_) if !self.structs => continue,
                Holder::Struct(ty) => Some(ty),
                _ => None,
            };
            for t in self.offered(u) {
                let key = super::trait_key(self.prelude, t);
                let unit = match fields {
                    Some(_) => super::struct_offer_id(&super::struct_key(self.prelude, &u.name)),
                    None => self.offer_of(u),
                };
                for tf in &self.prelude.traits[t as usize].fns {
                    let Some((_, f)) = u.func(&tf.name) else {
                        continue;
                    };
                    if f.waits || forwards(f) || m.function(&f.qualified).is_none() {
                        continue;
                    }
                    let params: Vec<Ty> = tf.params.iter().map(|(_, t)| *t).collect();
                    out.push(Serving {
                        entry: Served {
                            unit,
                            function: super::method_id(&key, &tf.name),
                            signature: self.sig(&tf.name, &params, tf.ret, tf.fails, false),
                            name: format!("{}::{} offers {key}::{}", self.mod_id, u.name, tf.name),
                        },
                        qualified: f.qualified.clone(),
                        waits: false,
                        ret: tf.ret,
                        fails: tf.fails,
                        params,
                        default: false,
                        fields,
                        glue: patina_sema::items::is_glue(u),
                    });
                }
            }
            out.extend(self.defaults_served(m, u));
        }
        out
    }

    /// The defaults unit `u` holds, when it is a defaults holder: each served as its
    /// trait's default of the function, to the host, which calls it for an offerer
    /// that leaves the function out, the offering thing first ([`patina_sema::defaults`]).
    fn defaults_served(&self, m: &Module, u: &UnitSig) -> Vec<Serving> {
        // A thing's defaults by the trait's find; a value's, where the host carries
        // one, by its value default id, the trait's value its receiver.
        let (t, me) = match (
            patina_sema::defaults::holder_trait(u),
            patina_sema::defaults::value_holder_trait(u),
        ) {
            (Some(t), _) => (t, Ty::Thing(t)),
            (None, Some(t)) if self.structs => (t, Ty::Trait(t)),
            _ => return Vec::new(),
        };
        let find = super::find_id(self.prelude, t);
        let (unit, of) = match me {
            Ty::Thing(_) => (find, "default"),
            _ => (super::value_default_id(find), "value default"),
        };
        let key = super::trait_key(self.prelude, t);
        let tr = &self.prelude.traits[t as usize];
        let mut out = Vec::new();
        for f in &u.fns {
            let Some(d) = &f.default_of else { continue };
            let Some(tf) = tr.fns.iter().find(|x| x.name == d.function) else {
                continue;
            };
            if m.function(&f.qualified).is_none() {
                continue;
            }
            let mut params = vec![me];
            params.extend(tf.params.iter().map(|(_, t)| *t));
            out.push(Serving {
                entry: Served {
                    unit,
                    function: super::method_id(&key, &tf.name),
                    signature: self.sig(&tf.name, &params, tf.ret, tf.fails, false),
                    name: format!("{}::{key} {of} {}", self.mod_id, tf.name),
                },
                qualified: f.qualified.clone(),
                waits: false,
                ret: tf.ret,
                fails: tf.fails,
                params,
                default: true,
                fields: None,
                glue: false,
            });
        }
        out
    }

    /// [`SERVE`]: the function another mod called, or the mod's own code onto this
    /// carrier (`own`, [`super::carriers`]), by its unit's and its own id, its
    /// arguments decoded from the call's bytes, called on the run's frames `ctx`, and
    /// its answer encoded.
    fn serve(&self, m: &Module, own: &[super::carriers::OwnCall]) -> Result<Function, String> {
        let params = vec![
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
            ValTy::I64,
            ValTy::I32,
            ValTy::I32,
        ];
        let mut b = FnBuilder::new(SERVE, params, vec![ValTy::I32; 3]);
        let (ctx, unit, function, handle, args) =
            (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));
        let lines = self.own_lines(own);
        let owned = own.iter().zip(lines).map(|(c, entry)| Serving {
            entry,
            qualified: c.waits.clone().unwrap_or_else(|| c.called.clone()),
            waits: c.waits.is_some(),
            ret: c.ret,
            fails: c.fails,
            params: c.params.clone(),
            default: false,
            fields: None,
            glue: false,
        });
        for s in self.serving(m).into_iter().chain(owned) {
            let results = m
                .function(&s.qualified)
                .map(|f| f.results.clone())
                .unwrap_or_default();
            if !s.waits && results != flat_result(s.ret, s.fails) {
                return Err(format!(
                    "`{}` gives back other values than it says",
                    s.qualified
                ));
            }
            let u = b.bin64(BinOp::Eq, l(unit), i64c(s.entry.unit as i64));
            let f = b.bin64(BinOp::Eq, l(function), i64c(s.entry.function as i64));
            let both = b.bin32(BinOp::And, l(u), l(f));
            b.if_(l(both), |b| {
                let p = b.set(ValTy::I32, Expr::Op(l(args)));
                let mut call_args = vec![l(ctx), l(handle), l(handle)];
                // A struct's function: the struct, its fields after their length, is
                // its `self`, decoded as a trait value of it is.
                if let Some(ty) = s.fields {
                    call_args.extend(struct_fields(b, ty, p).into_iter().map(l));
                }
                if s.glue {
                    call_args.extend([l(handle), l(handle)]);
                }
                for ty in &s.params {
                    let outs: Vec<Local> = flat(*ty).into_iter().map(|t| b.local(t)).collect();
                    wire::decode(b, *ty, &outs, &mut 0, p);
                    call_args.extend(outs.into_iter().map(l));
                }
                let (ok, bytes, len) = match s.waits {
                    true => self.serve_waiting(b, s.entry.unit, &s.qualified, handle, call_args),
                    false => {
                        let r = b.call_fn(&s.qualified, call_args, &results);
                        answer(b, s.ret, s.fails, &r)
                    }
                };
                b.ret(vec![l(ok), l(bytes), l(len)]);
            });
        }
        b.emit(Inst::Trap);
        b.ret(vec![i32c(0), i32c(0), i32c(0)]);
        Ok(b.finish())
    }
}

/// The struct of type `ty` whose fields are at `p`, their length first, as its flat
/// values, decoded as a trait value of it is ([`patina_ir::DATA_DECODE`]); `p` moved
/// past them.
fn struct_fields(b: &mut FnBuilder, ty: Ty, p: Local) -> Vec<Local> {
    let Ty::Struct(st) = ty else {
        return Vec::new();
    };
    let n = crate::codec::read_varint32(b, p);
    let tys = flat(ty);
    let cells = b.call_fn(
        runtime::ALLOC,
        vec![i32c(8 * tys.len().max(1) as i32), i32c(8)],
        &[ValTy::I32],
    )[0];
    b.call_fn(
        &format!("{}{}", patina_ir::DATA_DECODE, st.name),
        vec![l(p), l(n), l(cells)],
        &[],
    );
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
    (tys.into_iter().enumerate())
        .map(|(k, vt)| {
            let mt = match vt {
                ValTy::I32 => MemTy::I32,
                ValTy::I64 => MemTy::I64,
                _ => MemTy::F64,
            };
            b.load(mt, l(cells), 8 * k as u32)
        })
        .collect()
}

/// Whether `f` is a forward: an offerer's function the trait's mod's default answers
/// for, through the host ([`patina_sema::defaults::forward`]). The mod serves none,
/// and its own calls of one go through the host.
fn forwards(f: &patina_sema::FnSig) -> bool {
    f.default_of.as_ref().is_some_and(|d| d.in_its_mod)
}

/// Every `(trait, function)` `m`'s code calls through a trait value whose struct
/// isn't the mod's own ([`patina_ir::DATA_CALL_STRUCT`]).
fn struct_calls(m: &Module) -> Vec<(u16, usize)> {
    scan::called_with_prefix(m, patina_ir::DATA_CALL_STRUCT)
        .into_iter()
        .filter_map(|tm| {
            let (t, k) = tm.split_once('.')?;
            Some((t.parse().ok()?, k.parse().ok()?))
        })
        .collect()
}

/// Every `q` of a name `m`'s code calls, `<prefix><q>`, that is another mod's
/// (`belts::Belt.fast`).
fn foreign_called(m: &Module, prefix: &str) -> BTreeSet<String> {
    scan::called_with_prefix(m, prefix)
        .into_iter()
        .filter(|q| q.contains("::"))
        .collect()
}

/// `belts::Belt` of `belts::Belt.fast`.
pub(super) fn unit_of(q: &str) -> &str {
    q.rsplit_once('.').map_or(q, |(u, _)| u)
}

/// `fast` of `belts::Belt.fast`.
fn fn_name(q: &str) -> &str {
    q.rsplit_once('.').map_or(q, |(_, f)| f)
}

/// The values `args` (of `tys`, flat) as bytes: where they are, and how many.
pub(super) fn encode(b: &mut FnBuilder, tys: &[Ty], args: &[Local]) -> (Local, Local) {
    let mut texts = Vec::new();
    let mut fixed = 0;
    let mut k = 0;
    for ty in tys {
        fixed += wire::sized(b, *ty, args, &mut k, &mut texts);
    }
    let size = b.set(ValTy::I32, Expr::Op(i32c(fixed.max(1))));
    for text in texts {
        b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(text)));
    }
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let q = b.set(ValTy::I32, Expr::Op(l(buf)));
    let mut k = 0;
    for ty in tys {
        wire::encode(b, *ty, args, &mut k, q);
    }
    let len = b.bin32(BinOp::Sub, l(q), l(buf));
    (buf, len)
}

/// A call through the host ([`CALL`]) of function `ids.1` of unit `ids.0`, about
/// `handle`, with `args`; its answer decoded into the call's flat result.
#[allow(clippy::too_many_arguments)]
pub(super) fn call_through(
    b: &mut FnBuilder,
    ids: (u64, u64),
    handle: Operand,
    tys: &[Ty],
    args: &[Local],
    ret: Ty,
    fails: Option<Ty>,
    results: &[ValTy],
) -> Vec<Local> {
    let (buf, len) = encode(b, tys, args);
    let r = b.call_fn(
        CALL,
        vec![
            i64c(ids.0 as i64),
            i64c(ids.1 as i64),
            handle,
            l(buf),
            l(len),
        ],
        &[ValTy::I32; 3],
    );
    let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
    decode_answer(b, ret, fails, r[0], r[1], &outs);
    outs
}

/// [`call_through`] a trait's function on another mod's offer: the unit is the
/// thing's offer, a value the call is given. With `fallback`, the mod's own default
/// of the function and its arguments: called when the host answers that the offerer
/// leaves the function out and the default is the caller's ([`super::NOT_SERVED`]).
#[allow(clippy::too_many_arguments)]
fn call_through_offer(
    b: &mut FnBuilder,
    method: u64,
    offer: Local,
    handle: Operand,
    (tys, args): (&[Ty], &[Local]),
    tf: &patina_sema::prelude::TraitFn,
    results: &[ValTy],
    fallback: Option<(String, Vec<Operand>)>,
) -> Vec<Local> {
    let (buf, len) = encode(b, tys, args);
    let r = b.call_fn(
        CALL,
        vec![l(offer), i64c(method as i64), handle, l(buf), l(len)],
        &[ValTy::I32; 3],
    );
    let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
    let Some((callee, call_args)) = fallback else {
        decode_answer(b, tf.ret, tf.fails, r[0], r[1], &outs);
        return outs;
    };
    // [`super::NOT_SERVED`]: failed, with no error's value, which no failure has.
    let failed = b.bin32(BinOp::Eq, l(r[0]), i32c(0));
    let empty = b.bin32(BinOp::Eq, l(r[2]), i32c(0));
    let mine = b.bin32(BinOp::And, l(failed), l(empty));
    b.if_else(
        l(mine),
        |b| {
            let got = b.call_fn(&callee, call_args, results);
            for (o, g) in outs.iter().zip(got) {
                b.assign(*o, Expr::Op(l(g)));
            }
        },
        |b| decode_answer(b, tf.ret, tf.fails, r[0], r[1], &outs),
    );
    outs
}

/// The answer of a call through the host, `bytes`, read into `outs` (the call's flat
/// result, [`flat_result`]): when `ok`, its success; else its error's value, for a
/// function that can fail (one that can't traps: the host answered wrong).
fn decode_answer(
    b: &mut FnBuilder,
    ret: Ty,
    fails: Option<Ty>,
    ok: Local,
    bytes: Local,
    outs: &[Local],
) {
    let Some(err) = fails else {
        let failed = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(ok));
        b.if_(l(failed), |b| b.emit(Inst::Trap));
        let p = b.set(ValTy::I32, Expr::Op(l(bytes)));
        wire::decode(b, ret, outs, &mut 0, p);
        return;
    };
    let n = flat(ret).len();
    b.if_else(
        l(ok),
        |b| {
            b.assign(outs[0], Expr::Op(i32c(-1)));
            let p = b.set(ValTy::I32, Expr::Op(l(bytes)));
            wire::decode(b, ret, &outs[1..1 + n], &mut 0, p);
        },
        |b| {
            // The error's value: its case, then what its cases carry, as the error
            // enum's flat values are.
            let mut err_outs = vec![outs[0]];
            err_outs.extend(&outs[1 + n..]);
            let p = b.set(ValTy::I32, Expr::Op(l(bytes)));
            wire::decode(b, err, &err_outs, &mut 0, p);
        },
    );
}

/// What a served function gave back, `r` its flat result ([`flat_result`]), as the
/// answer: whether it returned, and its result's bytes, or its error's.
fn answer(b: &mut FnBuilder, ret: Ty, fails: Option<Ty>, r: &[Local]) -> (Local, Local, Local) {
    let (ok, out, out_len) = (
        b.local(ValTy::I32),
        b.local(ValTy::I32),
        b.local(ValTy::I32),
    );
    let Some(err) = fails else {
        let (p, n) = bytes_of(b, &[ret], r);
        b.assign(ok, Expr::Op(i32c(1)));
        b.assign(out, Expr::Op(l(p)));
        b.assign(out_len, Expr::Op(l(n)));
        return (ok, out, out_len);
    };
    let n = flat(ret).len();
    let returned = b.bin32(BinOp::Eq, l(r[0]), i32c(-1));
    b.assign(ok, Expr::Op(l(returned)));
    b.if_else(
        l(returned),
        |b| {
            let (p, len) = bytes_of(b, &[ret], &r[1..1 + n]);
            b.assign(out, Expr::Op(l(p)));
            b.assign(out_len, Expr::Op(l(len)));
        },
        |b| {
            let mut vals = vec![r[0]];
            vals.extend(&r[1 + n..]);
            let (p, len) = bytes_of(b, &[err], &vals);
            b.assign(out, Expr::Op(l(p)));
            b.assign(out_len, Expr::Op(l(len)));
        },
    );
    (ok, out, out_len)
}

/// [`encode`], nothing for a value of no type (`()`).
pub(super) fn bytes_of(b: &mut FnBuilder, tys: &[Ty], vals: &[Local]) -> (Local, Local) {
    if tys.iter().all(|t| *t == Ty::Unit) {
        let p = b.set(ValTy::I32, Expr::Op(i32c(8)));
        let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
        return (p, n);
    }
    encode(b, tys, vals)
}

/// `body` for each `i` from 0 to `n`.
fn each(b: &mut FnBuilder, n: Local, body: impl FnOnce(&mut FnBuilder, Local)) {
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        body(b, i);
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
}
