//! The glue between Manifold and a Patina module, as PIR: the exports the engine
//! calls, the declared handler system that takes entity events and runs each in its
//! own nested run, and the lowering of host instructions (bindings and faults) onto
//! the host's imports through the canonical ABI.

use patina_host::schema::{Payload, Prim, Ty as STy};
use patina_host::{HostBundle, Value};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::{
    BinOp, Callee, Export, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
    runtime,
};
use patina_sema::{ComponentSig, Const, HandlerSig, Ty};
use patina_wasm::abi::{self, CoreSig, Types};
use wit_parser::Resolve;

use crate::bindings::{self, Resolved};
use crate::codec::{self, Skips, read_varint, read_varint32};
use crate::decls::{Part, type_id};

pub const SYSTEM_ENTITY: &str = "entity_events";
const FIND_PLAYER: &str = "patina.host.find_player";
const TELL: &str = "patina.host.player.tell";
const FAULT: &str = "patina.host.fault";
const POST: &str = "patina.rt.post";

pub struct Glue<'a> {
    pub bundle: &'a HostBundle,
    pub types: Types<'a>,
    pub resolved: &'a Resolved,
    pub mod_id: &'a str,
}

/// One component's handled `use`, ready to dispatch.
pub struct UseHandler<'a> {
    pub component: &'a ComponentSig,
    pub handler: &'a HandlerSig,
    pub parts: Vec<Part>,
    pub frame: FrameLayout,
    pub label: u32,
}

fn zero(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => i32c(0),
        ValTy::I64 => i64c(0),
    }
}

impl<'a> Glue<'a> {
    pub fn new(
        bundle: &'a HostBundle,
        resolve: &'a Resolve,
        resolved: &'a Resolved,
        mod_id: &'a str,
    ) -> Self {
        Glue {
            bundle,
            types: Types::new(resolve),
            resolved,
            mod_id,
        }
    }

    fn iface(&self, name: &str) -> String {
        format!("{name}@{}", self.resolved.version)
    }

    fn import(&self, m: &mut Module, iface: &str, func: &str) -> Result<(Callee, CoreSig), String> {
        let sig = abi::import_sig(self.types.resolve, iface, func)?;
        m.import(sig.import());
        Ok((
            Callee::Import {
                module: sig.module.clone(),
                name: sig.name.clone(),
            },
            sig,
        ))
    }

    /// Check a call's flattened arguments against the host's core signature: a
    /// changed host function is a build error naming it, never a broken module.
    fn checked(&self, sig: &CoreSig, args: &[Operand], b: &FnBuilder) -> Result<(), String> {
        if args.len() != sig.params.len() {
            return Err(format!(
                "the host's {}#{} takes {} core values; this compiler passes {} (update the Manifold backend)",
                sig.module,
                sig.name,
                sig.params.len(),
                args.len()
            ));
        }
        for (a, want) in args.iter().zip(&sig.params) {
            let have = match a {
                Operand::Local(x) => b.f.ty_of(*x),
                Operand::I64(_) => ValTy::I64,
                _ => ValTy::I32,
            };
            if have != *want {
                return Err(format!(
                    "{}#{}: a {have:?} where the host takes {want:?}",
                    sig.module, sig.name
                ));
            }
        }
        Ok(())
    }

    fn alloc(b: &mut FnBuilder, size: u32, align: i32) -> Local {
        b.call_fn(
            runtime::ALLOC,
            vec![i32c(size as i32), i32c(align)],
            &[ValTy::I32],
        )[0]
    }

    // ---- bindings and faults -----------------------------------------------------------

    /// `patina.host.player.tell(peer, hi, lo, text, len)`: one chat line for one player.
    fn tell(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = (&self.resolved.tell.0, &self.resolved.tell.1);
        let (callee, sig) = self.import(m, iface, func)?;
        // The message's bytes before its text: a `LocalizedText` with the verbatim key
        // and one `text` argument, encoded with an empty text and the length cut off.
        let mut prefix = patina_host::value::encode(
            &self.bundle.schemas,
            &STy::Ref(self.resolved.text_type.clone()),
            &Value::record([
                ("key", Value::str(self.resolved.plain_key.clone())),
                (
                    "args",
                    Value::list([Value::Tuple(vec![
                        Value::str("text"),
                        Value::variant("Str", Value::str("")),
                    ])]),
                ),
            ]),
        )?;
        prefix.pop();
        let prefix_len = prefix.len() as i32;
        let prefix = m.data(prefix);
        let to = self.types.param_of(iface, func, "to")?;
        let player_case = self.types.case(&to, "player")?;
        let ret = self.types.result_of(iface, func)?;
        let ret_size = self.types.size(&ret);

        let mut b = FnBuilder::new(
            TELL,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (hi, lo, ptr, len) = (b.param(1), b.param(2), b.param(3), b.param(4));
        let size = b.bin32(BinOp::Add, l(len), i32c(prefix_len + 5));
        let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(1)], &[ValTy::I32])[0];
        b.emit(Inst::Copy {
            dst: l(buf),
            src: Operand::Data(prefix),
            len: i32c(prefix_len),
        });
        let p = b.bin32(BinOp::Add, l(buf), i32c(prefix_len));
        let len64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
        let p = b.call_fn(codec::VARINT_WRITE, vec![l(p), l(len64)], &[ValTy::I32])[0];
        b.emit(Inst::Copy {
            dst: l(p),
            src: l(ptr),
            len: l(len),
        });
        let end = b.bin32(BinOp::Add, l(p), l(len));
        let n = b.bin32(BinOp::Sub, l(end), l(buf));
        let rp = Self::alloc(&mut b, ret_size.max(4), 8);
        // to: player(id), text, style: none, lifetime: none, the return area.
        let mut args = vec![i32c(player_case as i32), l(hi), l(lo), l(buf), l(n)];
        let rest = sig.params.len().saturating_sub(args.len() + 1);
        args.extend(
            sig.params[args.len()..args.len() + rest]
                .iter()
                .map(|t| zero(*t)),
        );
        args.push(l(rp));
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `patina.host.fault(reason, len, site, subject)`: say why the run is about to
    /// fail, so the problem carries the reason, the line and the entity.
    fn fault(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.iface("manifold:core/diagnostics");
        let (callee, sig) = self.import(m, &iface, "failing")?;
        let at = self.types.param_of(&iface, "failing", "at")?;
        let mapped = self.types.case(&at, "mapped")?;
        let mut b = FnBuilder::new(
            FAULT,
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
            vec![],
        );
        // reason; at: mapped(site); subject: some(id).
        let mut args = vec![
            l(b.param(0)),
            l(b.param(1)),
            i32c(mapped as i32),
            l(b.param(2)),
        ];
        let fill = sig.params.len().saturating_sub(args.len() + 2);
        args.extend(
            sig.params[args.len()..args.len() + fill]
                .iter()
                .map(|t| zero(*t)),
        );
        args.push(i32c(1));
        args.push(l(b.param(3)));
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `find_player(body) -> (found, peer, hi, lo)`: the connected player whose body
    /// is `body`.
    fn find_player(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.iface("manifold:entity/entity");
        let (callee, sig) = self.import(m, &iface, "players")?;
        let ret = self.types.result_of(&iface, "players")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let list = ok.ok_or("players returns no list")?;
        let entry = self.types.list_element(&list)?;
        let entry_size = self.types.size(&entry);
        let (player_off, player_ref) = self.types.field(&entry, "player")?;
        let (peer_off, _) = self.types.field(&player_ref, "peer")?;
        let (id_off, player_id) = self.types.field(&player_ref, "id")?;
        let (hi_off, _) = self.types.field(&player_id, "high")?;
        let (lo_off, _) = self.types.field(&player_id, "low")?;
        let (body_off, body) = self.types.field(&entry, "body")?;
        let (body_po, entity_ref) = self.types.option_payload(&body)?;
        let (entity_off, _) = self.types.field(&entity_ref, "entity")?;

        let mut b = FnBuilder::new(
            FIND_PLAYER,
            vec![ValTy::I64],
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let user = b.param(0);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        let args = vec![l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let disc = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(disc), |b| b.ret(vec![i32c(0), i64c(0), i64c(0), i64c(0)]));
        let ptr = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            let has_body = b.load(MemTy::U8, l(e), body_off);
            b.if_(l(has_body), |b| {
                let ent = b.load(MemTy::I64, l(e), body_off + body_po + entity_off);
                let same = b.bin64(BinOp::Eq, l(ent), l(user));
                b.if_(l(same), |b| {
                    let peer = b.load(MemTy::I64, l(e), player_off + peer_off);
                    let hi = b.load(MemTy::I64, l(e), player_off + id_off + hi_off);
                    let lo = b.load(MemTy::I64, l(e), player_off + id_off + lo_off);
                    b.ret(vec![i32c(1), l(peer), l(hi), l(lo)]);
                });
            });
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![i32c(0), i64c(0), i64c(0), i64c(0)]);
        Ok(b.finish())
    }

    /// Rewrite the host instructions of the module's functions into calls.
    pub fn lower_host(&self, m: &mut Module) -> Result<(), String> {
        let mut needed = (false, false);
        let mut functions = std::mem::take(&mut m.functions);
        for f in &mut functions {
            let body = std::mem::take(&mut f.body);
            f.body = rewrite(body, m, &mut needed)?;
        }
        m.functions = functions;
        if needed.0 {
            let tell = self.tell(m)?;
            m.functions.push(tell);
        }
        if needed.1 {
            let fault = self.fault(m)?;
            m.functions.push(fault);
        }
        Ok(())
    }

    // ---- the handler system ------------------------------------------------------------

    /// `patina.sys.entity(bundle)`: the declared handler system for entity events
    /// (script-host-access §1.1, as built). The engine fills its inbox with
    /// `HostEvent::Entity` records of the kinds the declarations name; each record is
    /// handled in its own nested run and marked handled there, so a run that fails
    /// undoes only its record, which the engine drops (a strike), and delivers the
    /// records after it again.
    pub fn entity_system(
        &self,
        m: &mut Module,
        handlers: &[UseHandler<'_>],
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let host_events = format!("manifold:core/host-events@{v}");
        let journal = format!("manifold:core/journal@{v}");
        let (take, take_sig) = self.import(m, &host_events, "take-events")?;
        let (handled, handled_sig) = self.import(m, &host_events, "handled")?;
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;

        let mut b = FnBuilder::new("patina.sys.entity", vec![ValTy::I32], vec![]);
        let handle = b.param(0);

        // The records waiting for this system.
        let te = Self::alloc(&mut b, 8, 4);
        let args = vec![l(te)];
        self.checked(&take_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: take,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        self.checked(&handled_sig, &[i32c(1)], &b)?;

        let schemas = &self.bundle.schemas;
        let record = schemas.fields("HostEventRecord")?.to_vec();
        let interacted = schemas.variant("EntityEvent", "Interacted")?.clone();
        let Payload::Struct(fields) = &interacted.payload else {
            return Err("`EntityEvent::Interacted` carries no fields".into());
        };
        let fields = fields.clone();
        let mut skips = Skips::new(schemas);
        let mut failure: Result<(), String> = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.call(begin.clone(), vec![], &[ValTy::I32]);
            for f in &record {
                if f.name != "event" {
                    skips.skip(b, &f.ty, p);
                    continue;
                }
                let at = b.set(ValTy::I32, Expr::Op(l(p)));
                let d = read_varint32(b, p);
                let is_entity = b.bin32(
                    BinOp::Eq,
                    l(d),
                    i32c(self.resolved.entity_record_variant as i32),
                );
                b.if_else(
                    l(is_entity),
                    |b| {
                        // `Entity { event }`: the bytes are a postcard `EntityEvent`.
                        let n = read_varint32(b, p);
                        let end = b.bin32(BinOp::Add, l(p), l(n));
                        let ed = read_varint32(b, p);
                        let is = b.bin32(
                            BinOp::Eq,
                            l(ed),
                            i32c(self.resolved.interacted_variant as i32),
                        );
                        b.if_(l(is), |b| {
                            if let Err(e) =
                                self.interacted(b, &fields, p, handle, handlers, &mut skips)
                            {
                                failure = Err(e);
                            }
                        });
                        b.assign(p, Expr::Op(l(end)));
                    },
                    |b| {
                        let r =
                            b.call_fn(&codec::skip_name("HostEvent"), vec![l(at)], &[ValTy::I32]);
                        b.assign(p, Expr::Op(l(r[0])));
                    },
                );
                skips.wanted.insert("HostEvent".into());
            }
            b.emit(Inst::Call {
                callee: handled.clone(),
                args: vec![i32c(1)],
                results: vec![],
            });
            b.call(commit.clone(), vec![], &[ValTy::I32]);
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        for f in skips.finish()? {
            m.functions.push(f);
        }
        Ok(b.finish())
    }

    /// Read an `Interacted` event's fields and dispatch a use.
    fn interacted(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        handlers: &[UseHandler<'_>],
        skips: &mut Skips<'_>,
    ) -> Result<(), String> {
        let mut target = None;
        let mut user = None;
        let mut kind = None;
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("target" | "user", STy::Ref(r)) => {
                    let ref_fields = self.bundle.schemas.fields(r)?;
                    let mut pair = (None, None);
                    for rf in ref_fields {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    let pair = (
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    );
                    if f.name == "target" {
                        target = Some(pair);
                    } else {
                        user = Some(pair);
                    }
                }
                ("kind", STy::Ref(_)) => kind = Some(read_varint32(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(target), Some(user), Some(kind)) = (target, user, kind) else {
            return Err("`EntityEvent::Interacted` lacks its target, user or kind".into());
        };
        let used = b.set(ValTy::I32, Expr::Op(i32c(0)));
        for k in &self.resolved.use_kinds {
            let is = b.bin32(BinOp::Eq, l(kind), i32c(*k as i32));
            b.assign(used, Expr::Bin(BinOp::Or, ValTy::I32, l(used), l(is)));
        }
        b.if_(l(used), |b| {
            for h in handlers {
                b.call_fn(
                    &dispatch_name(h),
                    vec![l(handle), l(target.0), l(target.1), l(user.0), l(user.1)],
                    &[],
                );
            }
        });
        Ok(())
    }

    /// `patina.dispatch.<Component>.<event>(bundle, target, target_id, user, user_id)`:
    /// one use of one component, in its own nested run.
    pub fn dispatch(&self, m: &mut Module, h: &UseHandler<'_>) -> Result<Function, String> {
        let v = &self.resolved.version;
        let bundle_if = format!("manifold:ecs/resource-bundle@{v}");
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let (read_c, read_sig) = self.import(
            m,
            &bundle_if,
            "[method]resource-bundle-handle.read-entity-component",
        )?;
        let (write_c, write_sig) = self.import(
            m,
            &bundle_if,
            "[method]resource-bundle-handle.write-entity-component",
        )?;
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;
        let opt = self.types.result_of(
            &bundle_if,
            "[method]resource-bundle-handle.read-entity-component",
        )?;
        let (opt_po, _) = self.types.option_payload(&opt)?;
        let opt_size = self.types.size(&opt).max(4);

        let mut b = FnBuilder::new(
            dispatch_name(h),
            vec![ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64],
            vec![],
        );
        let (handle, target, target_id, user, user_id) =
            (b.param(0), b.param(1), b.param(2), b.param(3), b.param(4));

        // The component's parts on the target: no base part, not ours.
        let mut reads = Vec::new();
        for part in &h.parts {
            let r = Self::alloc(&mut b, opt_size, 8);
            let args = vec![
                l(handle),
                l(target),
                i64c(type_id(&part.key(self.mod_id)) as i64),
                l(r),
            ];
            self.checked(&read_sig, &args, &b)?;
            b.emit(Inst::Call {
                callee: read_c.clone(),
                args,
                results: vec![],
            });
            reads.push(r);
        }
        let present = b.load(MemTy::U8, l(reads[0]), 0);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(present));
        b.if_(l(absent), |b| b.ret(vec![]));

        // The handler's parameters: the user, as an entity or as a player.
        let mut args = vec![];
        if let Some(param) = h.handler.params.first() {
            match param.ty {
                Ty::Player => {
                    let r = b.call_fn(
                        FIND_PLAYER,
                        vec![l(user)],
                        &[ValTy::I32, ValTy::I64, ValTy::I64, ValTy::I64],
                    );
                    let not = b.un(UnOp::Eqz, ValTy::I32, l(r[0]));
                    // `by: Player`: the handler runs only for players [D21].
                    b.if_(l(not), |b| b.ret(vec![]));
                    args.extend([l(r[1]), l(r[2]), l(r[3])]);
                }
                _ => args.extend([l(user), l(user_id)]),
            }
        }

        b.call(begin, vec![], &[ValTy::I32]);
        b.emit(Inst::Call {
            callee: enter,
            args: vec![i32c(h.label as i32), i64c(0)],
            results: vec![],
        });
        let frame = Self::alloc(&mut b, h.frame.size.max(8), 8);
        for (i, var) in h.component.vars.iter().enumerate() {
            let off = h.frame.slots[i].offset;
            match &var.init {
                Const::Int(n) => b.store(MemTy::I64, l(frame), off, i64c(*n)),
                Const::Bool(x) => b.store(MemTy::I32, l(frame), off, i32c(i32::from(*x))),
                Const::Str(s) => {
                    let d = m.data(s.as_bytes().to_vec());
                    b.store(MemTy::I32, l(frame), off, Operand::Data(d));
                    b.store(MemTy::I32, l(frame), off + 4, i32c(s.len() as i32));
                }
            }
        }
        let mut olds = Vec::new();
        for (part, r) in h.parts.iter().zip(&reads) {
            if part.vars.is_empty() {
                olds.push(None);
                continue;
            }
            let has = b.load(MemTy::U8, l(*r), 0);
            let ptr = b.load(MemTy::I32, l(*r), opt_po);
            let len = b.load(MemTy::I32, l(*r), opt_po + 4);
            b.if_(l(has), |b| {
                b.call_fn(
                    &decode_name(self.mod_id, part),
                    vec![l(ptr), l(len), l(frame)],
                    &[],
                );
            });
            olds.push(Some((has, ptr, len)));
        }
        let mut call_args = vec![l(frame), l(target), l(target_id)];
        call_args.extend(args);
        b.call_fn(&h.handler.qualified, call_args, &[]);
        for (part, old) in h.parts.iter().zip(&olds) {
            let Some((has, ptr, len)) = old else { continue };
            let enc = b.call_fn(
                &encode_name(self.mod_id, part),
                vec![l(frame)],
                &[ValTy::I32, ValTy::I32],
            );
            let same = b.call_fn(
                runtime::STR_EQ,
                vec![l(*ptr), l(*len), l(enc[0]), l(enc[1])],
                &[ValTy::I32],
            );
            let unchanged = b.bin32(BinOp::And, l(*has), l(same[0]));
            let changed = b.un(UnOp::Eqz, ValTy::I32, l(unchanged));
            let args = vec![
                l(handle),
                l(target),
                i64c(type_id(&part.key(self.mod_id)) as i64),
                l(enc[0]),
                l(enc[1]),
            ];
            self.checked(&write_sig, &args, &b)?;
            b.if_(l(changed), |b| {
                b.emit(Inst::Call {
                    callee: write_c.clone(),
                    args,
                    results: vec![],
                });
            });
        }
        b.emit(Inst::Call {
            callee: leave,
            args: vec![i64c(0)],
            results: vec![],
        });
        b.call(commit, vec![], &[ValTy::I32]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    // ---- exports -------------------------------------------------------------------------

    /// The engine's entry points: `declarations`, `start`, `run-system`, and a
    /// post-return for each that drops the call's heap.
    pub fn exports(
        &self,
        m: &mut Module,
        declarations: Vec<u8>,
        systems: &[&str],
    ) -> Result<(), String> {
        let v = &self.resolved.version;
        let lifecycle = format!("manifold:core/plugin-lifecycle@{v}");
        let systems_if = format!("manifold:ecs/plugin-systems@{v}");
        let decl_len = declarations.len() as i32;
        let decl = m.data(declarations);

        let sig = abi::export_sig(self.types.resolve, &lifecycle, "declarations")?;
        let mut b = FnBuilder::new(
            "patina.export.declarations",
            sig.params.clone(),
            sig.results.clone(),
        );
        let rp = Self::alloc(&mut b, 8, 4);
        b.store(MemTy::I32, l(rp), 0, Operand::Data(decl));
        b.store(MemTy::I32, l(rp), 4, i32c(decl_len));
        b.ret(vec![l(rp)]);
        let mut fns = vec![(sig.module.clone(), b.finish())];

        let sig = abi::export_sig(self.types.resolve, &lifecycle, "start")?;
        let ret = self.types.result_of(&lifecycle, "start")?;
        let mut b = FnBuilder::new(
            "patina.export.start",
            sig.params.clone(),
            sig.results.clone(),
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        b.store(MemTy::U8, l(rp), 0, i32c(0));
        b.ret(vec![l(rp)]);
        fns.push((sig.module.clone(), b.finish()));

        let sig = abi::export_sig(self.types.resolve, &systems_if, "run-system")?;
        let ret = self.types.result_of(&systems_if, "run-system")?;
        let mut b = FnBuilder::new(
            "patina.export.run_system",
            sig.params.clone(),
            sig.results.clone(),
        );
        let (id, handle) = (b.param(0), b.param(1));
        for (k, name) in systems.iter().enumerate() {
            let is = b.bin32(BinOp::Eq, l(id), i32c(k as i32));
            b.if_(l(is), |b| {
                b.call_fn(name, vec![l(handle)], &[]);
            });
        }
        // The bundle is lent for the call: the guest gives the borrow back before it
        // returns, as the canonical ABI requires.
        let bundle_if = format!("manifold:ecs/resource-bundle@{v}");
        let drop = patina_ir::Import {
            module: bundle_if.clone(),
            name: "[resource-drop]resource-bundle-handle".into(),
            params: vec![ValTy::I32],
            results: vec![],
        };
        m.import(drop.clone());
        b.emit(Inst::Call {
            callee: Callee::Import {
                module: drop.module,
                name: drop.name,
            },
            args: vec![l(handle)],
            results: vec![],
        });
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        b.store(MemTy::U8, l(rp), 0, i32c(0));
        b.ret(vec![l(rp)]);
        fns.push((sig.module.clone(), b.finish()));

        let mut post = FnBuilder::new(POST, vec![ValTy::I32], vec![]);
        post.call_fn(runtime::RESET, vec![], &[]);
        post.ret(vec![]);
        m.functions.push(post.finish());

        for (name, f) in fns {
            m.exports.push(Export {
                name: name.clone(),
                func: f.name.clone(),
            });
            m.exports.push(Export {
                name: format!("cabi_post_{name}"),
                func: POST.into(),
            });
            m.functions.push(f);
        }
        m.exports.push(Export {
            name: runtime::REALLOC.into(),
            func: runtime::REALLOC.into(),
        });
        Ok(())
    }

    pub fn find_player_fn(&self, m: &mut Module) -> Result<Function, String> {
        self.find_player(m)
    }
}

pub fn dispatch_name(h: &UseHandler<'_>) -> String {
    format!("patina.dispatch.{}", h.handler.qualified)
}

pub fn decode_name(mod_id: &str, part: &Part) -> String {
    format!("patina.part.decode.{}", part.key(mod_id))
}

pub fn encode_name(mod_id: &str, part: &Part) -> String {
    format!("patina.part.encode.{}", part.key(mod_id))
}

/// Host instructions to calls: bindings to their glue, faults to `failing` then a trap.
fn rewrite(
    body: Vec<Inst>,
    m: &mut Module,
    needed: &mut (bool, bool),
) -> Result<Vec<Inst>, String> {
    let mut out = Vec::with_capacity(body.len());
    for i in body {
        match i {
            Inst::HostCall {
                binding,
                args,
                results,
            } => {
                if binding == bindings::PLAYER_TELL {
                    needed.0 = true;
                    out.push(Inst::Call {
                        callee: Callee::Func(TELL.into()),
                        args,
                        results,
                    });
                } else {
                    return Err(format!("binding {} has no lowering", binding.0));
                }
            }
            Inst::Fault {
                site,
                reason,
                subject,
            } => {
                needed.1 = true;
                let len = reason.len() as i32;
                let d = m.data(reason.into_bytes());
                out.push(Inst::Call {
                    callee: Callee::Func(FAULT.into()),
                    args: vec![
                        Operand::Data(d),
                        i32c(len),
                        i32c(site as i32),
                        subject.unwrap_or(i64c(0)),
                    ],
                    results: vec![],
                });
                out.push(Inst::Trap);
            }
            Inst::Block(b) => out.push(Inst::Block(rewrite(b, m, needed)?)),
            Inst::Loop(b) => out.push(Inst::Loop(rewrite(b, m, needed)?)),
            Inst::If {
                cond,
                then,
                otherwise,
            } => out.push(Inst::If {
                cond,
                then: rewrite(then, m, needed)?,
                otherwise: rewrite(otherwise, m, needed)?,
            }),
            other => out.push(other),
        }
    }
    Ok(out)
}
