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
use patina_ir::lower::{SERVER_BEGIN, SERVER_END, flat, flat_result};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, ValTy};
use patina_sema::items::FnSig;
use patina_sema::{ComponentSig, HostPrelude, Ty};

use crate::decls::{snake, type_id};
use crate::glue::Glue;
use crate::wire;

/// `xcall(handle, component type, function id, args, len) -> (bytes, len)`:
/// `calls.call` on a `component` target.
pub const XCALL: &str = "patina.host.xcall";
/// What a call to a dependency's component an entity doesn't carry fails the run
/// with: the engine's words for its own refusal ([`Glue::xcall_fn`]'s `missing`).
const MISSING: &str =
    "a call to another mod's function: the entity is gone, or doesn't carry that mod's component";

/// `calls.call` on a free function (`target::free`): a dependency's `extend`
/// function, its receiver in the arguments [K2c; base-lib-4].
pub const XFREE: &str = "patina.host.xfree";
/// [`XCALL`] for a function that can fail: `-> (failed, bytes, len)`, the bytes its
/// error's when it failed (`call-error::failed`), and only that call undone
/// [A2, X4; crossmod-1].
pub const XCALL_FAILING: &str = "patina.host.xcall_failing";
/// `calls.call-struct` (base-lib-4 E5): `(name, len, method, args, n) -> (failed,
/// bytes, len)`, a trait method another mod offers for the data struct `name`
/// [Q2, K5; trait-remainders].
pub const XCALL_STRUCT: &str = "patina.host.xcall_struct";

/// How an entry answers a failure to the `plugin-calls` dispatch: its length with
/// this bit set, which the dispatch answers as `failed(bytes)` [crossmod-1].
pub const FAILED_BIT: i32 = i32::MIN;

/// A dependency's component's type id: its base part's, `<namespace>:<component>`,
/// in the namespace the dependency keys things in (its id unless its `mod.toml`
/// names another) [K1].
pub fn component_type(namespace: &str, component: &str) -> u64 {
    type_id(&format!("{namespace}:{}", snake(component)))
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
    // What it fails with is part of it: a caller built against another error is
    // refused at load [crossmod-1]. One that can't fail is spelled as before.
    let fails = f
        .fails
        .map_or(String::new(), |e| format!(" fails {}", spell(e)));
    type_id(&format!(
        "fn {name}({})->{}{fails}",
        params.join(","),
        spell(f.ret)
    ))
}

/// Whether a `pub fn` of a `pub` component is one other mods may call
/// ([`HostPrelude::not_callable`]).
pub fn callable(prelude: &HostPrelude, c: &ComponentSig, f: &FnSig) -> bool {
    // The function made to read a `pub var` or a `pub let`: other mods read them so
    // [K2b; the owner, 2026-11-20; X4]. Another var's or setting's stays the mod's,
    // and so does the one made to change a `pub var` inside its mod [C3].
    let getter_ok = match f.getter {
        None => true,
        Some(patina_sema::items::Got::Var(i)) => c.vars.get(i).is_some_and(|v| v.public),
        Some(patina_sema::items::Got::Setting(i)) => c.settings.get(i).is_some_and(|s| s.public),
        Some(_) => false,
    };
    // A function that waits is answered from a task of its own, ended with
    // `finish-waiting` ([`patina_sema::waiting`]).
    f.public
        && getter_ok
        && f.held.is_none()
        && (!f.waits || patina_sema::waiting::served(c, f))
        && prelude.not_callable(f).is_none()
}

impl Glue<'_> {
    /// [`XCALL`]: `calls.call` on a component: what the host refuses fails the run
    /// here, with its reason.
    pub fn xcall_fn(&self, m: &mut Module) -> Result<Function, String> {
        self.xcall_to(m, false)
    }

    /// [`XFREE`]: `calls.call` on a free function, `(function, args)`: what the host
    /// refuses fails the run here [K2c; base-lib-4].
    pub fn xfree_fn(&self, m: &mut Module) -> Result<Function, String> {
        self.xcall_to(m, true)
    }

    fn xcall_to(&self, m: &mut Module, free: bool) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "call")?;
        let ret = self.types.result_of(&iface, "call")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let target = self.types.param_of(&iface, "call", "target")?;
        let case = self
            .types
            .case(&target, if free { "free" } else { "component" })?;
        let params = if free {
            vec![ValTy::I64, ValTy::I32, ValTy::I32]
        } else {
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32]
        };
        let mut b = FnBuilder::new(
            if free { XFREE } else { XCALL },
            params,
            vec![ValTy::I32, ValTy::I32],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = if free {
            vec![
                i32c(case as i32),
                i64c(0),
                i64c(0),
                l(b.param(0)),
                l(b.param(1)),
                l(b.param(2)),
                l(rp),
            ]
        } else {
            vec![
                i32c(case as i32),
                l(b.param(0)),
                l(b.param(1)),
                l(b.param(2)),
                l(b.param(3)),
                l(b.param(4)),
                l(rp),
            ]
        };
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

    /// [`XCALL_FAILING`]: [`XCALL`], with `failed(bytes)` an answer, not a refusal:
    /// the callee's failure, as its error's bytes.
    pub fn xcall_failing_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "call")?;
        let ret = self.types.result_of(&iface, "call")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("calls.call has no error type")?;
        let vp = self.types.variant_payload(&err)?;
        let target = self.types.param_of(&iface, "call", "target")?;
        let component = self.types.case(&target, "component")?;
        let mut b = FnBuilder::new(
            XCALL_FAILING,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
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
        // `missing` and `unavailable` fail the run here; `failed` is the callee's.
        self.refuse_read_but(
            &mut b,
            m,
            &ret,
            rp,
            "a call to another mod's function",
            &["failed"],
        )?;
        let failed = b.load(MemTy::U8, l(rp), 0);
        let bytes = b.local(ValTy::I32);
        let len = b.local(ValTy::I32);
        b.if_else(
            l(failed),
            |b| {
                let at = po + vp;
                let x = b.load(MemTy::I32, l(rp), at);
                let n = b.load(MemTy::I32, l(rp), at + 4);
                b.assign(bytes, Expr::Op(l(x)));
                b.assign(len, Expr::Op(l(n)));
            },
            |b| {
                let x = b.load(MemTy::I32, l(rp), po);
                let n = b.load(MemTy::I32, l(rp), po + 4);
                b.assign(bytes, Expr::Op(l(x)));
                b.assign(len, Expr::Op(l(n)));
            },
        );
        b.ret(vec![l(failed), l(bytes), l(len)]);
        Ok(b.finish())
    }

    /// [`XCALL_STRUCT`]: `calls.call-struct(name, method, args)`, with `failed(bytes)`
    /// an answer: `(name, len, method, args, n) -> (failed, bytes, len)`. What else
    /// the host refuses (no loaded mod offers the method for the struct) fails the
    /// run here [Q2, K5; base-lib-4 E5].
    pub fn xcall_struct_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "call-struct")?;
        let ret = self.types.result_of(&iface, "call-struct")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("calls.call-struct has no error type")?;
        let vp = self.types.variant_payload(&err)?;
        let mut b = FnBuilder::new(
            XCALL_STRUCT,
            vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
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
        self.refuse_read_but(
            &mut b,
            m,
            &ret,
            rp,
            "a call to the struct another mod offers it with",
            &["failed"],
        )?;
        let failed = b.load(MemTy::U8, l(rp), 0);
        let bytes = b.local(ValTy::I32);
        let len = b.local(ValTy::I32);
        b.if_else(
            l(failed),
            |b| {
                let at = po + vp;
                let x = b.load(MemTy::I32, l(rp), at);
                let n = b.load(MemTy::I32, l(rp), at + 4);
                b.assign(bytes, Expr::Op(l(x)));
                b.assign(len, Expr::Op(l(n)));
            },
            |b| {
                let x = b.load(MemTy::I32, l(rp), po);
                let n = b.load(MemTy::I32, l(rp), po + 4);
                b.assign(bytes, Expr::Op(l(x)));
                b.assign(len, Expr::Op(l(n)));
            },
        );
        b.ret(vec![l(failed), l(bytes), l(len)]);
        Ok(b.finish())
    }

    /// Whether the engine delimits another mod's struct in a trait-typed data field
    /// (`data_delimited`, base-lib-4 E19): keyed `<namespace>::<Name>`, its fields
    /// after their length. On one that doesn't, such a struct is one the mod
    /// doesn't know, as before.
    pub fn delimited(&self) -> bool {
        self.bundle.description.features.get("data_delimited") == Some(&true)
    }

    /// [`patina_ir::DATA_CALL_SCRIPT`]: `(name, len, entity, id, player…) -> bool`. A
    /// name keyed by another mod (`<mod>::world.Farm.ripe`, as the engine keys a
    /// `Script` a dependent's data wrote) is that mod's function, called through
    /// `calls.call-script` with the run's entity and the player; its `bool` is the
    /// answer [Q1; the owner's decision, 2026-12-05]. A bare name (one none of the
    /// mod's own functions is), a call the host can't make (no such offer, or one
    /// that writes) and an engine without `features.script_calls` give `false`, as a
    /// name none of the mod's functions is does in the mod's own data.
    pub fn data_call_script_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut params = vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I64];
        params.extend(flat(Ty::Player));
        let mut b = FnBuilder::new(patina_ir::DATA_CALL_SCRIPT, params, vec![ValTy::I32]);
        if !self.resolved.script_calls {
            b.ret(vec![i32c(0)]);
            return Ok(b.finish());
        }
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "call-script")?;
        let ret = self.types.result_of(&iface, "call-script")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let (name, nlen) = (b.param(0), b.param(1));
        let (entity, id) = (b.param(2), b.param(3));
        let player: Vec<Local> = (4..9).map(|i| b.param(i)).collect();
        let other = crate::codec::keyed(&mut b, name, nlen);
        let bare = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(other));
        b.if_(l(bare), |b| b.ret(vec![i32c(0)]));
        // The run's entity, its handle then its lasting id; then the player.
        let mut texts = Vec::new();
        let fixed = 16 + wire::sized(&mut b, Ty::Player, &player, &mut 0, &mut texts);
        let size = b.set(ValTy::I32, Expr::Op(i32c(fixed)));
        for text in texts {
            b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(text)));
        }
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(8)],
            &[ValTy::I32],
        )[0];
        b.store(MemTy::I64, l(buf), 0, l(entity));
        b.store(MemTy::I64, l(buf), 8, l(id));
        let q = b.bin32(BinOp::Add, l(buf), i32c(16));
        wire::encode(&mut b, Ty::Player, &player, &mut 0, q);
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let shape = crate::offers::script_shape();
        let args = vec![l(name), l(nlen), i64c(shape as i64), l(buf), l(len), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        // Any error is `false`: the name is no script the mod offers for this.
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| b.ret(vec![i32c(0)]));
        let bytes = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let out = b.local(ValTy::I32);
        decode_answer(&mut b, Ty::Bool, None, bytes, n, &[out]);
        b.ret(vec![l(out)]);
        Ok(b.finish())
    }

    /// [`patina_ir::DATA_CALL_STRUCT`] for function `method` of trait `t`:
    /// `(name, len, bytes, n, args…) -> result`. A value keyed by another mod's
    /// namespace holds that struct's fields after their length (E19): they go to
    /// [`XCALL_STRUCT`] as the struct (its `self`, as its own mod's data reads it),
    /// the arguments after them as any call between mods writes its own, and the
    /// answer reads as one ([`decode_answer`]). A bare name is a struct of the
    /// mod's own schema the mod doesn't know, and fails the run.
    pub fn data_call_struct_fn(
        &self,
        m: &mut Module,
        prelude: &HostPrelude,
        t: u16,
        method: usize,
    ) -> Result<Function, String> {
        let tr = &prelude.traits[t as usize];
        let tf = tr
            .fns
            .get(method)
            .ok_or_else(|| format!("trait `{}` has no function {method}", tr.name))?;
        let mut params = vec![ValTy::I32; 4];
        for (_, ty) in &tf.params {
            params.extend(flat(*ty));
        }
        let results = flat_result(tf.ret, tf.fails);
        let mut b = FnBuilder::new(
            format!("{}{t}.{method}", patina_ir::DATA_CALL_STRUCT),
            params.clone(),
            results.clone(),
        );
        let (name, nlen, value) = (b.param(0), b.param(1), b.param(2));
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        let why = format!("this `{}` is a struct the mod doesn't know", tr.name);
        let (said, said_len) = Self::text(m, &why);
        if !self.delimited() {
            b.call_fn(crate::glue_ext::FAIL_HERE, vec![said, said_len], &[]);
            b.ret(outs.iter().map(|o| l(*o)).collect());
            return Ok(b.finish());
        }
        let other = crate::codec::keyed(&mut b, name, nlen);
        let bare = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(other));
        b.if_(l(bare), |b| {
            b.call_fn(crate::glue_ext::FAIL_HERE, vec![said, said_len], &[]);
            b.ret(outs.iter().map(|o| l(*o)).collect());
        });
        // The struct's fields, after their length.
        let p = b.set(ValTy::I32, Expr::Op(l(value)));
        let n = crate::codec::read_varint32(&mut b, p);
        let locals: Vec<Local> = (4..params.len()).map(|i| b.param(i)).collect();
        let (mut texts, mut fixed, mut k) = (Vec::new(), 0, 0);
        for (_, ty) in &tf.params {
            fixed += wire::sized(&mut b, *ty, &locals, &mut k, &mut texts);
        }
        let size = b.bin32(BinOp::Add, l(n), i32c(fixed.max(1)));
        for text in texts {
            b.assign(size, Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(text)));
        }
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(8)],
            &[ValTy::I32],
        )[0];
        b.emit(Inst::Copy {
            dst: l(buf),
            src: l(p),
            len: l(n),
        });
        let q = b.bin32(BinOp::Add, l(buf), l(n));
        let mut k = 0;
        for (_, ty) in &tf.params {
            wire::encode(&mut b, *ty, &locals, &mut k, q);
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        let id = crate::offers::method_id(crate::offers::owner(prelude, t), &tr.name, &tf.name);
        let r = b.call_fn(
            XCALL_STRUCT,
            vec![l(name), l(nlen), i64c(id as i64), l(buf), l(len)],
            &[ValTy::I32, ValTy::I32, ValTy::I32],
        );
        // The callee's failure: its error's bytes, the length marked as an entry
        // marks it.
        let answer = b.set(ValTy::I32, Expr::Op(l(r[2])));
        b.if_(l(r[0]), |b| {
            b.assign(
                answer,
                Expr::Bin(BinOp::Or, ValTy::I32, l(answer), i32c(FAILED_BIT)),
            );
        });
        decode_answer(&mut b, tf.ret, tf.fails, r[1], answer, &outs);
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// `patina.remote.<mod>::<Component>.<fn>(handle, id, params…) -> results`: a
    /// dependency's function on another entity, through the host.
    pub fn foreign_entry(
        &self,
        m: &mut Module,
        c: &ComponentSig,
        f: &FnSig,
    ) -> Result<Function, String> {
        let module = c
            .foreign
            .as_deref()
            .ok_or("a dependency's component without its mod")?;
        // Its type is keyed in the namespace the dependency keys things in [K1].
        let module = self
            .key_namespaces
            .get(module)
            .map_or(module, String::as_str);
        // A dependency's `extend` function: its receiver is the entity the call is
        // made on, and goes first in its arguments, to a free function [K2c]; or,
        // of a value other than an entity's, that value's bytes (X4 batch).
        let free = !c.is_component();
        let own: &[patina_sema::items::HandlerParam] =
            if free { &f.params[1..] } else { &f.params };
        let recv = match c.holder {
            patina_sema::items::Holder::Extend(t) if free && !HostPrelude::extends_entity(t) => t,
            _ => Ty::Entity,
        };
        let mut params = match recv {
            Ty::Entity => vec![ValTy::I64, ValTy::I64],
            other => flat(other),
        };
        let width = params.len();
        for p in own {
            params.extend(flat(p.ty));
        }
        let results = flat_result(f.ret, f.fails);
        let mut b = FnBuilder::new(
            patina_ir::remote_entry(&f.qualified),
            params.clone(),
            results.clone(),
        );
        let handle = b.param(0);
        let receiver: Vec<Local> = (0..width).map(|i| b.param(i)).collect();
        let locals: Vec<Local> = (width..params.len()).map(|i| b.param(i)).collect();
        let mut texts = Vec::new();
        let mut fixed = 0;
        if free {
            fixed += wire::sized(&mut b, recv, &receiver, &mut 0, &mut texts);
        }
        let mut k = 0;
        for p in own {
            fixed += wire::sized(&mut b, p.ty, &locals, &mut k, &mut texts);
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
        if free {
            wire::encode(&mut b, recv, &receiver, &mut 0, q);
        }
        let mut k = 0;
        for p in own {
            wire::encode(&mut b, p.ty, &locals, &mut k, q);
        }
        let len = b.bin32(BinOp::Sub, l(q), l(buf));
        // A dependency's `extend` function: a free function's call (one that can fail
        // isn't called from another mod yet; the checker says so) [K2c].
        if free {
            let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
            let r = b.call_fn(
                XFREE,
                vec![i64c(function_id(&f.qualified) as i64), l(buf), l(len)],
                &[ValTy::I32, ValTy::I32],
            );
            let p = b.set(ValTy::I32, Expr::Op(l(r[0])));
            wire::decode(&mut b, f.ret, &outs, &mut 0, p);
            b.ret(outs.into_iter().map(l).collect());
            return Ok(b.finish());
        }
        // The entity must carry the component. The engine refuses a call to one it
        // doesn't carry only once the caller's run has read that component, so the
        // run asks first (a read of its base part, which also tells the engine) and
        // fails here in the engine's words: a player a game gave no purse fails the
        // claim at the reward's line (Q37).
        let has = b.call_fn(
            &patina_ir::lower::has_component(&c.name),
            vec![l(handle)],
            &[ValTy::I32],
        )[0];
        let (said, said_len) = crate::glue::Glue::text(m, MISSING);
        let missing = b.bin32(BinOp::Eq, l(has), i32c(0));
        b.if_(l(missing), |b| {
            b.call_fn(crate::glue_ext::FAIL_HERE, vec![said, said_len], &[]);
        });
        let call_args = vec![
            l(handle),
            i64c(component_type(module, &c.name) as i64),
            i64c(function_id(&f.qualified) as i64),
            l(buf),
            l(len),
        ];
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        let Some(err) = f.fails else {
            let r = b.call_fn(XCALL, call_args, &[ValTy::I32, ValTy::I32]);
            let p = b.set(ValTy::I32, Expr::Op(l(r[0])));
            wire::decode(&mut b, f.ret, &outs, &mut 0, p);
            b.ret(outs.into_iter().map(l).collect());
            return Ok(b.finish());
        };
        // One that can fail answers as a call that fails does here: its status
        // (-1 for the success), its success's values, then what its error's case
        // carries ([`flat_result`]).
        let r = b.call_fn(
            XCALL_FAILING,
            call_args,
            &[ValTy::I32, ValTy::I32, ValTy::I32],
        );
        let p = b.set(ValTy::I32, Expr::Op(l(r[1])));
        let n = flat(f.ret).len();
        b.if_else(
            l(r[0]),
            |b| {
                // The error's value: its case, then (for a case that carries
                // values) every case's values, as the error enum's flat values are.
                let mut err_outs = vec![outs[0]];
                err_outs.extend(&outs[1 + n..]);
                wire::decode(b, err, &err_outs, &mut 0, p);
            },
            |b| {
                b.assign(outs[0], Expr::Op(i32c(-1)));
                wire::decode(b, f.ret, &outs[1..1 + n], &mut 0, p);
            },
        );
        b.ret(outs.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// The entry of one of the mod's `extend` functions another mod calls, as a
    /// free function (`target::free`) [K2c; base-lib-4]: `(bundle, _, args, len)`,
    /// its receiver the arguments' first value, an entity, then its parameters. It
    /// runs with no frames of its own (an `extend` holds no state), on the receiver.
    /// An `extend` of `ty`, a value other than an entity's, reads its receiver as
    /// that value's bytes and runs on no entity (X4 batch).
    pub fn free_fn_entry(&self, f: &FnSig, ty: Ty) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            crate::offers::entry_name(&f.qualified),
            vec![ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (bundle, args) = (b.param(0), b.param(2));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        self.no_timer_runs(&mut b);
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let mut call_args = Vec::new();
        if HostPrelude::extends_entity(ty) {
            let receiver = [b.local(ValTy::I64), b.local(ValTy::I64)];
            wire::decode(&mut b, Ty::Entity, &receiver, &mut 0, p);
            call_args.extend([i32c(0), l(receiver[0]), l(receiver[1])]);
            call_args.extend(receiver.iter().map(|r| l(*r)));
        } else {
            let receiver: Vec<Local> = flat(ty).into_iter().map(|t| b.local(t)).collect();
            wire::decode(&mut b, ty, &receiver, &mut 0, p);
            call_args.extend([i32c(0), i64c(0), i64c(0)]);
            call_args.extend(receiver.into_iter().map(l));
        }
        for param in f.params.iter().skip(1) {
            let outs: Vec<Local> = flat(param.ty).into_iter().map(|t| b.local(t)).collect();
            wire::decode(&mut b, param.ty, &outs, &mut 0, p);
            call_args.extend(outs.into_iter().map(l));
        }
        let results = flat_result(f.ret, f.fails);
        let r = b.call_fn(&f.qualified, call_args, &results);
        let reply = answer_bytes(&mut b, f.ret, f.fails, &r);
        b.ret(reply.to_vec());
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

    /// `patina.has.<Part>(entity) -> bool` for a part of the engine's an entity may
    /// have (`with Brain`), asked of the engine [F12, F13]. A part the engine has no
    /// question for is a build error naming it.
    pub fn host_has_fn(&self, m: &mut Module, part: &str) -> Result<Function, String> {
        let (iface, func) = match part {
            "Brain" => ("manifold:entity/brain", "has-brain"),
            _ => {
                return Err(format!(
                    "this engine gives a mod no way to ask whether an entity has a `{part}`: `with {part}` isn't built against it"
                ));
            }
        };
        let iface = self.iface(iface);
        let (callee, sig) = self.import(m, &iface, func)?;
        let mut b = FnBuilder::new(
            patina_ir::lower::has_component(part),
            vec![ValTy::I64],
            vec![ValTy::I32],
        );
        let args = vec![l(b.param(0))];
        self.checked(&sig, &args, &b)?;
        let has = b.local(ValTy::I32);
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![has],
        });
        b.ret(vec![l(has)]);
        Ok(b.finish())
    }

    /// `patina.offer.<Component>.<fn>(bundle, entity, args, len) -> (bytes, len)`:
    /// a `pub fn` of one of the mod's `pub` components, as the host runs it for a
    /// dependent's call on `entity`. As a trait's offered function is
    /// ([`crate::offers`]): inside the caller's run, on the bundle the host lends,
    /// its frames loaded and written back, its values read from the call's bytes
    /// and what it gives back written as bytes. `predictable`: predicted code may call
    /// it (K3), so it also runs in a predicted run on the presser's machine (E8).
    pub fn component_fn_entry(
        &self,
        m: &mut Module,
        frames: &[crate::glue::Frame<'_>],
        reach: &[usize],
        f: &FnSig,
        access: Option<&patina_sema::access::Access>,
        predictable: bool,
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
        // The function made to read a `pub var` reads that var alone: what the
        // component needs is no part of it, and nor is the entity's lasting id, unless
        // the var holds an amount or a unique value, which the engine keeps by it
        // [ladder-on-base, the cross-mod fuel].
        // (What it holds is the var's own type: a getter may answer less, as an
        // amount's getter answers how much.)
        let getter = match f.getter {
            Some(patina_sema::items::Got::Var(i)) => {
                comp.vars.get(i).is_some_and(|v| !holds_by_id(v.ty))
            }
            _ => false,
        };
        // The host checked the component; what it needs must be there too.
        for &c in reach.iter().skip(1).filter(|_| !getter) {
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
        // The entity's lasting id, which `emit`, `start` and amounts act on. A
        // function predicted code may call runs on the presser's machine too, whose
        // host answers none: as a predicted entry does, it asks on the server only,
        // and is 0 on the presser's machine, where nothing predictable uses it (K3
        // keeps all three out) [E8; ladder-on-base].
        let id = if getter {
            b.set(ValTy::I64, Expr::Op(i64c(0)))
        } else if predictable {
            self.lasting_id_fn(m)?;
            if m.function(SERVER_BEGIN).is_none() {
                for s in self.server_block_fns(m)? {
                    m.functions.push(s);
                }
            }
            let id = b.set(ValTy::I64, Expr::Op(i64c(0)));
            let on_server = b.call_fn(SERVER_BEGIN, vec![], &[ValTy::I32])[0];
            b.if_(l(on_server), |b| {
                let found = b.call_fn(crate::offers::LASTING_ID, vec![l(entity)], &[ValTy::I64])[0];
                b.assign(id, Expr::Op(l(found)));
                b.call_fn(SERVER_END, vec![], &[]);
            });
            id
        } else {
            self.lasting_id(m, &mut b, l(entity))?
        };
        let ctx = self.open_frames_touching(&mut b, frames, reach, &touch, l(bundle), l(entity));
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        let mut call_args = vec![l(ctx), l(entity), l(id)];
        for param in &f.params {
            let outs: Vec<Local> = flat(param.ty).into_iter().map(|t| b.local(t)).collect();
            let mut k = 0;
            wire::decode(&mut b, param.ty, &outs, &mut k, p);
            call_args.extend(outs.into_iter().map(l));
        }
        // One that waits answers from a task of its own: started, handed to the
        // host, and nothing answered yet; the task's end gives the caller its
        // result [X4, M3; crossmod-1 W].
        if f.waits {
            let task = b.call_fn(
                &patina_sema::waiting::begin_name(&f.qualified),
                call_args,
                &[ValTy::I64],
            )[0];
            if touch.writes_any(reach) {
                self.flush_touched(&mut b, reach, &touch, ctx);
            }
            b.call_fn(WAIT_IN, vec![l(task)], &[]);
            b.ret(vec![i32c(8), i32c(0)]);
            return Ok(b.finish());
        }
        let results = flat_result(f.ret, f.fails);
        let r = b.call_fn(&f.qualified, call_args, &results);
        if touch.writes_any(reach) {
            self.flush_touched(&mut b, reach, &touch, ctx);
        }
        let reply = answer_bytes(&mut b, f.ret, f.fails, &r);
        b.ret(reply.to_vec());
        Ok(b.finish())
    }
}

/// Whether a value of `t` holds something the engine keeps by its entity's lasting id:
/// an amount or a unique value (an item stack), in a list, a map, an option or a
/// struct too.
fn holds_by_id(t: patina_sema::Ty) -> bool {
    use patina_sema::Ty;
    match t {
        Ty::List(e) => holds_by_id(*e),
        Ty::Map(kv) => holds_by_id(kv.0) || holds_by_id(kv.1),
        Ty::Opt(t) => holds_by_id(*t),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| holds_by_id(*t)),
        t => t.is_unique(),
    }
}

/// What a function another mod called gives back, `r` its flat result
/// ([`flat_result`]), as the bytes of its reply. One that failed answers its error's
/// value, its length marked with [`FAILED_BIT`]: the host undoes that call alone and
/// hands the caller the bytes (`failed`) [A2; crossmod-1].
pub(crate) fn answer_bytes(
    b: &mut FnBuilder,
    ret: patina_sema::Ty,
    fails: Option<patina_sema::Ty>,
    r: &[Local],
) -> [Operand; 2] {
    let Some(err) = fails else {
        return crate::offers::reply_bytes(b, ret, r);
    };
    let n = flat(ret).len();
    let (out, out_len) = (b.local(ValTy::I32), b.local(ValTy::I32));
    let ok = b.bin32(BinOp::Eq, l(r[0]), i32c(-1));
    b.if_else(
        l(ok),
        |b| {
            let reply = crate::offers::reply_bytes(b, ret, &r[1..1 + n]);
            b.assign(out, Expr::Op(reply[0].clone()));
            b.assign(out_len, Expr::Op(reply[1].clone()));
        },
        |b| {
            let mut vals = vec![r[0]];
            vals.extend(&r[1 + n..]);
            let reply = crate::offers::reply_bytes(b, err, &vals);
            b.assign(out, Expr::Op(reply[0].clone()));
            let marked = b.bin32(BinOp::Or, reply[1].clone(), i32c(FAILED_BIT));
            b.assign(out_len, Expr::Op(l(marked)));
        },
    );
    [l(out), l(out_len)]
}

/// The answer of a call through the host, `bytes` and `len`, read into `outs` (the
/// call's flat result, [`flat_result`]): for a function that can fail, `len` marked
/// with [`FAILED_BIT`] carries its error's value, else its success [crossmod-1].
pub(crate) fn decode_answer(
    b: &mut FnBuilder,
    ret: patina_sema::Ty,
    fails: Option<patina_sema::Ty>,
    bytes: Local,
    len: Local,
    outs: &[Local],
) {
    let Some(err) = fails else {
        wire::decode(b, ret, outs, &mut 0, bytes);
        return;
    };
    let n = flat(ret).len();
    let failed = b.bin32(BinOp::LtS, l(len), i32c(0));
    b.if_else(
        l(failed),
        |b| {
            let mut err_outs = vec![outs[0]];
            err_outs.extend(&outs[1 + n..]);
            wire::decode(b, err, &err_outs, &mut 0, bytes);
        },
        |b| {
            b.assign(outs[0], Expr::Op(i32c(-1)));
            wire::decode(b, ret, &outs[1..1 + n], &mut 0, bytes);
        },
    );
}

/// `(handle i64, component i64, function i64, ptr i32, len i32) -> (how i32, bytes
/// i32, len i32, key i64)`: `calls.call-waiting` on a component target
/// [crossmod-1 W]. `how` is 0 when the function returned (its bytes), 1 when it
/// waits (the key its result comes on), 2 when it failed at once (its error's
/// bytes). `missing` and `unavailable` fail the run here.
pub const CALL_WAITING: &str = "patina.host.call_waiting";

impl Glue<'_> {
    /// [`CALL_WAITING`].
    pub fn call_waiting_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "call-waiting")?;
        let ret = self.types.result_of(&iface, "call-waiting")?;
        let (po, ok, err) = self.types.result_payload(&ret)?;
        let ok = ok.ok_or("calls.call-waiting has no outcome")?;
        let err = err.ok_or("calls.call-waiting has no error type")?;
        let (ovp, evp) = (
            self.types.variant_payload(&ok)?,
            self.types.variant_payload(&err)?,
        );
        let waiting = self.types.case(&ok, "waiting")?;
        let target = self.types.param_of(&iface, "call-waiting", "target")?;
        let component = self.types.case(&target, "component")?;
        let mut b = FnBuilder::new(
            CALL_WAITING,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(24), 8);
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
        // `missing` and `unavailable` fail the run here; `failed` is the callee's.
        self.refuse_read_but(
            &mut b,
            m,
            &ret,
            rp,
            "a call to another mod's function that waits",
            &["failed"],
        )?;
        let failed = b.load(MemTy::U8, l(rp), 0);
        let (how, bytes, len, key) = (
            b.local(ValTy::I32),
            b.local(ValTy::I32),
            b.local(ValTy::I32),
            b.local(ValTy::I64),
        );
        b.if_else(
            l(failed),
            |b| {
                let x = b.load(MemTy::I32, l(rp), po + evp);
                let n = b.load(MemTy::I32, l(rp), po + evp + 4);
                b.assign(how, Expr::Op(i32c(2)));
                b.assign(bytes, Expr::Op(l(x)));
                b.assign(len, Expr::Op(l(n)));
            },
            |b| {
                let case = b.load(MemTy::U8, l(rp), po);
                let is_waiting = b.bin32(BinOp::Eq, l(case), i32c(waiting as i32));
                b.if_else(
                    l(is_waiting),
                    |b| {
                        let k = b.load(MemTy::I64, l(rp), po + ovp);
                        b.assign(how, Expr::Op(i32c(1)));
                        b.assign(key, Expr::Op(l(k)));
                    },
                    |b| {
                        let x = b.load(MemTy::I32, l(rp), po + ovp);
                        let n = b.load(MemTy::I32, l(rp), po + ovp + 4);
                        b.assign(how, Expr::Op(i32c(0)));
                        b.assign(bytes, Expr::Op(l(x)));
                        b.assign(len, Expr::Op(l(n)));
                    },
                );
            },
        );
        b.ret(vec![l(how), l(bytes), l(len), l(key)]);
        Ok(b.finish())
    }

    /// `patina.remote_wait.<mod>::<Component>.<fn>(handle, id, params…) -> (waiting,
    /// key, results…)`: a dependency's function that waits, through the host's
    /// `call-waiting` [crossmod-1 W]. It answers at once (its result, or its
    /// failure's value) or with the key its result comes on.
    pub fn remote_wait_entry(&self, c: &ComponentSig, f: &FnSig) -> Result<Function, String> {
        let module = c
            .foreign
            .as_deref()
            .ok_or("a dependency's component without its mod")?;
        let module = self
            .key_namespaces
            .get(module)
            .map_or(module, String::as_str);
        let mut params = vec![ValTy::I64, ValTy::I64];
        for p in &f.params {
            params.extend(flat(p.ty));
        }
        let results = flat_result(f.ret, f.fails);
        let mut all = vec![ValTy::I32, ValTy::I64];
        all.extend(results.iter().copied());
        let mut b = FnBuilder::new(
            patina_ir::remote_wait_entry(&f.qualified),
            params.clone(),
            all,
        );
        let handle = b.param(0);
        let locals: Vec<Local> = (2..params.len()).map(|i| b.param(i)).collect();
        let mut texts = Vec::new();
        let mut fixed = 0;
        let mut k = 0;
        for p in &f.params {
            fixed += wire::sized(&mut b, p.ty, &locals, &mut k, &mut texts);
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
            CALL_WAITING,
            vec![
                l(handle),
                i64c(component_type(module, &c.name) as i64),
                i64c(function_id(&f.qualified) as i64),
                l(buf),
                l(len),
            ],
            &[ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        );
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        let waiting = b.bin32(BinOp::Eq, l(r[0]), i32c(1));
        let not_waiting = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(waiting));
        b.if_(l(not_waiting), |b| {
            // An answer at once: marked as a failure's when `how` is 2.
            let failed = b.bin32(BinOp::Eq, l(r[0]), i32c(2));
            let marked = b.bin32(BinOp::Or, l(r[2]), i32c(FAILED_BIT));
            let n = b.local(ValTy::I32);
            b.if_else(
                l(failed),
                |b| b.assign(n, Expr::Op(l(marked))),
                |b| b.assign(n, Expr::Op(l(r[2]))),
            );
            let p = b.set(ValTy::I32, Expr::Op(l(r[1])));
            decode_answer(b, f.ret, f.fails, p, n, &outs);
        });
        let mut back = vec![l(waiting), l(r[3])];
        back.extend(outs.into_iter().map(l));
        b.ret(back);
        Ok(b.finish())
    }

    /// `patina.remote_answer.<mod>::<Component>.<fn>(ptr, len) -> results…`: the result
    /// a waiting call's signal brought, a `CallResult` (`Returned { value }` or
    /// `Failed { value }`, the function's bytes either way) [crossmod-1 W].
    pub fn remote_answer_entry(&self, f: &FnSig) -> Function {
        let results = flat_result(f.ret, f.fails);
        let mut b = FnBuilder::new(
            patina_ir::remote_answer_entry(&f.qualified),
            vec![ValTy::I32, ValTy::I32],
            results.clone(),
        );
        let p = b.set(ValTy::I32, Expr::Op(l(b.param(0))));
        let tag = crate::codec::read_varint32(&mut b, p);
        let n = crate::codec::read_varint32(&mut b, p);
        let failed = b.bin32(BinOp::Eq, l(tag), i32c(1));
        let marked = b.bin32(BinOp::Or, l(n), i32c(FAILED_BIT));
        let len = b.local(ValTy::I32);
        b.if_else(
            l(failed),
            |b| b.assign(len, Expr::Op(l(marked))),
            |b| b.assign(len, Expr::Op(l(n))),
        );
        let outs: Vec<Local> = results.iter().map(|t| b.local(*t)).collect();
        decode_answer(&mut b, f.ret, f.fails, p, len, &outs);
        b.ret(outs.into_iter().map(l).collect());
        b.finish()
    }
}

/// `(task i64)`: `calls.wait-in`: the call another mod made continues in `task`
/// [crossmod-1 W]. A refusal fails the run, in the host's words.
pub const WAIT_IN: &str = "patina.host.wait_in";
/// `(failed i32, ptr i32, len i32)`: `calls.finish-waiting` for the task being
/// resumed, with the call's result (or its failure's) bytes; the task is then over,
/// so the task system doesn't `finish` it [crossmod-1 W].
pub const FINISH_WAITING: &str = "patina.host.finish_waiting";

impl Glue<'_> {
    /// An answer of type `result<_, string>` at `rp` that is an error fails the run
    /// here, saying `what` and the host's words.
    fn refuse_text(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &wit_parser::Type,
        rp: Local,
        what: &str,
    ) -> Result<(), String> {
        let (po, _, _) = self.types.result_payload(ret)?;
        let words = format!("{what}: ");
        let (wp, wl) = (m.data(words.as_bytes().to_vec()), words.len() as i32);
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let hp = b.load(MemTy::I32, l(rp), po);
            let hl = b.load(MemTy::I32, l(rp), po + 4);
            b.call_fn(
                crate::glue_ext::FAIL_JOINED,
                vec![Operand::Data(wp), i32c(wl), i32c(0), i32c(0), l(hp), l(hl)],
                &[],
            );
        });
        Ok(())
    }

    /// [`WAIT_IN`].
    pub fn wait_in_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "wait-in")?;
        let ret = self.types.result_of(&iface, "wait-in")?;
        let mut b = FnBuilder::new(WAIT_IN, vec![ValTy::I64], vec![]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(b.param(0)), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        self.refuse_text(
            &mut b,
            m,
            &ret,
            rp,
            "the call another mod made could not wait",
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`FINISH_WAITING`], reading the task from the task state at `state`.
    pub fn finish_waiting_fn(
        &self,
        m: &mut Module,
        state: patina_ir::GlobalId,
    ) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "finish-waiting")?;
        let ret = self.types.result_of(&iface, "finish-waiting")?;
        let mut b = FnBuilder::new(
            FINISH_WAITING,
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        let s = b.set(ValTy::I32, Expr::Op(Operand::Global(state)));
        let task = b.load(MemTy::I64, l(s), crate::event_waits::CURRENT_TASK);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(task), l(b.param(0)), l(b.param(1)), l(b.param(2)), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        self.refuse_text(
            &mut b,
            m,
            &ret,
            rp,
            "the call another mod made could not end",
        )?;
        b.store(MemTy::I32, l(s), crate::event_waits::ENDED, i32c(1));
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.waits.finish.<Component>.<fn>(ctx, handle, id, results…)`: the end of
    /// the task that answers another mod's call of `f`, with its result
    /// ([`patina_sema::waiting`]) [crossmod-1 W].
    pub fn finish_entry(&self, f: &FnSig) -> Function {
        let mut params = vec![ValTy::I32, ValTy::I64, ValTy::I64];
        params.extend(flat(f.ret));
        let mut b = FnBuilder::new(
            patina_sema::waiting::finish_entry(&f.qualified),
            params.clone(),
            vec![],
        );
        let r: Vec<Local> = (3..params.len()).map(|i| b.param(i)).collect();
        let reply = crate::offers::reply_bytes(&mut b, f.ret, &r);
        let mut args = vec![i32c(0)];
        args.extend(reply);
        b.call_fn(FINISH_WAITING, args, &[]);
        b.ret(vec![]);
        b.finish()
    }
}

impl Glue<'_> {
    /// [`patina_ir::MOD_LOADED`]: `calls.is-loaded`, whether the dependency with that
    /// id loaded, which `if mod` asks [crossmod-1 O, the engine's E2].
    pub fn mod_loaded_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:interop/calls@{}", self.resolved.version);
        let (call, sig) = self.import(m, &iface, "is-loaded")?;
        let mut b = FnBuilder::new(
            patina_ir::MOD_LOADED,
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let args = vec![l(b.param(0)), l(b.param(1))];
        self.checked_read(&sig, &args, &b)?;
        let loaded = b.local(ValTy::I32);
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![loaded],
        });
        b.ret(vec![l(loaded)]);
        Ok(b.finish())
    }
}
