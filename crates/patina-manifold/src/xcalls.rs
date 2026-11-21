//! Calls between mods by component [X4; rung 13]: a dependency's `pub` component's
//! `pub fn`, called on another entity (`p.CoinPurse.deposit(coins)`), and the mod's
//! own `pub` components' `pub fn`s, offered for its dependents' calls.
//!
//! The caller names the function by its id, a hash of `<mod>::<Component>.<fn>`,
//! and the component by its type id; the host runs the function in the offering
//! mod's own instance, as that mod, inside the caller's run (`calls.call` with a
//! `component` target), and refuses an entity that does not carry it. Arguments and
//! result go as bytes ([`crate::wire`]); a unique value (an amount) goes as the
//! handle the run holds it by, which the callee holds from then on. Both sides
//! derive the function's signature from its types ([`signature`]); the host refuses
//! a caller built against another one at load.
//!
//! What another entity carries of a dependency's components is read through the
//! system's bundle, by the component's type id, as the mod's own are.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::{flat, flat_result};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, ValTy};
use patina_sema::items::FnSig;
use patina_sema::{ComponentSig, HostPrelude, Ty};

use crate::decls::{snake, type_id};
use crate::glue::Glue;
use crate::wire;

/// `xcall(handle, component type, function id, args, len) -> (bytes, len)`:
/// `calls.call` on a `component` target.
pub const XCALL: &str = "patina.host.xcall";

/// A dependency's component's type id: its base part's, `<namespace>:<component>`,
/// in the namespace the dependency keys things in (its id unless its `mod.toml`
/// names another) [K1].
pub fn component_type(namespace: &str, component: &str) -> u64 {
    type_id(&format!("{namespace}:{}", snake(component)))
}

/// The bytes of a function that can fail's reply [K2h; base-lib-3]: its status as the
/// failure's case (-1, no case, for success; a failure's values with it), then its
/// success's values when it succeeded. `r` is its result as it gives it: the status,
/// the success's flat values, the failure's.
fn failing_reply(b: &mut FnBuilder, ret: Ty, fails: Ty, r: &[Local]) -> [Operand; 2] {
    let nret = flat(ret).len();
    let status = r[0];
    let success = r[1..1 + nret].to_vec();
    let mut failure = vec![status];
    failure.extend_from_slice(&r[1 + nret..]);
    let mut texts = Vec::new();
    let fixed = wire::room(fails, &failure, &mut 0, &mut texts)
        + wire::room(ret, &success, &mut 0, &mut texts);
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
    wire::encode(b, fails, &failure, &mut 0, q);
    let ok = b.bin32(BinOp::Eq, l(status), i32c(-1));
    b.if_(l(ok), |b| wire::encode(b, ret, &success, &mut 0, q));
    let len = b.bin32(BinOp::Sub, l(q), l(buf));
    [l(buf), l(len)]
}

/// A function's id: the hash of `<mod>::<Component>.<fn>` (a dependency's function
/// carries that as its qualified name; the mod's own is qualified without its mod).
/// Its mod is named by its id, not its namespace: a call is routed to a mod, and two
/// mods may share a namespace [K1].
pub fn function_id(qualified: &str) -> u64 {
    type_id(qualified)
}

/// What a function's signature is, for a call between mods: its parameters' and
/// result's types spelled out ([`wire::spell`]), an amount by its kind's key.
/// `amount` gives an amount type's key (`cash:gold`).
pub fn signature(prelude: &HostPrelude, f: &FnSig, amount: &dyn Fn(u16) -> String) -> u64 {
    let spell = |t: Ty| match t {
        Ty::Amount(a) => format!("amount {}", amount(a)),
        t => wire::spell(t, prelude),
    };
    let params: Vec<String> = f.params.iter().map(|p| spell(p.ty)).collect();
    let name = f.qualified.rsplit('.').next().unwrap_or(&f.qualified);
    type_id(&format!(
        "fn {name}({})->{}",
        params.join(","),
        spell(f.ret)
    ))
}

/// Whether a `pub fn` of a `pub` component is one other mods may call
/// ([`HostPrelude::not_callable`]).
pub fn callable(prelude: &HostPrelude, c: &ComponentSig, f: &FnSig) -> bool {
    // The function made to read a `pub var`: other mods read it so [K2b; the owner,
    // 2026-11-20]. Another var's stays the mod's.
    let getter_ok = match f.getter {
        None => true,
        Some(patina_sema::items::Got::Var(i)) => c.vars.get(i).is_some_and(|v| v.public),
        Some(_) => false,
    };
    f.public && getter_ok && f.held.is_none() && prelude.not_callable(f).is_none()
}

impl Glue<'_> {
    /// [`XCALL`]: `calls.call` on a component: what the host refuses fails the run
    /// here, with its reason.
    pub fn xcall_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "call")?;
        let ret = self.types.result_of(&iface, "call")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let target = self.types.param_of(&iface, "call", "target")?;
        let component = self.types.case(&target, "component")?;
        let mut b = FnBuilder::new(
            XCALL,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            i32c(component as i32),
            l(b.param(0)),
            l(b.param(1)),
            l(b.param(2)),
            l(b.param(3)),
            l(b.param(4)),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "a call to another mod's function",
            &[],
            &[
                (
                    "missing",
                    "the entity is gone, or doesn't carry that mod's component",
                ),
                ("unavailable", "it can't be called"),
            ],
        )?;
        let bytes = b.load(MemTy::I32, l(rp), po);
        let len = b.load(MemTy::I32, l(rp), po + 4);
        b.ret(vec![l(bytes), l(len)]);
        Ok(b.finish())
    }

    /// `patina.remote.<mod>::<Component>.<fn>(handle, id, params…) -> results`: a
    /// dependency's function on another entity, through the host.
    pub fn foreign_entry(&self, c: &ComponentSig, f: &FnSig) -> Result<Function, String> {
        let module = c
            .foreign
            .as_deref()
            .ok_or("a dependency's component without its mod")?;
        // Its type is keyed in the namespace the dependency keys things in [K1].
        let module = self
            .key_namespaces
            .get(module)
            .map_or(module, String::as_str);
        let mut params = vec![ValTy::I64, ValTy::I64];
        for p in &f.params {
            params.extend(flat(p.ty));
        }
        let results = flat_result(f.ret, f.fails);
        let mut b = FnBuilder::new(
            patina_ir::remote_entry(&f.qualified),
            params.clone(),
            results.clone(),
        );
        let handle = b.param(0);
        let locals: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        let mut texts = Vec::new();
        let mut fixed = 0;
        let mut k = 0;
        for p in &f.params {
            fixed += wire::room(p.ty, &locals, &mut k, &mut texts);
        }
        let size = b.set(ValTy::I32, Expr::Op(i32c(fixed.max(1))));
        for text in texts {
            b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(text)));
        }
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(8)],
            &[ValTy::I32],
        )[0];
        let q = b.set(ValTy::I32, Expr::Op(l(buf)));
        let mut k = 0;
        for p in &f.params {
            wire::encode(&mut b, p.ty, &locals, &mut k, q);
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        let r = b.call_fn(
            XCALL,
            vec![
                l(handle),
                i64c(component_type(module, &c.name) as i64),
                i64c(function_id(&f.qualified) as i64),
                l(buf),
                l(len),
            ],
            &[ValTy::I32, ValTy::I32],
        );
        let p = b.set(ValTy::I32, Expr::Op(l(r[0])));
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        match f.fails {
            None => wire::decode(&mut b, f.ret, &outs, &mut 0, p),
            // A function that can fail [K2h; base-lib-3]: its status, read as the
            // failure's case (-1, no case, for success) with the failure's values,
            // then its success's values when it succeeded.
            Some(fails) => {
                let nret = flat(f.ret).len();
                let mut failure = vec![outs[0]];
                failure.extend_from_slice(&outs[1 + nret..]);
                wire::decode(&mut b, fails, &failure, &mut 0, p);
                let ok = b.bin32(BinOp::Eq, l(outs[0]), i32c(-1));
                let success = outs[1..1 + nret].to_vec();
                b.if_(l(ok), |b| wire::decode(b, f.ret, &success, &mut 0, p));
            }
        }
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// `patina.has.<Component>(handle) -> bool` for a dependency's component: its
    /// base part, read through the bundle of the run by its type id.
    pub fn foreign_has_fn(&self, m: &mut Module, c: &ComponentSig) -> Result<Function, String> {
        let module = c
            .foreign
            .as_deref()
            .ok_or("a dependency's component without its mod")?;
        let module = self
            .key_namespaces
            .get(module)
            .map_or(module, String::as_str);
        let mut b = FnBuilder::new(
            patina_ir::lower::has_component(&c.name),
            vec![ValTy::I64],
            vec![ValTy::I32],
        );
        let who = b.param(0);
        let bundle = l(b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global))));
        let (has, _, _) =
            self.read_type(&mut b, m, bundle, l(who), component_type(module, &c.name))?;
        b.ret(vec![l(has)]);
        Ok(b.finish())
    }

    /// `patina.offer.<Component>.<fn>(bundle, entity, args, len) -> (bytes, len)`:
    /// a `pub fn` of one of the mod's `pub` components, as the host runs it for a
    /// dependent's call on `entity`. As a trait's offered function is
    /// ([`crate::offers`]): inside the caller's run, on the bundle the host lends,
    /// its frames loaded and written back, its values read from the call's bytes
    /// and what it gives back written as bytes.
    pub fn component_fn_entry(
        &self,
        m: &mut Module,
        frames: &[crate::glue::Frame<'_>],
        reach: &[usize],
        f: &FnSig,
        access: Option<&patina_sema::access::Access>,
    ) -> Result<Function, String> {
        let touch = match access {
            Some(a) => crate::frames::Touch::of(frames, a),
            None => crate::frames::Touch::all(frames),
        };
        let comp = frames[reach[0]].component;
        let mut b = FnBuilder::new(
            crate::offers::entry_name(&f.qualified),
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, entity, args) = (b.param(0), b.param(1), b.param(2));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        // The host checked the component; what it needs must be there too.
        for &c in reach.iter().skip(1) {
            let why = format!(
                "the entity has no {}, which {} needs",
                frames[c].component.name, comp.name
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
        let ctx = self.open_frames_touching(&mut b, frames, reach, &touch, l(bundle), l(entity));
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let mut call_args = vec![l(ctx), l(entity), l(id)];
        for param in &f.params {
            let outs: Vec<Local> = flat(param.ty).into_iter().map(|t| b.local(t)).collect();
            let mut k = 0;
            wire::decode(&mut b, param.ty, &outs, &mut k, p);
            call_args.extend(outs.into_iter().map(l));
        }
        let results = patina_ir::lower::flat_result(f.ret, f.fails);
        let r = b.call_fn(&f.qualified, call_args, &results);
        if touch.writes_any(reach) {
            self.flush_touched(&mut b, reach, &touch, ctx);
        }
        let reply = match f.fails {
            None => crate::offers::reply_bytes(&mut b, f.ret, &r),
            Some(fails) => failing_reply(&mut b, f.ret, fails, &r),
        };
        b.ret(reply.to_vec());
        Ok(b.finish())
    }
}
