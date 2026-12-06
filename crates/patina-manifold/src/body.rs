//! A player's body moved, and the speeds it walks at (`manifold:entity/player-body`,
//! feature `player_body`) [tier 1]: `player.teleport(to:, yaw:, pitch:)` and
//! `player.walk_speed`, `sprint_speed`, `sneak_speed`, server code's. And a body's
//! movement settings, P4's second lever (`motion.gravity-scale` and
//! `set-gravity-scale`, feature `movement_gravity`): `entity.movement.gravity`.
//!
//! The engine's `teleport-player` takes the body's eye; code gives where its feet
//! stand, which is what `player.position` reads. The engine stands the feet its
//! eye offset below the eye it is given (the eyes socket of the body's model, or its
//! archetype's eye offset; a crouching body's lower), and gives back the eye it
//! landed at, so that offset is measured, not known: the first move asks for the
//! feet plus [`EYE_GUESS`], the feet it landed at are read back (`read-entities`),
//! and the landed eye less those feet is the body's offset. When the guess was not
//! it, a second move asks for the feet plus the measured offset, which stands them
//! where code asked. The place given back is where the feet stand.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::Glue;

/// `(player's five values, x, y, z, yaw?, pitch?) -> (status, x, y, z)`: status -1
/// moved, else `TeleportError`'s case; the place where the feet stand.
pub const PLAYER_TELEPORT: &str = "patina.host.player.teleport";
/// `(peer, which) -> speed?`: the body's walking (0), sprinting (1) or sneaking (2)
/// speed, metres a second.
pub const PLAYER_SPEEDS: &str = "patina.host.player.speeds";
/// `(body's handle, its id) -> float?`: the gravity scale a player's body moves under.
pub const MOVEMENT_GRAVITY: &str = "patina.host.movement.gravity";
/// `(body's handle, its id, scale)`: set it; a refusal fails the run.
pub const SET_MOVEMENT_GRAVITY: &str = "patina.host.movement.set_gravity";
/// What the first move guesses of a body's eye, above its feet: the height of a
/// standing player's eye. A body whose eye is elsewhere is moved twice.
pub const EYE_GUESS: [f64; 3] = [0.0, 1.62, 0.0];
/// How far the measured eye may be from the guess and the first move stand: a
/// tenth of a millimetre.
const NEAR: f64 = 1e-4;
/// The engine's `teleport-error` cases code is given, in `TeleportError`'s order
/// (`away`, `no_body`, `unloaded`, `no_room`).
const TELEPORT_CASES: [&str; 4] = ["unknown-peer", "no-body", "not-loaded", "no-room"];

impl Glue<'_> {
    /// The engine's `player-body` function for `Player.member`, after checking this
    /// engine has `player_body`: one without builds no mod that moves a player or
    /// reads their body's speeds.
    fn player_body(&self, member: &str) -> Result<(String, String), String> {
        if !self.has_feature("player_body")
            || self.bundle.description.member("Player", member).is_err()
        {
            return Err(
                "this engine gives a mod no way to move a player's body (`player_body`): `player.teleport`, `walk_speed`, `sprint_speed` and `sneak_speed` aren't built against it"
                    .into(),
            );
        }
        self.host_fn("Player", member)
    }

    /// The body's row, read for its pose (`read-entities`, bit 0): whether there is
    /// one, its feet, its yaw and its pitch (radians, as `f64`s; zeros when there is
    /// none). A refusal fails the run.
    fn body_pose(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        body: Local,
    ) -> Result<(Local, [Local; 3], Local, Local), String> {
        let iface = format!("manifold:entity/entity@{}", self.resolved.version);
        let (read, sig) = self.import(m, &iface, "read-entities")?;
        let ret = self.types.result_of(&iface, "read-entities")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let handles = Self::alloc(b, 8, 8);
        b.store(MemTy::I64, l(handles), 0, l(body));
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handles), i32c(8), i32c(1), l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read,
            args,
            results: vec![],
        });
        let zero = Operand::F64(0f64.to_bits());
        self.tick_limit(
            b,
            m,
            &ret,
            rp,
            None,
            vec![i32c(-1), zero.clone(), zero.clone(), zero.clone()],
        )?;
        self.refuse_saying(
            b,
            m,
            &ret,
            rp,
            "the player's body was not read",
            &[],
            &[("too-large", Self::TOO_MUCH)],
        )?;
        // A count, a count of spaces, the spaces' table, then the rows.
        let rows = b.load(MemTy::I32, l(rp), po);
        let count = b.load(MemTy::I32, l(rows), 0);
        let spaces = b.load(MemTy::I32, l(rows), 4);
        let table = b.bin32(BinOp::Mul, l(spaces), i32c(16));
        let first = b.bin32(BinOp::Add, l(rows), i32c(8));
        let first = b.bin32(BinOp::Add, l(first), l(table));
        let present = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(count), |b| {
            let fields = b.load(MemTy::I32, l(first), 16);
            b.assign(
                present,
                Expr::Bin(BinOp::And, ValTy::I32, l(fields), i32c(1)),
            );
        });
        let out: Vec<Local> = (0..5)
            .map(|_| b.set(ValTy::F64, Expr::Op(zero.clone())))
            .collect();
        b.if_(l(present), |b| {
            for k in 0..3u32 {
                let x = b.load(MemTy::F64, l(first), 32 + 8 * k);
                b.assign(out[k as usize], Expr::Op(l(x)));
            }
            for (k, at) in [(3, 56), (4, 60)] {
                let bits = b.load(MemTy::I32, l(first), at);
                let x = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
                b.assign(out[k], Expr::Op(l(x)));
            }
        });
        Ok((present, [out[0], out[1], out[2]], out[3], out[4]))
    }

    /// [`PLAYER_TELEPORT`]: `player-body.teleport-player` (`Player.teleport`) of the
    /// player's connection, the feet turned into the eye as the module's comment says.
    /// The look is the one given, or the body's own as its row reads it. The
    /// engine's `unknown-peer`, `no-body`, `not-loaded` and `no-room` are
    /// `TeleportError`'s cases; any other refusal (`invalid`, a value that isn't
    /// finite; `not-permitted`, a node the server denies) fails the run in the
    /// engine's words. A second move the engine refuses leaves the body where the
    /// first stood it, and that place is given back.
    pub(crate) fn player_teleport_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.player_body("teleport")?;
        let (call, sig) = self.import(m, &iface, &func)?;
        let ret = self.types.result_of(&iface, &func)?;
        let (po, ok, err) = self.types.result_payload(&ret)?;
        let pose = ok.ok_or("`teleport-player` gives no pose")?;
        let err = err.ok_or("`teleport-player` gives no error")?;
        let to = self.types.param_of(&iface, &func, "to")?;
        let want = [ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F32, ValTy::F32];
        if self.types.flat(&to)? != want {
            return Err(format!(
                "the engine's body pose is {to:?}, which this compiler does not place"
            ));
        }
        let (eye_at, eye) = self.types.field(&pose, "eye")?;
        let mut axes = [0u32; 3];
        for (k, n) in ["x", "y", "z"].iter().enumerate() {
            axes[k] = po + eye_at + self.types.field(&eye, n)?.0;
        }
        let cases: Vec<u32> = TELEPORT_CASES
            .iter()
            .map(|c| self.types.case(&err, c))
            .collect::<Result<_, _>>()?;
        let mut params = vec![ValTy::I64; 5];
        params.extend([
            ValTy::F64,
            ValTy::F64,
            ValTy::F64,
            ValTy::I32,
            ValTy::F64,
            ValTy::I32,
            ValTy::F64,
        ]);
        let mut b = FnBuilder::new(
            PLAYER_TELEPORT,
            params,
            vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64],
        );
        let p: Vec<Local> = (0..12).map(|k| b.param(k)).collect();
        let (peer, body) = (p[0], p[3]);
        let to = [p[5], p[6], p[7]];
        let f64c = |x: f64| Operand::F64(x.to_bits());
        // The look: the one given, or the body's own.
        let (_, _, yaw0, pitch0) = self.body_pose(&mut b, m, body)?;
        let yaw = b.set(ValTy::F64, Expr::Op(l(yaw0)));
        b.if_(l(p[8]), |b| b.assign(yaw, Expr::Op(l(p[9]))));
        let pitch = b.set(ValTy::F64, Expr::Op(l(pitch0)));
        b.if_(l(p[10]), |b| b.assign(pitch, Expr::Op(l(p[11]))));
        let yaw = b.un(UnOp::F64ToF32, ValTy::F64, l(yaw));
        let pitch = b.un(UnOp::F64ToF32, ValTy::F64, l(pitch));
        let size = self.types.size(&ret).max(32);
        // One move: the engine asked for the eye at `to` plus `offset`; whether it
        // refused, and where it is answered.
        let ask = |b: &mut FnBuilder, offset: &[Operand; 3]| -> Result<Local, String> {
            let rp = Self::alloc(b, size, 8);
            let mut args = vec![l(peer)];
            for k in 0..3 {
                let x = b.set(
                    ValTy::F64,
                    Expr::Bin(BinOp::Add, ValTy::F64, l(to[k]), offset[k].clone()),
                );
                args.push(l(x));
            }
            args.extend([l(yaw), l(pitch), l(rp)]);
            self.checked_read(&sig, &args, b)?;
            b.emit(Inst::Call {
                callee: call.clone(),
                args,
                results: vec![],
            });
            Ok(rp)
        };
        let zero = f64c(0.0);
        let guess = EYE_GUESS.map(f64c);
        let rp = ask(&mut b, &guess)?;
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            for (k, c) in cases.iter().enumerate() {
                let is = b.bin32(BinOp::Eq, l(case), i32c(*c as i32));
                b.if_(l(is), |b| {
                    b.ret(vec![
                        i32c(k as i32),
                        zero.clone(),
                        zero.clone(),
                        zero.clone(),
                    ])
                });
            }
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "the player wasn't moved",
            &[],
            &[(
                "not-permitted",
                "the server doesn't let this mod move players, the node it names",
            )],
        )?;
        let eye1: Vec<Local> = axes.iter().map(|a| b.load(MemTy::F64, l(rp), *a)).collect();
        // Where the feet stand now, and so the body's eye above them.
        let (here, feet, _, _) = self.body_pose(&mut b, m, body)?;
        let out: Vec<Local> = (0..3)
            .map(|k| {
                b.set(
                    ValTy::F64,
                    Expr::Bin(BinOp::Sub, ValTy::F64, l(eye1[k]), guess[k].clone()),
                )
            })
            .collect();
        b.if_(l(here), |b| {
            let offset: Vec<Local> = (0..3)
                .map(|k| {
                    b.assign(out[k], Expr::Op(l(feet[k])));
                    b.set(
                        ValTy::F64,
                        Expr::Bin(BinOp::Sub, ValTy::F64, l(eye1[k]), l(feet[k])),
                    )
                })
                .collect();
            // Whether the guess was the body's eye: each axis within `NEAR`.
            let off = b.set(ValTy::I32, Expr::Op(i32c(0)));
            for k in 0..3 {
                let d = b.set(
                    ValTy::F64,
                    Expr::Bin(BinOp::Sub, ValTy::F64, l(offset[k]), guess[k].clone()),
                );
                let high = b.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GtS, ValTy::F64, l(d), f64c(NEAR)),
                );
                let low = b.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::F64, l(d), f64c(-NEAR)),
                );
                let either = b.bin32(BinOp::Or, l(high), l(low));
                b.assign(off, Expr::Bin(BinOp::Or, ValTy::I32, l(off), l(either)));
            }
            b.if_(l(off), |b| {
                let measured = [l(offset[0]), l(offset[1]), l(offset[2])];
                // Built above with the same signature: it can't fail here.
                let Ok(rp2) = ask(b, &measured) else {
                    return;
                };
                let failed = b.load(MemTy::U8, l(rp2), 0);
                let moved = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                b.if_(l(moved), |b| {
                    for k in 0..3 {
                        let e = b.load(MemTy::F64, l(rp2), axes[k]);
                        b.assign(
                            out[k],
                            Expr::Bin(BinOp::Sub, ValTy::F64, l(e), l(offset[k])),
                        );
                    }
                });
            });
        });
        b.ret(vec![i32c(-1), l(out[0]), l(out[1]), l(out[2])]);
        Ok(b.finish())
    }

    /// [`PLAYER_SPEEDS`]: `player-body.body-speeds` (`Player.body_speeds`) of the
    /// player's connection, one of its three `f32`s as a speed; none when the engine
    /// gives none (no such player, no body).
    pub(crate) fn player_speeds_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.player_body("body_speeds")?;
        let (call, sig) = self.import(m, &iface, &func)?;
        let ret = self.types.result_of(&iface, &func)?;
        let (opo, speeds) = self.types.option_payload(&ret)?;
        let mut at = [0u32; 3];
        for (k, n) in ["walk", "sprint", "sneak"].iter().enumerate() {
            let (off, ty) = self.types.field(&speeds, n)?;
            if self.types.flat(&ty)? != [ValTy::F32] {
                return Err(format!("the engine's `{n}` speed is {ty:?}, not an f32"));
            }
            at[k] = opo + off;
        }
        let mut b = FnBuilder::new(
            PLAYER_SPEEDS,
            vec![ValTy::I64, ValTy::I32],
            vec![ValTy::I32, ValTy::F64],
        );
        let (peer, which) = (b.param(0), b.param(1));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(peer), l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(absent), |b| {
            b.ret(vec![i32c(0), Operand::F64(0f64.to_bits())])
        });
        let off = b.set(ValTy::I32, Expr::Op(i32c(at[0] as i32)));
        for (k, &to) in at.iter().enumerate().skip(1) {
            let is = b.bin32(BinOp::Eq, l(which), i32c(k as i32));
            b.if_(l(is), |b| b.assign(off, Expr::Op(i32c(to as i32))));
        }
        let addr = b.bin32(BinOp::Add, l(rp), l(off));
        let bits = b.load(MemTy::I32, l(addr), 0);
        let speed = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
        b.ret(vec![i32c(1), l(speed)]);
        Ok(b.finish())
    }

    /// The engine's `motion` function for `Entity.member`, a movement setting's,
    /// after checking this engine has `movement_gravity`: one without builds no mod
    /// that reads or sets a body's movement settings.
    fn movement(&self, member: &str) -> Result<(String, String), String> {
        if !self.has_feature("movement_gravity")
            || self.bundle.description.member("Entity", member).is_err()
        {
            return Err(
                "this engine gives a mod no movement setting to change (`movement_gravity`): `entity.movement.gravity` isn't built against it"
                    .into(),
            );
        }
        self.host_fn("Entity", member)
    }

    /// [`MOVEMENT_GRAVITY`]: `motion.gravity-scale` (`Entity.movement_gravity`) of the
    /// body, as a `float`; none when the engine gives none (no player's body).
    pub(crate) fn movement_gravity_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.movement("movement_gravity")?;
        let (call, sig) = self.import(m, &iface, &func)?;
        let ret = self.types.result_of(&iface, &func)?;
        let (opo, scale) = self.types.option_payload(&ret)?;
        if self.types.flat(&scale)? != [ValTy::F32] {
            return Err(format!(
                "the engine's gravity scale is {scale:?}, not an f32"
            ));
        }
        let mut b = FnBuilder::new(
            MOVEMENT_GRAVITY,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::I32, ValTy::F64],
        );
        let body = b.param(0);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(8), 4);
        let args = vec![l(body), l(rp)];
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: call,
            args,
            results: vec![],
        });
        let some = b.load(MemTy::U8, l(rp), 0);
        let absent = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(absent), |b| {
            b.ret(vec![i32c(0), Operand::F64(0f64.to_bits())])
        });
        let bits = b.load(MemTy::I32, l(rp), opo);
        let scale = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
        b.ret(vec![i32c(1), l(scale)]);
        Ok(b.finish())
    }

    /// [`SET_MOVEMENT_GRAVITY`]: `motion.set-gravity-scale`
    /// (`Entity.set_movement_gravity`) of the body. Every refusal fails the run: a
    /// body no player controls, a scale outside 0 to 4, a mod without
    /// `entity.movement`, predicted code outside `server { }`.
    pub(crate) fn set_movement_gravity_fn(&self, m: &mut Module) -> Result<Function, String> {
        let (iface, func) = self.movement("set_movement_gravity")?;
        let (call, sig) = self.import(m, &iface, &func)?;
        let ret = self.types.result_of(&iface, &func)?;
        let mut b = FnBuilder::new(
            SET_MOVEMENT_GRAVITY,
            vec![ValTy::I64, ValTy::I64, ValTy::F64],
            vec![],
        );
        let (body, value) = (b.param(0), b.param(2));
        let scale = b.un(UnOp::F64ToF32, ValTy::F64, l(value));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(body), l(scale), l(rp)];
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
            "the body's gravity wasn't set",
            &[],
            &[("no-body", "the entity is gone")],
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }
}
