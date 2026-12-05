//! Worlds, realms and the experience [O8; experience-worlds]: the experience's own
//! components (`experience.Ledger`), the worlds of a kind (`experience.worlds(kind)`),
//! a world opened by code (`realm.open_world(@game:crypt)`), closed and reopened, a
//! player sent to one, and another world's own components (`crypt.Waves`), all through
//! `manifold:world/world-spaces`.
//!
//! **A world value** (`WorldSpace`) is one `i64`: its id's low half plus one, so 0 is
//! `none`. The high half is the engine's layout (`docs/architecture/worlds-and-realms.md`):
//! 0 for the save's own world, `(0, 0)`, and 1 for a runtime world, `(1, n)`. The host
//! events name a world by the low half alone, so the world system turns them into the
//! same value ([`handle_of_low`]).

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::glue::{Glue, fill};

/// `() -> (handle, id)`: the experience's carrier.
pub const EXPERIENCE_CARRIER: &str = "patina.host.experience.carrier";
/// `(world) -> (handle, id)`: a world's carrier; a world that isn't open fails the run.
pub const SPACE_CARRIER: &str = "patina.host.space.carrier";
/// `(world) -> (handle, id)`: a world's carrier while it is open; (0, 0), `none`, for
/// a world that isn't [O8; reach].
pub const OPEN_CARRIER: &str = "patina.host.space.open_carrier";
/// `() -> (handle, id)`: the carrier of the realm this world (the save's own) is in.
pub const REALM_CARRIER: &str = "patina.host.realm.carrier";
/// `() -> world`: this world (the save's own).
pub const WORLD_SPACE: &str = "patina.host.world.space";
/// `(kind, len) -> (list, n)`: the open worlds of a kind.
pub const WORLDS_OF_KIND: &str = "patina.host.worlds.of_kind";
/// `(kind, len) -> world`: a world of the kind, opened when the run succeeds.
pub const OPEN_WORLD: &str = "patina.host.world.open";
/// `(world)`: start closing it.
pub const CLOSE_WORLD: &str = "patina.host.world.close";
/// `(world)`: open a closed permanent world again.
pub const REOPEN_WORLD: &str = "patina.host.world.reopen";
/// `(world) -> bool`: whether it is open now.
pub const WORLD_IS_OPEN: &str = "patina.host.world.is_open";
/// `(peer, high, low, body, body id, world)`: send the player there.
pub const SEND_PLAYER: &str = "patina.host.world.send_player";

/// One of the calls this module makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorldsCall {
    ExperienceCarrier,
    SpaceCarrier,
    OpenCarrier,
    RealmCarrier,
    WorldSpace,
    OfKind,
    Open,
    Close,
    Reopen,
    IsOpen,
    SendPlayer,
}

impl WorldsCall {
    /// The call a prelude binding's target names, if it is one of these.
    pub fn of_target(target: &str) -> Option<Self> {
        Some(match target {
            "guest:experience.carrier" => Self::ExperienceCarrier,
            "guest:space.carrier" => Self::SpaceCarrier,
            "guest:space.open_carrier" => Self::OpenCarrier,
            "guest:realm.carrier" => Self::RealmCarrier,
            "guest:world.space" => Self::WorldSpace,
            "World.of_kind" => Self::OfKind,
            "World.open" => Self::Open,
            "World.close" => Self::Close,
            "World.reopen" => Self::Reopen,
            "World.info" => Self::IsOpen,
            "World.send_player" => Self::SendPlayer,
            _ => return None,
        })
    }

    /// The glue function's name.
    pub fn glue(self) -> &'static str {
        match self {
            Self::ExperienceCarrier => EXPERIENCE_CARRIER,
            Self::SpaceCarrier => SPACE_CARRIER,
            Self::OpenCarrier => OPEN_CARRIER,
            Self::RealmCarrier => REALM_CARRIER,
            Self::WorldSpace => WORLD_SPACE,
            Self::OfKind => WORLDS_OF_KIND,
            Self::Open => OPEN_WORLD,
            Self::Close => CLOSE_WORLD,
            Self::Reopen => REOPEN_WORLD,
            Self::IsOpen => WORLD_IS_OPEN,
            Self::SendPlayer => SEND_PLAYER,
        }
    }

    /// Whether code that computes only may make the call: a read, in a mode the host
    /// admits for its function (`read_mode`).
    pub fn reads(self, read_mode: &dyn Fn(&str) -> bool) -> bool {
        let f = |name: &str| read_mode(&format!("manifold:world/world-spaces#{name}"));
        match self {
            Self::WorldSpace => true,
            Self::ExperienceCarrier | Self::SpaceCarrier | Self::OpenCarrier => {
                f("scope-carrier") && read_mode("manifold:entity/entity#ref-of")
            }
            Self::RealmCarrier => {
                f("world-info") && f("scope-carrier") && read_mode("manifold:entity/entity#ref-of")
            }
            Self::OfKind => f("worlds-of-kind"),
            Self::IsOpen => f("world-info"),
            Self::Open | Self::Close | Self::Reopen | Self::SendPlayer => false,
        }
    }
}

/// The world value of a host event's world (its id's low half), in `b`.
pub fn handle_of_low(b: &mut FnBuilder, low: Local) -> Local {
    b.set(
        ValTy::I64,
        Expr::Bin(BinOp::Add, ValTy::I64, l(low), i64c(1)),
    )
}

/// A world value's id, `(high, low)`.
fn id_of(b: &mut FnBuilder, world: Local) -> (Local, Local) {
    let low = b.set(
        ValTy::I64,
        Expr::Bin(BinOp::Sub, ValTy::I64, l(world), i64c(1)),
    );
    let high = b.set(ValTy::I64, Expr::Op(i64c(0)));
    let runtime = b.bin64(BinOp::Ne, l(low), i64c(0));
    b.if_(l(runtime), |b| b.assign(high, Expr::Op(i64c(1))));
    (high, low)
}

impl Glue<'_> {
    fn spaces_if(&self) -> String {
        format!("manifold:world/world-spaces@{}", self.resolved.version)
    }

    /// The function behind one of this module's lowerings.
    pub fn worlds_fn(&self, m: &mut Module, call: WorldsCall) -> Result<Function, String> {
        match call {
            WorldsCall::ExperienceCarrier => self.scope_carrier_fn(m, false, false),
            WorldsCall::SpaceCarrier => self.scope_carrier_fn(m, true, false),
            WorldsCall::OpenCarrier => self.scope_carrier_fn(m, true, true),
            WorldsCall::RealmCarrier => self.world_realm_carrier_fn(m),
            WorldsCall::WorldSpace => {
                let mut b = FnBuilder::new(WORLD_SPACE, vec![], vec![ValTy::I64]);
                // The world the code's entity is in [O8; reach]: its id's low half
                // plus one (the save's own world, `(0, 0)`, is 1).
                let (_, lo) = self.run_space(m, &mut b);
                let v = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Add, ValTy::I64, l(lo), i64c(1)),
                );
                b.ret(vec![l(v)]);
                Ok(b.finish())
            }
            WorldsCall::OfKind => self.worlds_of_kind_fn(m),
            WorldsCall::Open => self.open_world_fn(m),
            WorldsCall::Close => self.world_change_fn(m, CLOSE_WORLD, "close-world"),
            WorldsCall::Reopen => self.world_change_fn(m, REOPEN_WORLD, "reopen-world"),
            WorldsCall::IsOpen => self.world_is_open_fn(m),
            WorldsCall::SendPlayer => self.send_player_fn(m),
        }
    }

    /// [`EXPERIENCE_CARRIER`] (`world` false) or [`SPACE_CARRIER`]: `scope-carrier` of
    /// the experience, or of the world given, and the carrier's lasting id. One the
    /// engine names none of fails the run; or, `quiet` ([`OPEN_CARRIER`], an
    /// `Entity?`: whether there is one, then the carrier), is `none`: a world that
    /// isn't open has no components [O8; reach].
    fn scope_carrier_fn(
        &self,
        m: &mut Module,
        world: bool,
        quiet: bool,
    ) -> Result<Function, String> {
        let spaces = self.spaces_if();
        let (carrier, sig) = self.import(m, &spaces, "scope-carrier")?;
        let scope = self.types.param_of(&spaces, "scope-carrier", "scope")?;
        let flat = self.types.flat(&scope)?;
        let ret = self.types.result_of(&spaces, "scope-carrier")?;
        let (po, _) = self.types.option_payload(&ret)?;
        self.carrier_id_fn(m)?;
        let (name, params) = match (world, quiet) {
            (true, true) => (OPEN_CARRIER, vec![ValTy::I64]),
            (true, false) => (SPACE_CARRIER, vec![ValTy::I64]),
            (false, _) => (EXPERIENCE_CARRIER, vec![]),
        };
        let results = match quiet {
            true => vec![ValTy::I32, ValTy::I64, ValTy::I64],
            false => vec![ValTy::I64, ValTy::I64],
        };
        let mut b = FnBuilder::new(name, params, results);
        let values = match world {
            true => {
                let case = self.types.case(&scope, "world")?;
                let w0 = b.param(0);
                let (high, low) = id_of(&mut b, w0);
                vec![i32c(case as i32), l(high), l(low)]
            }
            false => vec![i32c(self.types.case(&scope, "experience")? as i32)],
        };
        let cr = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let mut args = fill(values, &flat);
        args.push(l(cr));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: carrier,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(cr), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        let why = match world {
            true => "the world isn't open, so it has no components now",
            false => "the experience has no components of its own here",
        };
        let d = m.data(why.as_bytes().to_vec());
        b.if_(l(none), |b| {
            if quiet {
                b.ret(vec![i32c(0), i64c(0), i64c(0)]);
            } else {
                b.call_fn(
                    crate::glue_ext::FAIL_HERE,
                    vec![Operand::Data(d), i32c(why.len() as i32)],
                    &[],
                );
            }
        });
        let handle = b.load(MemTy::I64, l(cr), po);
        let id = b.call_fn(crate::world::CARRIER_ID, vec![l(handle)], &[ValTy::I64])[0];
        match quiet {
            true => b.ret(vec![i32c(1), l(handle), l(id)]),
            false => b.ret(vec![l(handle), l(id)]),
        }
        Ok(b.finish())
    }

    /// [`REALM_CARRIER`]: `world-info` of this world (the one the code's entity is in,
    /// as `world.Waves` reads it), its realm's `scope-carrier`, and the carrier's lasting
    /// id [O8]. A world the engine names no realm of, or a realm with no carrier,
    /// fails the run in words.
    fn world_realm_carrier_fn(&self, m: &mut Module) -> Result<Function, String> {
        let spaces = self.spaces_if();
        let (info, info_sig) = self.import(m, &spaces, "world-info")?;
        let info_ret = self.types.result_of(&spaces, "world-info")?;
        let (ipo, summary) = self.types.option_payload(&info_ret)?;
        let realm_at = ipo + self.types.field(&summary, "realm")?.0;
        let (carrier, carrier_sig) = self.import(m, &spaces, "scope-carrier")?;
        let scope = self.types.param_of(&spaces, "scope-carrier", "scope")?;
        let realm_case = self.types.case(&scope, "realm")?;
        let scope_flat = self.types.flat(&scope)?;
        let carrier_ret = self.types.result_of(&spaces, "scope-carrier")?;
        let (cpo, _) = self.types.option_payload(&carrier_ret)?;
        self.carrier_id_fn(m)?;

        let mut b = FnBuilder::new(REALM_CARRIER, vec![], vec![ValTy::I64, ValTy::I64]);
        let fail = |b: &mut FnBuilder, m: &mut Module, why: &str| {
            let d = m.data(why.as_bytes().to_vec());
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        };
        let ir = Self::alloc(&mut b, self.types.size(&info_ret).max(16), 8);
        // The world the code's entity is in [O8; reach].
        let (hi, lo) = self.run_space(m, &mut b);
        let args = vec![l(hi), l(lo), l(ir)];
        self.checked_read(&info_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: info,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(ir), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| fail(b, m, "this world is in no realm"));
        let ptr = b.load(MemTy::I32, l(ir), realm_at);
        let len = b.load(MemTy::I32, l(ir), realm_at + 4);
        // The realm's name where the scope's flat values are wider than its halves.
        let wide = |b: &mut FnBuilder, x: Local, t: ValTy| -> Operand {
            if t == ValTy::I64 {
                l(b.un(UnOp::ExtendU, ValTy::I32, l(x)))
            } else {
                l(x)
            }
        };
        let p_op = wide(
            &mut b,
            ptr,
            scope_flat.get(1).copied().unwrap_or(ValTy::I32),
        );
        let n_op = wide(
            &mut b,
            len,
            scope_flat.get(2).copied().unwrap_or(ValTy::I32),
        );
        let cr = Self::alloc(&mut b, self.types.size(&carrier_ret).max(16), 8);
        let mut args = fill(vec![i32c(realm_case as i32), p_op, n_op], &scope_flat);
        args.push(l(cr));
        self.checked_read(&carrier_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: carrier,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(cr), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| {
            fail(b, m, "this world's realm has no components of its own")
        });
        let handle = b.load(MemTy::I64, l(cr), cpo);
        let id = b.call_fn(crate::world::CARRIER_ID, vec![l(handle)], &[ValTy::I64])[0];
        b.ret(vec![l(handle), l(id)]);
        Ok(b.finish())
    }

    /// [`WORLDS_OF_KIND`]: `worlds-of-kind`, each id a world value, eight bytes apart.
    fn worlds_of_kind_fn(&self, m: &mut Module) -> Result<Function, String> {
        let spaces = self.spaces_if();
        let (callee, sig) = self.import(m, &spaces, "worlds-of-kind")?;
        let ret = self.types.result_of(&spaces, "worlds-of-kind")?;
        let mut b = FnBuilder::new(
            WORLDS_OF_KIND,
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (key, len) = (b.param(0), b.param(1));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(8), 4);
        let args = vec![l(key), l(len), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(rp), 0);
        let n = b.load(MemTy::I32, l(rp), 4);
        let bytes = b.bin32(BinOp::Mul, l(n), i32c(8));
        let out = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(bytes), i32c(8)],
            &[ValTy::I32],
        )[0];
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            // A `world-space-id` is `{ high, low }`, sixteen bytes.
            let at = b.bin32(BinOp::Mul, l(i), i32c(16));
            let from = b.bin32(BinOp::Add, l(ptr), l(at));
            let low = b.load(MemTy::I64, l(from), 8);
            let world = handle_of_low(b, low);
            let at = b.bin32(BinOp::Mul, l(i), i32c(8));
            let to = b.bin32(BinOp::Add, l(out), l(at));
            b.store(MemTy::I64, l(to), 0, l(world));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(out), l(n)]);
        Ok(b.finish())
    }

    /// [`OPEN_WORLD`]: `open-world`: the id reserved now; the engine opens it when the
    /// run succeeds. A refusal fails the run.
    fn open_world_fn(&self, m: &mut Module) -> Result<Function, String> {
        let spaces = self.spaces_if();
        let (callee, sig) = self.import(m, &spaces, "open-world")?;
        let ret = self.types.result_of(&spaces, "open-world")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let mut b = FnBuilder::new(OPEN_WORLD, vec![ValTy::I32, ValTy::I32], vec![ValTy::I64]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(24), 8);
        let args = vec![l(b.param(0)), l(b.param(1)), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the world wasn't opened")?;
        let low = b.load(MemTy::I64, l(rp), po + 8);
        let world = handle_of_low(&mut b, low);
        b.ret(vec![l(world)]);
        Ok(b.finish())
    }

    /// [`CLOSE_WORLD`] (`close-world`, the game's grace) or [`REOPEN_WORLD`]
    /// (`reopen-world`). A refusal fails the run.
    fn world_change_fn(&self, m: &mut Module, name: &str, func: &str) -> Result<Function, String> {
        let spaces = self.spaces_if();
        let (callee, sig) = self.import(m, &spaces, func)?;
        let ret = self.types.result_of(&spaces, func)?;
        let mut b = FnBuilder::new(name, vec![ValTy::I64], vec![]);
        let w0 = b.param(0);
        let (high, low) = id_of(&mut b, w0);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        // `close-world` also takes a grace: none, the game rule's.
        let mut args = fill(vec![l(high), l(low)], &sig.params[..sig.params.len() - 1]);
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let what = match func {
            "close-world" => "the world wasn't closed",
            _ => "the world wasn't reopened",
        };
        self.refuse_unless_ok(&mut b, m, &ret, rp, what)?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`WORLD_IS_OPEN`]: `world-info`'s status is 1 (open).
    fn world_is_open_fn(&self, m: &mut Module) -> Result<Function, String> {
        let spaces = self.spaces_if();
        let (callee, sig) = self.import(m, &spaces, "world-info")?;
        let ret = self.types.result_of(&spaces, "world-info")?;
        let (po, summary) = self.types.option_payload(&ret)?;
        let status_at = po + self.types.field(&summary, "status")?.0;
        let mut b = FnBuilder::new(WORLD_IS_OPEN, vec![ValTy::I64], vec![ValTy::I32]);
        let w0 = b.param(0);
        let (high, low) = id_of(&mut b, w0);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(high), l(low), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let open = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let has = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(has), |b| {
            let status = b.load(MemTy::U8, l(rp), status_at);
            let is = b.bin32(BinOp::Eq, l(status), i32c(1));
            b.assign(open, Expr::Op(l(is)));
        });
        b.ret(vec![l(open)]);
        Ok(b.finish())
    }

    /// [`SEND_PLAYER`]: `send-player`, to where the world's kind says they arrive. A
    /// refusal fails the run.
    fn send_player_fn(&self, m: &mut Module) -> Result<Function, String> {
        let spaces = self.spaces_if();
        let (callee, sig) = self.import(m, &spaces, "send-player")?;
        let ret = self.types.result_of(&spaces, "send-player")?;
        let mut b = FnBuilder::new(SEND_PLAYER, vec![ValTy::I64; 6], vec![]);
        let peer = b.param(0);
        let w5 = b.param(5);
        let (high, low) = id_of(&mut b, w5);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        // No place: none, the kind's arrival point.
        let mut args = fill(
            vec![l(peer), l(high), l(low)],
            &sig.params[..sig.params.len() - 1],
        );
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the player wasn't sent")?;
        b.ret(vec![]);
        Ok(b.finish())
    }
}
