//! What a player may do, over the engine's `manifold:perms/permissions` [TIER-2 A2]:
//!
//! - `player.may("node")`: `has(peer, node)` on the server, `own-has(node)` in client
//!   code;
//! - `player.is_admin`: `level(peer)` (or `own-level`) at the admin's level or above;
//! - `player.limit("name")`: `limit(peer, name)` (or `own-limit`), an `int?`.
//!
//! The server asks by the player's connection: a player who isn't connected
//! (`unknown-peer`) holds no node, is no admin and has no limit. Client code asks
//! for its own player alone, from the set the server last sent it; asked of
//! another player, its run faults. Any other refusal fails the run.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Function, Inst, MemTy, Module, Operand, ValTy};

use crate::glue::Glue;

/// The engine's admin level (`permission-level`: "0 = player, 200 = admin").
const ADMIN_LEVEL: i32 = 200;

/// One of the three questions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PermCall {
    May,
    Admin,
    Limit,
}

impl PermCall {
    pub const ALL: [PermCall; 3] = [PermCall::May, PermCall::Admin, PermCall::Limit];

    pub fn of_target(target: &str) -> Option<PermCall> {
        Some(match target {
            "guest:player.may" => PermCall::May,
            "guest:player.is_admin" => PermCall::Admin,
            "guest:player.limit" => PermCall::Limit,
            _ => return None,
        })
    }

    /// The server's glue: `(player's five, [name, len]) -> answer`.
    pub fn glue(self) -> &'static str {
        match self {
            PermCall::May => "patina.player.may",
            PermCall::Admin => "patina.player.is_admin",
            PermCall::Limit => "patina.player.limit",
        }
    }

    /// Client code's: the same values, answered for this machine's player.
    pub fn client_glue(self) -> &'static str {
        match self {
            PermCall::May => "patina.client.player.may",
            PermCall::Admin => "patina.client.player.is_admin",
            PermCall::Limit => "patina.client.player.limit",
        }
    }

    fn server_fn(self) -> &'static str {
        match self {
            PermCall::May => "has",
            PermCall::Admin => "level",
            PermCall::Limit => "limit",
        }
    }

    fn client_fn(self) -> &'static str {
        match self {
            PermCall::May => "own-has",
            PermCall::Admin => "own-level",
            PermCall::Limit => "own-limit",
        }
    }

    fn params(self) -> Vec<ValTy> {
        let mut p = vec![ValTy::I64; 5];
        if self != PermCall::Admin {
            p.extend([ValTy::I32, ValTy::I32]);
        }
        p
    }

    fn results(self) -> Vec<ValTy> {
        match self {
            PermCall::Limit => vec![ValTy::I32, ValTy::I64],
            _ => vec![ValTy::I32],
        }
    }

    /// What it answers for no one: no, no, none.
    fn nothing(self) -> Vec<Operand> {
        match self {
            PermCall::Limit => vec![i32c(0), i64c(0)],
            _ => vec![i32c(0)],
        }
    }
}

impl Glue<'_> {
    fn perms_if(&self) -> String {
        format!("manifold:perms/permissions@{}", self.resolved.version)
    }

    /// The answer at `rp` (a `result` whose `ok` is `p`'s answer), as the script's
    /// values.
    fn perm_answer(
        &self,
        b: &mut FnBuilder,
        p: PermCall,
        ret: &wit_parser::Type,
        rp: Operand,
    ) -> Result<Vec<Operand>, String> {
        let (po, ok, _) = self.types.result_payload(ret)?;
        Ok(match p {
            PermCall::May => vec![l(b.load(MemTy::U8, rp, po))],
            PermCall::Admin => {
                let level = b.load(MemTy::U8, rp, po);
                vec![l(b.bin32(BinOp::GeU, l(level), i32c(ADMIN_LEVEL)))]
            }
            PermCall::Limit => {
                let (at, _) = self
                    .types
                    .option_payload(&ok.ok_or("`permissions.limit` answers nothing")?)?;
                let some = b.load(MemTy::U8, rp.clone(), po);
                let v = b.load(MemTy::I64, rp, po + at);
                vec![l(some), l(v)]
            }
        })
    }

    /// The server's [`PermCall::glue`]: asked by the player's connection, the first
    /// of its five values.
    pub(crate) fn perm_fn(&self, m: &mut Module, p: PermCall) -> Result<Function, String> {
        let iface = self.perms_if();
        let func = p.server_fn();
        let (callee, sig) = self.import(m, &iface, func)?;
        let ret = self.types.result_of(&iface, func)?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("`permissions` gives no error")?;
        let unknown = self.types.case(&err, "unknown-peer")?;
        let mut b = FnBuilder::new(p.glue(), p.params(), p.results());
        let peer = b.param(0);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let mut args = vec![l(peer)];
        if p != PermCall::Admin {
            args.extend([l(b.param(5)), l(b.param(6))]);
        }
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        // A player who isn't connected: no one.
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            let gone = b.bin32(BinOp::Eq, l(case), i32c(unknown as i32));
            b.if_(l(gone), |b| b.ret(p.nothing()));
        });
        self.refuse_saying(
            &mut b,
            m,
            &ret,
            rp,
            "the player's permissions were not read",
            &[],
            &[],
        )?;
        let out = self.perm_answer(&mut b, p, &ret, l(rp))?;
        b.ret(out);
        Ok(b.finish())
    }

    /// Client code's [`PermCall::client_glue`]: this machine's player's, from the set
    /// the server last sent. Asked of another player, or refused, the run faults.
    pub(crate) fn own_perm_fn(&self, m: &mut Module, p: PermCall) -> Result<Function, String> {
        let st = self.client_state(m);
        let iface = self.perms_if();
        let func = p.client_fn();
        let (callee, sig) = self.import(m, &iface, func)?;
        let ret = self.types.result_of(&iface, func)?;
        let mut b = FnBuilder::new(p.client_glue(), p.params(), p.results());
        // Its own player: the same lasting id as `me`'s.
        let me = b.call_fn(crate::client::ME, vec![], &[ValTy::I64; 5]);
        let hi = b.bin64(BinOp::Ne, l(b.param(1)), l(me[1]));
        let lo = b.bin64(BinOp::Ne, l(b.param(2)), l(me[2]));
        let other = b.bin32(BinOp::Or, l(hi), l(lo));
        b.if_(l(other), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(p.nothing());
        });
        let out = Operand::Data(m.data(vec![0u8; self.types.size(&ret).max(16) as usize]));
        let mut args = Vec::new();
        if p != PermCall::Admin {
            args.extend([l(b.param(5)), l(b.param(6))]);
        }
        args.push(out.clone());
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, out.clone(), 0);
        b.if_(l(failed), |b| {
            b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
            b.ret(p.nothing());
        });
        let answer = self.perm_answer(&mut b, p, &ret, out)?;
        b.ret(answer);
        Ok(b.finish())
    }
}
