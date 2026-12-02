//! Motions on Manifold (P4; the predict-motion and script-host-predicted engine
//! specs, as built). A motion is a struct offering the prelude's `Motion` trait; the
//! engine runs its `step` every movement step, on the server and in the owner's
//! prediction (replays too), as a guest motion kind: a function of the mod's it
//! calls through `plugin-calls` in its compute-only mode with a postcard
//! `MotionStepCall`, and which answers a postcard `MotionStepAnswer`.
//!
//! - **Kinds.** Each struct offering `Motion` is a kind `<mod>:<struct_in_snake>`
//!   (`ScriptDecls.motion_kinds`), its step function the id of
//!   `<mod>::<Struct>.step`. The struct is its parameters: `start(m)` sends the
//!   struct's fields as postcard (the lowering writes them, [`crate::codec`]'s cell
//!   decoder reads them back here), at most 64 bytes.
//! - **Steps.** The entry decodes the call into the struct, a `Body` and a
//!   `StepInput`, calls the struct's `step` (a plain static call: the type is known)
//!   and turns its `Step` into the answer: `.keep(v)` is `Keep([f32; 3])`, `.end(why)`
//!   `End(case)`, which the engine reports as its own reason `8 + case`; an `on
//!   entity.motion.ended(why:)` reads either back as the same `MotionEnd` case.
//! - **Starting** (`entity.motion.start(m, until:)`): `motion.start` with the kind
//!   and the bytes; `until: .released(@a)` is `motion.start-until-released` with the
//!   action's key, `.after(t)` a step limit of `t` at the session's rate.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Module, Operand, UnOp, ValTy};
use patina_sema::Ty;

use crate::codec::{decode_cells, read_varint, read_varint32};
use crate::decls::{snake, type_id};
use crate::glue::Glue;

pub const MOTION_START: &str = "patina.host.motion.start";
pub const MOTION_STOP: &str = "patina.host.motion.stop";
pub const MAKE_NOISE: &str = "patina.host.make_noise";

/// The engine's reason codes for its own ends; a motion's own is `8 + n`.
pub const OWN_REASONS: u16 = 8;

/// The engine feature whose step calls carry the player's input [P4, revised].
pub const STEP_INPUT_FEATURE: &str = "motion_step_input";

/// The bytes of the player's input after `gravity` in a step call.
const INPUT_BYTES: u32 = 4 + 12 + 12 + 4;

/// `StepInput`'s fields that come from the player's input: the last flat values of
/// a step's parameters (`move` and `look` three each, `rise`, four buttons).
pub const INPUT_FLAT: usize = 3 + 3 + 1 + 4;

/// Whether a step reads the player's input: any of its last [`INPUT_FLAT`]
/// parameters is read anywhere in its body.
pub fn reads_input(step: &patina_ir::Function) -> bool {
    let n = step.params.len();
    let Some(first) = n.checked_sub(INPUT_FLAT) else {
        return false;
    };
    let mut found = false;
    crate::each_inst(&step.body, &mut |i| {
        patina_ir::opt::operands(i, &mut |o| {
            if let Operand::Local(x) = o {
                let x = x.0 as usize;
                found |= x >= first && x < n;
            }
        });
    });
    found
}

/// A struct offering `Motion`, ready to link.
pub struct Kind {
    /// The struct's name: `Pull`.
    pub name: String,
    pub ty: Ty,
    /// Its `step`'s qualified name: `Pull.step`.
    pub step: String,
}

impl Kind {
    /// The kind's name in the mod (`pull`); its key is `<mod>:pull`.
    pub fn local(&self) -> String {
        snake(&self.name)
    }

    /// The step's name as the engine knows it: `<mod>::Pull.step`.
    pub fn function_name(&self, mod_id: &str) -> String {
        format!("{mod_id}::{}", self.step)
    }

    pub fn function_id(&self, mod_id: &str) -> u64 {
        type_id(&self.function_name(mod_id))
    }

    pub fn entry_name(&self) -> String {
        format!("patina.motion.{}", self.name)
    }
}

impl Glue<'_> {
    /// `patina.motion.<Struct>(args, len) -> (answer, len)`: one step (module docs).
    pub fn motion_entry(&self, m: &mut Module, k: &Kind) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            k.entry_name(),
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (args, len) = (b.param(0), b.param(1));
        let end = b.bin32(BinOp::Add, l(args), l(len));
        let p = b.set(ValTy::I32, Expr::Op(l(args)));
        // MotionStepCall { params, position [f64; 3], velocity [f32; 3], on_ground,
        // yaw, pitch, move_axis [f32; 2], look [f32; 2], tick, step, dt, gravity }.
        let n = read_varint32(&mut b, p);
        let params = b.set(ValTy::I32, Expr::Op(l(p)));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
        let mut body: Vec<Operand> = Vec::new();
        for k in 0..3u32 {
            body.push(l(b.load(MemTy::F64, l(p), 8 * k)));
        }
        for k in 0..3u32 {
            let bits = b.load(MemTy::I32, l(p), 24 + 4 * k);
            body.push(l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits))));
        }
        body.push(l(b.load(MemTy::U8, l(p), 36)));
        // on_ground, yaw, pitch, move_axis, look: 1 + 4 + 4 + 8 + 8.
        b.assign(
            p,
            Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(36 + 1 + 4 + 4 + 8 + 8)),
        );
        read_varint(&mut b, p);
        let step = read_varint(&mut b, p);
        // The step's length; an engine from before it sends none (a 40 Hz tick).
        let dt = b.set(ValTy::F64, Expr::Op(Operand::F64(0.025f64.to_bits())));
        let after = b.bin32(BinOp::Add, l(p), i32c(4));
        let has = b.bin32(BinOp::GeU, l(end), l(after));
        b.if_(l(has), |b| {
            let bits = b.load(MemTy::I32, l(p), 0);
            let v = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
            b.assign(dt, Expr::Op(l(v)));
        });
        // The body's gravity, m/s² downward, after `dt`: while a motion runs the
        // engine suspends gravity, so a motion that arcs falls by it itself; an
        // engine from before it sends none (no fall) [base-lib-1 E1; base-lib-4].
        let gravity = b.set(ValTy::F64, Expr::Op(Operand::F64(0f64.to_bits())));
        let after_g = b.bin32(BinOp::Add, l(p), i32c(8));
        let has_g = b.bin32(BinOp::GeU, l(end), l(after_g));
        b.if_(l(has_g), |b| {
            let bits = b.load(MemTy::I32, l(p), 4);
            let v = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
            b.assign(gravity, Expr::Op(l(v)));
        });
        // The player's input, after `gravity` (engine feature `motion_step_input`,
        // P4 revised): move_up f32, wish [f32; 3], aim [f32; 3], then jump,
        // jump_held, sprint and sneak, a byte each. An engine from before it sends
        // none: no keys, no buttons and no look (the build refuses a step that
        // reads them against such an engine, [`STEP_INPUT_FEATURE`]).
        let floats: Vec<_> = (0..7)
            .map(|_| b.set(ValTy::F64, Expr::Op(Operand::F64(0f64.to_bits()))))
            .collect();
        let buttons: Vec<_> = (0..4)
            .map(|_| b.set(ValTy::I32, Expr::Op(i32c(0))))
            .collect();
        let after_i = b.bin32(BinOp::Add, l(p), i32c(8 + INPUT_BYTES as i32));
        let has_i = b.bin32(BinOp::GeU, l(end), l(after_i));
        b.if_(l(has_i), |b| {
            // In the struct's order: move (wish), look (aim), rise (move_up).
            for (slot, at) in [12u32, 16, 20, 24, 28, 32, 8].into_iter().enumerate() {
                let bits = b.load(MemTy::I32, l(p), at);
                let v = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
                b.assign(floats[slot], Expr::Op(l(v)));
            }
            for (k, button) in buttons.iter().enumerate() {
                let v = b.load(MemTy::U8, l(p), 36 + k as u32);
                b.assign(*button, Expr::Op(l(v)));
            }
        });
        // The struct: its fields from the start's bytes, through a scratch frame.
        let cells = patina_ir::frame::cells(k.ty).max(1);
        let scratch = Self::alloc(&mut b, cells * patina_ir::frame::SLOT, 8);
        let mut at = 0;
        decode_cells(&mut b, k.ty, params, scratch, 0, &mut at);
        let mut call_args = vec![i32c(0), i64c(0), i64c(0)];
        for (j, t) in patina_ir::lower::flat(k.ty).into_iter().enumerate() {
            let mem = match t {
                ValTy::I32 => MemTy::I32,
                ValTy::I64 => MemTy::I64,
                _ => MemTy::F64,
            };
            let v = b.load(mem, l(scratch), patina_ir::frame::SLOT * j as u32);
            call_args.push(l(v));
        }
        call_args.extend(body);
        call_args.push(l(dt));
        call_args.push(l(step));
        call_args.push(l(gravity));
        call_args.extend(floats.iter().map(|v| l(*v)));
        call_args.extend(buttons.iter().map(|v| l(*v)));
        // Step: its case, `keep`'s velocity, `end`'s reason.
        let r = b.call_fn(
            &k.step,
            call_args,
            &[ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::I32],
        );
        let out = Self::alloc(&mut b, 16, 4);
        let out_len = b.set(ValTy::I32, Expr::Op(i32c(2)));
        let keep = b.bin32(BinOp::Eq, l(r[0]), i32c(0));
        b.if_else(
            l(keep),
            |b| {
                b.store(MemTy::U8, l(out), 0, i32c(0));
                for k in 0..3u32 {
                    let f = b.un(UnOp::F64ToF32Bits, ValTy::F64, l(r[1 + k as usize]));
                    b.store(MemTy::I32, l(out), 1 + 4 * k, l(f));
                }
                b.assign(out_len, Expr::Op(i32c(13)));
            },
            |b| {
                b.store(MemTy::U8, l(out), 0, i32c(1));
                b.store(MemTy::U8, l(out), 1, l(r[4]));
            },
        );
        let _ = m;
        b.ret(vec![l(out), l(out_len)]);
        Ok(b.finish())
    }

    /// `motion.start(handle, id, name, len, bytes, len, until, action, len, secs)`:
    /// start the kind `<mod>:<name>` with the struct's bytes, ended as `until` says
    /// (module docs). A start the host refuses fails the run.
    pub fn motion_start_fn(
        &self,
        m: &mut Module,
        start: &(String, String),
        released: &(String, String),
        rate: &(String, String),
    ) -> Result<Function, String> {
        let (start_c, start_sig) = self.import(m, &start.0, &start.1)?;
        let (rel_c, rel_sig) = self.import(m, &released.0, &released.1)?;
        let (rate_c, _) = self.import(m, &rate.0, &rate.1)?;
        let prefix = format!("{}:", self.mod_id);
        let d = m.data(prefix.as_bytes().to_vec());
        let pn = prefix.len() as i32;
        let mut b = FnBuilder::new(
            MOTION_START,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::F64,
            ],
            vec![],
        );
        let handle = b.param(0);
        let (name, name_len) = (b.param(2), b.param(3));
        let (bytes, bytes_len) = (b.param(4), b.param(5));
        let (until, action, action_len, secs) = (b.param(6), b.param(7), b.param(8), b.param(9));
        let total = b.bin32(BinOp::Add, l(name_len), i32c(pn));
        let key = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(total), i32c(1)],
            &[ValTy::I32],
        )[0];
        b.emit(Inst::Copy {
            dst: l(key),
            src: Operand::Data(d),
            len: i32c(pn),
        });
        let rest = b.bin32(BinOp::Add, l(key), i32c(pn));
        b.emit(Inst::Copy {
            dst: l(rest),
            src: l(name),
            len: l(name_len),
        });
        // `.after(t)`: the steps in `t` at the session's rate, at least one.
        let steps = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let after = b.bin32(BinOp::Eq, l(until), i32c(2));
        b.if_(l(after), |b| {
            let hz = b.call(rate_c.clone(), vec![], &[ValTy::I32]);
            let n = crate::glue::ticks(
                b,
                l(secs),
                l(hz[0]),
                crate::glue::Round::Up,
                1,
                i64::from(i32::MAX),
            );
            let n32 = b.un(UnOp::Wrap, ValTy::I64, l(n));
            b.assign(steps, Expr::Op(l(n32)));
        });
        // Both ways of starting answer alike: nothing, or why not.
        let ret = self.types.result_of(&start.0, &start.1)?;
        let rel_ret = self.types.result_of(&released.0, &released.1)?;
        let rp = Self::alloc(
            &mut b,
            self.types.size(&ret).max(self.types.size(&rel_ret)).max(16),
            8,
        );
        let sargs = vec![
            l(handle),
            l(key),
            l(total),
            l(bytes),
            l(bytes_len),
            l(steps),
            l(rp),
        ];
        self.checked_read(&start_sig, &sargs, &b)?;
        let rargs = vec![
            l(handle),
            l(key),
            l(total),
            l(bytes),
            l(bytes_len),
            l(steps),
            l(action),
            l(action_len),
            l(rp),
        ];
        self.checked_read(&rel_sig, &rargs, &b)?;
        let released_case = b.bin32(BinOp::Eq, l(until), i32c(1));
        b.if_else(
            l(released_case),
            |b| {
                b.emit(Inst::Call {
                    callee: rel_c.clone(),
                    args: rargs.clone(),
                    results: vec![],
                })
            },
            |b| {
                b.emit(Inst::Call {
                    callee: start_c.clone(),
                    args: sargs.clone(),
                    results: vec![],
                })
            },
        );
        // A refusal says which: an unknown kind, an action the session does not
        // declare, a body no player controls.
        let mut refusal = Ok(());
        b.if_else(
            l(released_case),
            |b| {
                refusal = self.refuse_unless_ok(b, m, &rel_ret, rp, "the motion did not start");
            },
            |_| {},
        );
        refusal?;
        let plain = b.un(UnOp::Eqz, ValTy::I32, l(released_case));
        let mut refusal = Ok(());
        b.if_(l(plain), |b| {
            refusal = self.refuse_unless_ok(b, m, &ret, rp, "the motion did not start");
        });
        refusal?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `motion.stop(handle, id)`.
    pub fn motion_stop_fn(
        &self,
        m: &mut Module,
        func: &(String, String),
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let mut b = FnBuilder::new(MOTION_STOP, vec![ValTy::I64, ValTy::I64], vec![]);
        let args = vec![l(b.param(0))];
        self.checked(&sig, &args, &b)?;
        b.call(callee, args, &[]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `make_noise(handle, id, loudness)`: `brain.make-noise`, heard within that
    /// many blocks.
    pub fn make_noise_fn(
        &self,
        m: &mut Module,
        func: &(String, String),
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let mut b = FnBuilder::new(MAKE_NOISE, vec![ValTy::I64, ValTy::I64, ValTy::I64], vec![]);
        let loud = b.un(UnOp::I64ToF64, ValTy::I64, l(b.param(2)));
        let loud32 = b.un(UnOp::F64ToF32, ValTy::F64, l(loud));
        let args = vec![l(b.param(0)), l(loud32)];
        self.checked(&sig, &args, &b)?;
        b.call(callee, args, &[]);
        b.ret(vec![]);
        Ok(b.finish())
    }
}
